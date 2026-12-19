use crate::{RenderConfig, RenderInstance, RenderMode, Result, WireScope, failed};
use bytemuck::{Pod, Zeroable};
use polykeel_core::{DMat4, DVec3};
use polykeel_mesh::{TriMesh, edge_key};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};
use wgpu::{
    Buffer, BufferUsages, Device, VertexBufferLayout, VertexStepMode,
    util::{BufferInitDescriptor, DeviceExt},
};

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
    barycentric: [f32; 3],
    edge_mask: [f32; 3],
    face_normal: [f32; 3],
    weight: f32,
}

#[derive(Clone)]
pub(crate) struct Geometry {
    pub buffer: Buffer,
    pub count: u32,
}

impl Geometry {
    pub fn layout() -> VertexBufferLayout<'static> {
        const ATTRS: [wgpu::VertexAttribute; 8] = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4,
            4 => Float32x3, 5 => Float32x3, 6 => Float32x3, 7 => Float32
        ];
        VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &ATTRS,
        }
    }
    fn upload(device: &Device, vertices: &[Vertex]) -> Self {
        let buffer = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("triangle corners"),
            usage: BufferUsages::VERTEX,
            contents: bytemuck::cast_slice(vertices),
        });
        Self {
            buffer,
            count: vertices.len() as u32,
        }
    }
    pub fn quad(device: &Device) -> Self {
        let vertices = [
            [-1., 1.],
            [-1., -1.],
            [1., -1.],
            [-1., 1.],
            [1., -1.],
            [1., 1.],
        ]
        .map(|[x, y]| Vertex {
            position: [x, y, 0.],
            uv: [0.5 + 0.5 * x, 0.5 - 0.5 * y],
            ..Vertex::zeroed()
        });
        Self::upload(device, &vertices)
    }
}

// The weak handle prevents address reuse. Arc::make_mut also detaches when
// there are weak references, so a live cache hit always has immutable streams.
#[derive(Default)]
pub(crate) struct MeshCache(HashMap<usize, (Weak<TriMesh>, Geometry)>);

impl MeshCache {
    pub fn prune(&mut self) {
        self.0.retain(|_, (weak, _)| weak.strong_count() > 0);
    }

    pub fn prepare(
        &mut self,
        device: &Device,
        instance: &RenderInstance,
        mesh: &Arc<TriMesh>,
        cfg: &RenderConfig,
        mode: RenderMode,
    ) -> Result<Geometry> {
        let selected = cfg.wire.scope == WireScope::Selected
            && (cfg.show_wire() || mode == RenderMode::ControlCage);
        let hard = mode == RenderMode::HardEdge;
        let weights = if mode == RenderMode::CreaseMask {
            instance.vertex_weights.as_deref()
        } else {
            None
        };
        let shared = !selected && !hard && weights.is_none();
        let key = Arc::as_ptr(mesh) as usize;
        if shared && let Some((_, g)) = self.0.get(&key) {
            return Ok(g.clone());
        }
        mesh.validate()?;
        if let Some(w) = weights
            && (w.len() != mesh.positions.len() || w.iter().any(|n| !(0.0..=1.0).contains(n)))
        {
            return Err(failed("invalid vertex weights"));
        }
        let count = mesh.indices.len() * 3;
        if count == 0 || count as u64 * size_of::<Vertex>() as u64 > device.limits().max_buffer_size
        {
            return Err(failed("empty or oversized vertex buffer"));
        }
        let matrix = instance.transform.matrix()?;
        let channels = &mesh.corner_uvs;
        let uv = channels.get("uv0").or_else(|| channels.values().next());
        let mut vertices: Vec<Vertex> = Vec::with_capacity(count);
        let mut adjacency: HashMap<_, ([DVec3; 2], usize, usize)> = HashMap::new();
        for (t, &ids) in mesh.indices.iter().enumerate() {
            let p = ids.map(|i| mesh.positions[i as usize]);
            let face = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let normal: [_; 3] = std::array::from_fn(|i| {
                mesh.corner_normals
                    .get(t * 3 + i)
                    .and_then(|n| n.try_normalize())
                    .unwrap_or(face)
            });
            let original = mesh.is_original_edge.get(t).copied().unwrap_or([true; 3]);
            // A zero barycentric component lies opposite its own corner. The
            // stream instead names an edge by its *starting* corner.
            let mut mask = [0.; 3];
            for (i, edge) in mask.iter_mut().enumerate() {
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                let show = if selected {
                    is_selected(matrix, p[j], p[k], cfg)
                } else {
                    original[j]
                };
                *edge = f32::from(show);
                if hard && show {
                    let mut pair = [normal[j], normal[k]];
                    if ids[j] > ids[k] {
                        pair.swap(0, 1);
                    }
                    if let Some(&(other, prev, axis)) = adjacency.get(&edge_key(ids[j], ids[k])) {
                        let sharp = pair[0].dot(other[0]).min(pair[1].dot(other[1])) < 0.9999;
                        *edge = f32::from(sharp);
                        for vertex in &mut vertices[prev..prev + 3] {
                            vertex.edge_mask[axis] = *edge;
                        }
                    } else {
                        adjacency.insert(edge_key(ids[j], ids[k]), (pair, 3 * t, i));
                    }
                }
            }
            for i in 0..3 {
                let offset = t * 3 + i;
                let mut barycentric = [0.; 3];
                barycentric[i] = 1.;
                vertices.push(Vertex {
                    position: p[i].as_vec3().to_array(),
                    normal: normal[i].as_vec3().to_array(),
                    uv: uv.map_or([0.; 2], |v| v[offset].as_vec2().to_array()),
                    color: mesh.corner_colors.get(offset).copied().unwrap_or([1.; 4]),
                    barycentric,
                    edge_mask: mask,
                    face_normal: face.as_vec3().to_array(),
                    weight: weights.map_or(-1., |w| w[ids[i] as usize]),
                });
            }
        }
        let geometry = Geometry::upload(device, &vertices);
        if shared {
            self.0.insert(key, (Arc::downgrade(mesh), geometry.clone()));
        }
        Ok(geometry)
    }
}

fn is_selected(matrix: DMat4, p: DVec3, q: DVec3, cfg: &RenderConfig) -> bool {
    let (a, b) = (matrix.transform_point3(p), matrix.transform_point3(q));
    let near = |u: DVec3, v: DVec3| u.distance_squared(v) < 1e-12;
    cfg.highlight_edges
        .iter()
        .any(|&(u, v)| (near(u, a) && near(v, b)) || (near(v, a) && near(u, b)))
}
