struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) id: u32,
}

@vertex fn vs(@builtin(vertex_index) i: u32, @location(0) p: vec3f,
              @location(1) a: vec4f, @location(2) b: vec4f,
              @location(3) c: vec4f, @location(4) d: vec4f) -> Vertex {
    return Vertex(mat4x4f(a,b,c,d) * vec4f(p,1.0), i / 3u + 1u);
}
@fragment fn fs(v: Vertex) -> @location(0) u32 { return v.id; }

// Only the depth winners count. Marking during shading would keep overdraw.
@group(0) @binding(0) var ids: texture_2d<u32>;
@group(0) @binding(1) var<storage, read_write> seen: array<atomic<u32>>;
@compute @workgroup_size(8,8)
fn mark(@builtin(global_invocation_id) pos: vec3u) {
    if (any(pos.xy >= textureDimensions(ids))) { return; }
    let xy = vec2i(pos.xy);
    let id = textureLoad(ids,xy,0).x;
    if (id == 0u) { return; }
    // A horizontal run only needs one atomic.
    if (xy.x > 0 && textureLoad(ids,xy-vec2i(1,0),0).x == id) { return; }
    let face = id - 1u;
    atomicOr(&seen[face >> 5u],1u << (face & 31u));
}
