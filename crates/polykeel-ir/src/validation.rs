use crate::{invalid, scene::*, selector::*, wire};
use polykeel_core::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Display,
};

type Result<T = ()> = std::result::Result<T, PolykeelError>;

pub(crate) fn lookup<'a, K: Ord + Display, V>(
    table: &'a BTreeMap<K, V>,
    id: &K,
    kind: &str,
) -> Result<&'a V> {
    table
        .get(id)
        .ok_or_else(|| invalid(format!("missing {kind} '{id}'")))
}

impl PartDef {
    pub fn active_modifiers(&self) -> &[ModifierDef] {
        self.variants
            .get(&self.variant.unwrap_or(Variant::Default))
            .and_then(|v| v.modifiers.as_deref())
            .unwrap_or(&self.modifiers)
    }
}

impl EditTarget {
    pub fn single_part(&self, revision: Revision) -> Result<&PartId> {
        match self {
            Self::Snapshot(s) => Ok(&s.part),
            Self::Element(e) if e.revision == revision => Ok(&e.part),
            Self::Element(_) => Err(PolykeelError::Diagnostic {
                code: DiagnosticCode::RevisionConflict,
                message: "element revision differs from base_revision".into(),
            }),
            Self::Selector(s) => match s.scope.as_ref().and_then(|scope| scope.parts.as_deref()) {
                Some([part]) => Ok(part),
                _ => Err(invalid("edit selector must identify one part")),
            },
        }
    }
}

impl TextureBinding {
    pub fn validate(&self) -> Result {
        if self.resource.is_some() == self.uri.is_some() {
            return Err(invalid("texture needs exactly one of resource and uri"));
        }
        Ok(())
    }
}

impl SelectorAst {
    pub fn validate(&self) -> Result {
        if self.grow.is_some() && self.domain != SelectorDomain::Face {
            return Err(invalid("grow requires a face selector"));
        }
        if self.nearest.is_some()
            && !matches!(
                self.domain,
                SelectorDomain::Face | SelectorDomain::Vertex | SelectorDomain::Edge
            )
        {
            return Err(invalid("nearest requires a vertex, edge or face domain"));
        }
        if let Some(ExpectedCount::Range { min, max }) =
            self.guard.as_ref().and_then(|g| g.expected_count.as_ref())
            && min > max
        {
            return Err(invalid("inverted selector count"));
        }
        self.predicate.check_domain(self.domain)?;
        self.predicate.visit(None)
    }
}

impl SelectorExpr {
    fn check_domain(&self, d: SelectorDomain) -> Result {
        use SelectorDomain as D;
        match self {
            Self::Geometric(g) => {
                let valid = match g {
                    Geometric::Endpoints { .. } => d == D::Edge,
                    Geometric::Sides { .. } => d == D::Face,
                    Geometric::Loose {} => matches!(d, D::Vertex | D::Edge),
                    Geometric::Island { .. }
                    | Geometric::NearPoint { .. }
                    | Geometric::Indices { .. } => matches!(d, D::Vertex | D::Edge | D::Face),
                    _ => true,
                };
                if !valid {
                    return Err(invalid("predicate does not apply to this element domain"));
                }
            }
            Self::And(items) | Self::Or(items) => {
                for p in items {
                    p.check_domain(d)?;
                }
            }
            Self::Not(child) => child.check_domain(d)?,
            _ => {}
        }
        Ok(())
    }
    fn visit(&self, scene: Option<&SceneDocument>) -> Result {
        match self {
            Self::Semantic(s) => {
                if s == &Semantic::default() {
                    return Err(invalid("empty semantic selector"));
                }
                if let Some(scene) = scene {
                    if let Some(node) = &s.generated_by {
                        lookup(&scene.nodes, node, "node")?;
                    }
                    if let Some(m) = &s.material {
                        lookup(&scene.materials, m, "material")?;
                    }
                }
            }
            Self::Geometric(g) => match g {
                Geometric::Island { vertex, edge, face }
                    if [vertex, edge, face].iter().filter(|x| x.is_some()).count() != 1 =>
                {
                    return Err(invalid(
                        "island requires exactly one vertex, edge or face seed",
                    ));
                }
                Geometric::Endpoints { vertices: [a, b] } if a == b => {
                    return Err(invalid("identical endpoints"));
                }
                Geometric::Sides { count } if *count < 3 => {
                    return Err(invalid("a polygon requires three sides"));
                }
                Geometric::Bounds { bounds, .. } if bounds.min.cmpgt(bounds.max).any() => {
                    return Err(invalid("inverted bounds"));
                }
                Geometric::Area { min, max }
                | Geometric::Length { min, max }
                | Geometric::Crease { min, max } => {
                    if min.zip(*max).is_some_and(|(a, b)| a > b)
                        || (min.is_none()
                            && max.is_none()
                            && !matches!(g, Geometric::Crease { .. }))
                    {
                        return Err(invalid("invalid selector interval"));
                    }
                }
                _ => {}
            },
            Self::Relational(r) => {
                let (Relational::SupportedBy { target }
                | Relational::AttachedTo { target }
                | Relational::AdjacentTo { target, .. }
                | Relational::Inside { target }
                | Relational::Near { target, .. }) = r;
                match (target, scene) {
                    (RelationalTarget::Part(p), Some(s)) => {
                        s.part(p)?;
                    }
                    (RelationalTarget::Selector(nested), Some(s)) => s.selector(nested)?,
                    (RelationalTarget::Selector(nested), None) => nested.validate()?,
                    _ => {}
                }
            }
            Self::And(items) | Self::Or(items) => {
                for item in items {
                    item.visit(scene)?
                }
            }
            Self::Not(item) => item.visit(scene)?,
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Output {
    Mesh,
    Profile,
    Field,
}

impl NodeOp {
    fn output(&self) -> Output {
        match self {
            Self::Profile { .. } | Self::ProfileBoolean { .. } => Output::Profile,
            Self::FieldPrimitive { .. }
            | Self::FieldBoolean { .. }
            | Self::FieldTransform { .. }
            | Self::FieldDisplace { .. } => Output::Field,
            _ => Output::Mesh,
        }
    }

    pub(crate) fn validate_shape(&self) -> Result {
        use NodeOp::*;
        match self {
            FieldPrimitive {
                shape,
                center,
                radius,
                start,
                end,
                min,
                size,
                axis,
                major_radius,
                minor_radius,
                radii,
                height,
                bottom_radius,
                top_radius,
                normal,
                offset,
                amplitude,
                frequency,
                octaves,
                seed,
                ..
            } => {
                let count = [
                    center.is_some(),
                    radius.is_some(),
                    start.is_some(),
                    end.is_some(),
                    min.is_some(),
                    size.is_some(),
                    axis.is_some(),
                    major_radius.is_some(),
                    minor_radius.is_some(),
                    radii.is_some(),
                    height.is_some(),
                    bottom_radius.is_some(),
                    top_radius.is_some(),
                    normal.is_some(),
                    offset.is_some(),
                    amplitude.is_some(),
                    frequency.is_some(),
                    octaves.is_some(),
                    seed.is_some(),
                ]
                .into_iter()
                .filter(|&set| set)
                .count();
                let valid = match shape {
                    FieldShape::Sphere => count == 2 && center.is_some() && radius.is_some(),
                    FieldShape::Capsule => {
                        count == 3 && start.is_some() && end.is_some() && radius.is_some()
                    }
                    FieldShape::Box => count == 2 && min.is_some() && size.is_some(),
                    FieldShape::RoundedBox => {
                        count == 3 && min.is_some() && size.is_some() && radius.is_some()
                    }
                    FieldShape::Cylinder => {
                        count == 4
                            && center.is_some()
                            && axis.is_some()
                            && radius.is_some()
                            && height.is_some_and(|h| h > 0.)
                    }
                    FieldShape::Ellipsoid => {
                        count == 2
                            && center.is_some()
                            && radii.as_ref().is_some_and(|r| r.min_element() > 0.)
                    }
                    FieldShape::Cone => {
                        count == 5
                            && center.is_some()
                            && axis.is_some()
                            && bottom_radius
                                .zip(*top_radius)
                                .is_some_and(|(b, t)| b + t > 0.)
                            && height.is_some_and(|h| h > 0.)
                    }
                    FieldShape::Plane => {
                        count == 2
                            && normal.as_deref().is_some_and(|n| *n != DVec3::ZERO)
                            && offset.is_some()
                    }
                    FieldShape::HeightNoise => {
                        count == 5
                            && height.is_some()
                            && amplitude.is_some()
                            && frequency.is_some()
                            && matches!(octaves, Some(1..=32))
                            && seed.is_some()
                    }
                    FieldShape::Torus => {
                        count == 4
                            && center.is_some()
                            && axis.is_some()
                            && major_radius.is_some()
                            && minor_radius.is_some()
                    }
                };
                if !valid {
                    return Err(invalid("field shape parameters do not match"));
                }
            }
            FieldDisplace { octaves, .. } if !(1..=32).contains(octaves) => {
                return Err(invalid("field displacement requires 1 to 32 octaves"));
            }
            FieldBoolean { mode, k, .. }
                if k.is_some()
                    != matches!(
                        mode,
                        FieldMode::SmoothUnion
                            | FieldMode::SmoothDifference
                            | FieldMode::SmoothIntersection
                    ) =>
            {
                return Err(invalid("only smooth field operations require k"));
            }
            Cone {
                bottom_radius,
                top_radius,
                ..
            } if *bottom_radius == 0.0 && *top_radius == 0.0 => {
                return Err(invalid("cone needs a positive radius"));
            }
            Lathe { profile_rh, .. } if profile_rh.iter().any(|p| p.x < 0.0) => {
                return Err(invalid("negative lathe radius"));
            }
            GridArray { count, .. } if count.contains(&0) => {
                return Err(invalid("zero array count"));
            }
            Extrude {
                tags_by_role: Some(tags),
                ..
            }
            | Lathe {
                tags_by_role: Some(tags),
                ..
            }
            | Loft {
                tags_by_role: Some(tags),
                ..
            } => {
                for (role, values) in tags {
                    wire::checked_id(role.clone())?;
                    if values.is_empty() || !wire::valid_strings(values, false) {
                        return Err(invalid("expected nonempty, unique role tags"));
                    }
                }
            }
            ImportMesh {
                pivot,
                pivot_anchor,
                budget,
                ..
            } => {
                if matches!(pivot, PivotSpec::Named(Pivot::Anchor)) && pivot_anchor.is_none() {
                    return Err(invalid("missing pivot_anchor"));
                }
                if budget.max_triangles.is_none()
                    && budget.max_vertices.is_none()
                    && budget.max_bytes.is_none()
                {
                    return Err(invalid("empty mesh budget"));
                }
            }
            PolyBuild {
                vertices,
                faces,
                edges,
                edge_keys,
                face_tags,
                ..
            } => {
                let invalid_index = |i: &u32| *i as usize >= vertices.len();
                if faces.iter().any(|f| {
                    f.len() < 3
                        || f.iter().any(invalid_index)
                        || f.iter().collect::<BTreeSet<_>>().len() != f.len()
                }) || edges
                    .iter()
                    .flatten()
                    .any(|e| e[0] == e[1] || e.iter().any(invalid_index))
                    || edge_keys
                        .as_ref()
                        .is_some_and(|keys| Some(keys.len()) != edges.as_ref().map(Vec::len))
                    || face_tags.as_ref().is_some_and(|tags| {
                        tags.len() != faces.len()
                            || tags.iter().any(|t| !wire::valid_strings(t, false))
                    })
                {
                    return Err(invalid("invalid polygon indices or attribute count"));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl SceneDocument {
    /// Parse the v1 wire representation. Reference checks are separate to permit forward declarations.
    pub fn parse_json(input: &str) -> Result<Self> {
        let scene: Self = wire::parse(input)?;
        for op in scene.nodes.values() {
            op.validate_shape()?
        }
        Ok(scene)
    }

    pub fn validate_references(&self) -> Result {
        self.validate_graph(None)
    }
    pub(crate) fn validate_graph(&self, previous: Option<&SceneDocument>) -> Result {
        let value = serde_json::to_value(self).map_err(|e| invalid(e.to_string()))?;
        if wire::has_null(&value) {
            return Err(PolykeelError::NonFinite);
        }
        drop(value);
        wire::checked_id(self.scene_id.clone())?;
        if self.schema_version != 1 || self.units != "m" {
            return Err(invalid("expected Scene v1 in metres"));
        }
        for key in self
            .parameters
            .keys()
            .chain(self.resources.keys())
            .chain(self.layers.keys())
            .chain(self.relations.keys())
            .chain(self.checks.keys())
            .chain(self.cameras.keys())
        {
            wire::checked_id(key.clone())?;
        }
        for material in self.materials.values() {
            for texture in material.textures.values() {
                texture.validate()?;
                if let Some(id) = &texture.resource {
                    self.resource(id, ResourceKind::Texture)?
                }
            }
        }
        let mut graph = BTreeMap::new();
        for (id, node) in &self.nodes {
            node.validate_shape()?;
            let mut deps = Vec::new();
            let mut input = |id: &NodeId, expected| self.input(id, expected, &mut deps);
            use NodeOp::*;
            match node {
                Extrude { profile, .. }
                | Sweep { profile, .. }
                | CurveShell { profile, .. }
                | Molding { profile, .. } => input(profile, Output::Profile)?,
                Loft {
                    sections,
                    closed_v,
                    caps,
                    ..
                } => {
                    let closed = closed_v.unwrap_or(false);
                    if closed && (sections.len() < 3 || caps.is_some_and(|c| c != Caps::None)) {
                        return Err(invalid("closed loft requires three sections and no caps"));
                    }
                    for (i, section) in sections.iter().enumerate() {
                        match (&section.profile, section.pole) {
                            (Some(profile), None) => input(profile, Output::Profile)?,
                            (None, Some(_)) if !closed && (i == 0 || i + 1 == sections.len()) => {}
                            _ => return Err(invalid("expected a profile or an endpoint pole")),
                        }
                    }
                    if sections.iter().all(|s| s.profile.is_none()) {
                        return Err(invalid("loft requires a profile"));
                    }
                }
                ProfileBoolean { inputs, .. } => {
                    for id in inputs {
                        input(id, Output::Profile)?
                    }
                }
                Transform {
                    input: id,
                    transform,
                    ..
                } => {
                    transform.matrix()?;
                    input(id, Output::Mesh)?;
                }
                Solidify { input: id, .. }
                | LinearArray { input: id, .. }
                | RadialArray { input: id, .. }
                | GridArray { input: id, .. }
                | Mirror { input: id, .. }
                | ProxyCollider { input: id, .. } => input(id, Output::Mesh)?,
                ProjectionCage {
                    low,
                    region_offsets,
                    ..
                } => {
                    input(low, Output::Mesh)?;
                    for region in region_offsets.iter().flatten() {
                        self.selector(&region.selector)?
                    }
                }
                Union { inputs, .. } | Intersect { inputs, .. } => {
                    for id in inputs {
                        input(id, Output::Mesh)?
                    }
                }
                Subtract { base, cutters, .. } => {
                    input(base, Output::Mesh)?;
                    for cutter in cutters {
                        input(cutter, Output::Mesh)?
                    }
                }
                FieldBoolean { inputs, .. } => {
                    for id in inputs {
                        input(id, Output::Field)?
                    }
                }
                FieldSurface { field, .. }
                | FieldTransform { input: field, .. }
                | FieldDisplace { input: field, .. } => input(field, Output::Field)?,
                ProjectDecal { target_parts, .. } => {
                    for part in target_parts {
                        self.part(part)?;
                        deps.push(format!("/parts/{part}"));
                    }
                }
                Checkpoint { resource, .. } => self.resource(resource, ResourceKind::Checkpoint)?,
                ImportMesh { resource, .. } => self.resource(resource, ResourceKind::Mesh)?,
                _ => {}
            }
            graph.insert(format!("/nodes/{id}"), deps);
        }
        for (id, p) in &self.parts {
            let mut deps = Vec::new();
            self.input(&p.geometry, Output::Mesh, &mut deps)?;
            self.material(p.material.as_ref(), &p.material_overrides)?;
            self.uv(&p.uv_attachments)?;
            for anchor in p.anchors.values() {
                if let AnchorDef::Binding { bind } = anchor {
                    self.selector(bind)?
                }
            }
            self.stack(id, &p.modifiers, &mut deps)?;
            for v in p.variants.values() {
                if let Some(g) = &v.geometry {
                    self.input(g, Output::Mesh, &mut deps)?
                }
                self.material(
                    v.material.as_ref(),
                    v.material_overrides.as_deref().unwrap_or_default(),
                )?;
                if let Some(uv) = &v.uv_attachments {
                    self.uv(uv)?
                }
                if let Some(stack) = &v.modifiers {
                    self.stack(id, stack, &mut deps)?
                }
            }
            graph.insert(format!("/parts/{id}"), deps);
        }
        for i in self.instances.values() {
            self.part(&i.part)?;
            self.material(i.material.as_ref(), &[])?;
        }
        for r in self.references.values() {
            if let Some(local) = &r.local {
                if !r.resource.is_empty() || !r.overrides.is_empty() {
                    return Err(invalid(
                        "a local group cannot reference a source or own overrides",
                    ));
                }
                local.validate_references()?;
            } else {
                self.resource(&r.resource, ResourceKind::Scene)?;
            }
            let mut seen = std::collections::BTreeSet::new();
            for item in &r.overrides {
                if !seen.insert((&item.target, &item.field)) || item.field.is_empty() {
                    return Err(invalid("duplicate or empty override field"));
                }
                wire::checked_path(&item.target)?;
            }
        }
        for name in self.active_layers.iter().flatten() {
            lookup(&self.layers, name, "layer")?;
        }
        for (name, layer) in &self.layers {
            let mut deps = Vec::new();
            for dep in layer.requires.iter().flatten() {
                let required = lookup(&self.layers, dep, "layer")?;
                if layer.enabled && !required.enabled {
                    return Err(invalid(format!(
                        "layer {name} requires disabled layer {dep}"
                    )));
                }
                deps.push(format!("/layers/{dep}"));
            }
            graph.insert(format!("/layers/{name}"), deps);
            for id in layer.parts.iter().flatten() {
                self.part(id)?;
            }
            for id in layer.references.iter().flatten() {
                lookup(&self.references, id, "reference")?;
            }
            for m in layer.modifiers.iter().flatten() {
                if !self
                    .part(&m.part)?
                    .active_modifiers()
                    .iter()
                    .any(|v| v.id() == &m.modifier_id)
                {
                    return Err(invalid(format!(
                        "missing modifier {}/{}",
                        m.part, m.modifier_id
                    )));
                }
            }
        }
        check_cycles(&graph)?;
        // A patch may introduce a complete auxiliary subgraph in any order.
        // Existing unused definitions can still serve as a scene's library.
        if let Some(previous) = previous {
            let mut pending: Vec<_> = graph.keys().filter(|k| k.starts_with("/parts/")).collect();
            let mut reachable = BTreeSet::new();
            while let Some(key) = pending.pop() {
                if reachable.insert(key) {
                    pending.extend(&graph[key]);
                }
            }
            for id in self
                .nodes
                .keys()
                .filter(|id| !previous.nodes.contains_key(*id))
            {
                if !reachable.contains(&format!("/nodes/{id}")) {
                    return Err(invalid(format!("unreachable new node {id}")));
                }
            }
        }
        for relation in self.relations.values() {
            self.relation(relation)?
        }
        for check in self.checks.values() {
            self.check(check)?
        }
        for id in self.outputs.iter().filter_map(|o| o.camera.as_ref()) {
            lookup(&self.cameras, id, "camera")?;
        }
        Ok(())
    }

    fn input(&self, id: &NodeId, expected: Output, deps: &mut Vec<String>) -> Result {
        let op = lookup(&self.nodes, id, "node")?;
        if op.output() != expected {
            return Err(invalid(format!("expected {expected:?} from node {id}")));
        }
        deps.push(format!("/nodes/{id}"));
        Ok(())
    }
    pub(crate) fn resource(&self, id: &String, kind: ResourceKind) -> Result {
        if lookup(&self.resources, id, "resource")?.kind != kind {
            return Err(invalid(format!("expected {kind:?} resource {id}")));
        }
        Ok(())
    }
    pub(crate) fn part(&self, id: &PartId) -> Result<&PartDef> {
        lookup(&self.parts, id, "part")
    }
    fn uv(&self, channels: &UvAttachments) -> Result {
        for (key, id) in channels {
            wire::checked_id(key.clone())?;
            self.resource(id, ResourceKind::UvAttachment)?;
        }
        Ok(())
    }
    fn material(&self, m: Option<&MaterialSlotId>, overrides: &[MaterialOverride]) -> Result {
        if let Some(id) = m {
            lookup(&self.materials, id, "material")?;
        }
        for item in overrides {
            self.selector(&item.selector)?;
            lookup(&self.materials, &item.material, "material")?;
        }
        Ok(())
    }
    pub(crate) fn selector(&self, s: &SelectorAst) -> Result {
        s.validate()?;
        for id in s
            .scope
            .iter()
            .flat_map(|scope| scope.parts.iter().flatten())
        {
            self.part(id)?;
        }
        s.predicate.visit(Some(self))
    }
    fn stack(&self, id: &PartId, stack: &[ModifierDef], deps: &mut Vec<String>) -> Result {
        let mut seen = BTreeSet::new();
        for m in stack {
            if !seen.insert(m.id()) {
                return Err(invalid(format!("duplicate modifier {id}/{}", m.id())));
            }
            if let Some(selector) = m.selector() {
                self.selector(selector)?
            }
            m.validate_syntax()?;
            match m {
                ModifierDef::TransferSurface { source_part, .. } => {
                    if id == source_part {
                        return Err(invalid("transfer_surface requires a different source part"));
                    }
                    self.part(source_part)?;
                    if m.enabled() {
                        deps.push(format!("/parts/{source_part}"));
                    }
                }
                ModifierDef::ProjectVertices { target_parts, .. } => {
                    if !target_parts.iter().any(|p| p != id) {
                        return Err(invalid(
                            "project_vertices needs a target other than the source",
                        ));
                    }
                    for target in target_parts.iter().filter(|p| *p != id) {
                        self.part(target)?;
                        if m.enabled() {
                            deps.push(format!("/parts/{target}"));
                        }
                    }
                }
                ModifierDef::BridgeLoops { material, .. }
                | ModifierDef::Bisect {
                    cap_material: material,
                    ..
                } => self.material(material.as_ref(), &[])?,
                ModifierDef::FieldBlend { field, .. } => self.input(field, Output::Field, deps)?,
                ModifierDef::ProjectionCage { region_offsets, .. } => {
                    for r in region_offsets.iter().flatten() {
                        self.selector(&r.selector)?
                    }
                }
                ModifierDef::SoftMove { target, .. } => self.edit_target(id, target)?,
                ModifierDef::MeshEdit { edits, .. } => {
                    for edit in edits {
                        if let Some(target) = edit.target() {
                            self.edit_target(id, target)?
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn edit_target(&self, owner: &PartId, target: &EditTarget) -> Result {
        let (part, instance) = match target {
            EditTarget::Selector(s) => return self.selector(s),
            EditTarget::Element(e) => (&e.part, &e.instance),
            EditTarget::Snapshot(s) => (&s.part, &s.instance),
        };
        if part != owner {
            return Err(invalid("edit target outside owning part"));
        }
        if let Some(i) = instance
            && &lookup(&self.instances, i, "instance")?.part != part
        {
            return Err(invalid("instance and part disagree"));
        }
        Ok(())
    }
    pub(crate) fn anchor(&self, a: &AnchorRef) -> Result {
        lookup(&self.part(&a.part)?.anchors, &a.anchor, "anchor")?;
        Ok(())
    }
    fn target(&self, target: &RelationTarget) -> Result {
        match target {
            RelationTarget::Part(id) => {
                self.part(id)?;
            }
            RelationTarget::Anchor(a) => self.anchor(a)?,
        }
        Ok(())
    }
    fn relation(&self, r: &RelationDef) -> Result {
        use RelationDef::*;
        match r {
            Attach { source, target, .. } => {
                self.anchor(source)?;
                self.anchor(target)?;
            }
            OffsetFrom { source, target, .. } | Align { source, target, .. } => {
                self.target(source)?;
                self.target(target)?;
            }
            SupportedBy { part, support, .. }
            | OnTopOf { part, support, .. }
            | Inside {
                part,
                container: support,
                ..
            } => {
                self.part(part)?;
                self.part(support)?;
            }
            Between {
                part, start, end, ..
            } => {
                self.part(part)?;
                self.target(start)?;
                self.target(end)?;
            }
            AlongPath { part, .. } => {
                self.part(part)?;
            }
            LookAt { part, target, .. } => {
                self.part(part)?;
                self.target(target)?;
            }
            SnapToSurface { part, target, .. } => {
                self.part(part)?;
                self.selector(target)?;
            }
            KeepClear {
                part, obstacles, ..
            } => {
                self.part(part)?;
                for p in obstacles {
                    self.part(p)?;
                }
            }
        }
        Ok(())
    }
    fn check(&self, c: &CheckDef) -> Result {
        use CheckDef::*;
        let ids = match c {
            Support { relations, .. } => {
                for id in relations {
                    lookup(&self.relations, id, "relation")?;
                }
                return Ok(());
            }
            Sweep {
                part,
                pivot,
                obstacles,
                ..
            } => {
                self.anchor(pivot)?;
                self.part(part)?;
                obstacles
            }
            Clearance {
                part, obstacles, ..
            } => {
                self.part(part)?;
                obstacles
            }
            Topology { parts, .. } | ExposedCoplanar { parts, .. } | Penetration { parts, .. } => {
                parts
            }
            FloorGap { parts, floor, .. } => {
                self.part(floor)?;
                parts
            }
            LodDeviation {
                part,
                cameras,
                max_silhouette_delta,
                ..
            } => {
                if max_silhouette_delta.is_some() != cameras.is_some()
                    || cameras.as_ref().is_some_and(|v| v.is_empty())
                {
                    return Err(invalid(
                        "lod_deviation needs max_silhouette_delta and nonempty cameras together",
                    ));
                }
                self.part(part)?;
                for id in cameras.iter().flatten() {
                    lookup(&self.cameras, id, "camera")?;
                }
                return Ok(());
            }
        };
        for id in ids {
            self.part(id)?;
        }
        Ok(())
    }
}

// An explicit traversal stack keeps deep chains off the process stack.
fn check_cycles(graph: &BTreeMap<String, Vec<String>>) -> Result {
    let mut done = BTreeSet::new();
    let mut active = BTreeSet::new();
    for root in graph.keys() {
        let mut stack = vec![(root, 0)];
        while let Some((id, i)) = stack.pop() {
            if done.contains(id) {
                continue;
            }
            if i == 0 && !active.insert(id) {
                let path = stack
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .chain([id.as_str()])
                    .collect::<Vec<_>>()
                    .join(" -> ");
                return Err(PolykeelError::Diagnostic {
                    code: DiagnosticCode::ModifierCycleDetected,
                    message: format!("dependency cycle: {path}"),
                });
            }
            if let Some(next) = graph[id].get(i) {
                stack.push((id, i + 1));
                stack.push((next, 0));
            } else {
                active.remove(id);
                done.insert(id);
            }
        }
    }
    Ok(())
}

impl MeshEdit {
    pub fn target(&self) -> Option<&EditTarget> {
        use MeshEdit::*;
        match self {
            AddVertex { .. } | AddEdge { .. } | ConnectEdge { .. } | CreateFace { .. } => None,
            MoveVertex { target, .. }
            | DeleteVertex { target, .. }
            | DeleteEdge { target, .. }
            | SubdivideSelected { target, .. }
            | HeightStamp { target, .. }
            | SplitEdge { target, .. }
            | DissolveEdge { target, .. }
            | DeleteFace { target, .. }
            | InsetFace { target, .. }
            | ExtrudeFace { target, .. }
            | Transform { target, .. }
            | Tag { target, .. } => Some(target),
        }
    }
}

impl ModifierDef {
    pub(crate) fn validate_syntax(&self) -> Result {
        use ModifierDef::*;
        match self {
            TransferSurface { .. }
            | Cleanup { .. }
            | LoopCut { .. }
            | Bend { .. }
            | Taper { .. }
            | Twist { .. }
            | CurveDeform { .. }
            | ProjectVertices { .. }
            | BridgeLoops { .. }
            | Bisect { .. } => {
                if self.has_modulation() {
                    return Err(invalid("unsupported mask, binding, preserve or strength"));
                }
                if matches!(self, ProjectVertices { .. }) {
                    if self
                        .selector()
                        .is_none_or(|s| s.domain != SelectorDomain::Vertex)
                    {
                        return Err(invalid("project_vertices requires a vertex selector"));
                    }
                } else if self.selector().is_some() {
                    return Err(invalid("this modifier takes no selector"));
                }
            }
            _ => {}
        }
        match self {
            TransferSurface {
                normals: Some(false),
                materials,
                uv_channels,
                ..
            } if !materials.unwrap_or(false) && uv_channels.is_empty() => {
                return Err(invalid(
                    "transfer_surface requires normals, UV channels or materials",
                ));
            }
            Cleanup {
                repair: Some(false),
                weld: Some(false),
                dissolve: Some(false),
                ..
            } => return Err(invalid("enable at least one cleanup step")),
            LoopCut { edge: [a, b], .. } if a == b => {
                return Err(invalid("loop_cut requires distinct vertex indices"));
            }
            Bend {
                interval: [a, b], ..
            }
            | Taper {
                interval: [a, b], ..
            }
            | Twist {
                interval: [a, b], ..
            } if !(b - a).is_finite() || b <= a => {
                return Err(invalid("expected an increasing deformation interval"));
            }
            CurveDeform {
                source: [a, b],
                path,
                ..
            } => {
                if !(b - a).is_finite() || b <= a {
                    return Err(invalid("curve_deform needs an increasing source interval"));
                }
                if matches!(
                    path,
                    CurvePath::CatmullRom {
                        closed: Some(true),
                        ..
                    }
                ) {
                    return Err(invalid("curve_deform requires an open path"));
                }
            }
            BridgeLoops {
                first,
                second,
                offset,
                ..
            } => {
                if first.len() != second.len()
                    || *offset as usize >= second.len()
                    || first.iter().chain(second).collect::<BTreeSet<_>>().len() != 2 * first.len()
                {
                    return Err(invalid(
                        "bridge_loops requires disjoint equal rings and an in-range offset",
                    ));
                }
            }
            Bisect {
                cap: false,
                cap_material,
                tag,
                ..
            } if cap_material.is_some() || tag.is_some() => {
                return Err(invalid("cap_material and tag require cap"));
            }
            UvProject {
                check_instance_phase: Some(true),
                method,
                space,
                output,
                ..
            } if *output != UvOutput::Authored
                || !matches!(
                    (method, space),
                    (UvMethod::WorldTiled, _)
                        | (UvMethod::Box | UvMethod::Planar, Some(Space::World))
                ) =>
            {
                return Err(invalid(
                    "check_instance_phase requires authored world box or planar UVs",
                ));
            }
            Fair { strength: None, .. } => return Err(invalid("fair requires strength")),
            EdgeFinish {
                width: 0.0,
                weighted_normals: false,
                ..
            } => return Err(invalid("zero width requires weighted normals")),
            SoftMove { mask: Some(_), .. }
            | SoftMove {
                binding: Some(_), ..
            } => {
                return Err(invalid(
                    "soft_move uses target and falloff. Separate mask and binding are unsupported",
                ));
            }
            SoftMove {
                translation: None,
                rotation_xyzw: None,
                scale: None,
                ..
            } => return Err(invalid("missing soft_move transform")),
            UvTransform {
                scale: None,
                offset: None,
                rotate_deg: None,
                flip_u: None,
                flip_v: None,
                ..
            } => return Err(invalid("missing UV transform")),
            MeshEdit { edits, .. } => {
                for edit in edits {
                    match edit {
                        crate::MeshEdit::HeightStamp {
                            direction,
                            up,
                            size,
                            height,
                            png_hex,
                            ..
                        } if !size.is_finite()
                            || size.min_element() <= 0.
                            || *height == 0.
                            || !height.is_finite()
                            || direction
                                .try_normalize()
                                .and_then(|d| up.cross(d).try_normalize())
                                .is_none()
                            || png_hex.is_empty()
                            || png_hex.len() > 16 * 1024 * 1024
                            || !png_hex.len().is_multiple_of(2)
                            || !png_hex.bytes().all(|b| b.is_ascii_hexdigit()) =>
                        {
                            return Err(invalid(
                                "height_stamp needs a PNG (up to 8 MiB), independent direction/up, positive size and nonzero height",
                            ));
                        }
                        crate::MeshEdit::SubdivideSelected { levels, .. }
                            if !(1..=10).contains(levels) =>
                        {
                            return Err(invalid("local subdivision levels must be in 1..=10"));
                        }
                        crate::MeshEdit::MoveVertex {
                            position,
                            translation,
                            ..
                        } if position.is_some() == translation.is_some() => {
                            return Err(invalid("move_vertex requires position or translation"));
                        }
                        crate::MeshEdit::Transform {
                            translation: None,
                            rotation_xyzw: None,
                            scale: None,
                            ..
                        } => return Err(invalid("missing mesh transform")),
                        crate::MeshEdit::AddEdge { vertices, .. }
                        | crate::MeshEdit::ConnectEdge { vertices, .. }
                            if vertices[0] == vertices[1] =>
                        {
                            return Err(invalid("identical edge endpoints"));
                        }
                        crate::MeshEdit::CreateFace { vertices, .. }
                            if vertices.len() < 3
                                || vertices.iter().collect::<BTreeSet<_>>().len()
                                    != vertices.len() =>
                        {
                            return Err(invalid("invalid polygon"));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}
