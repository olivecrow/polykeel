//! Selection predicates and snapshot-local addresses.
use crate::{Extensions, invalid, wire};
use polykeel_core::*;
use serde::{Deserialize, Serialize, Serializer};
use std::{fmt, str::FromStr};
choices! {
    SelectorDomain { Part, Instance, Feature, FaceGroup, Face, Edge, Vertex, Anchor }
    MappingQuality { Exact, Traced, Projected }
    BoundsMode { Inside, Intersects, Center }
    Space { Local, World }
    FalloffCurve { Linear, Smoothstep, Constant }
    DistanceMetric { Euclidean, Connected, Geodesic }
    ElementKind { Vertex, Edge, Face }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectorAst {
    pub domain: SelectorDomain,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<Space>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<SelectorScope>,
    #[serde(rename = "where")]
    pub predicate: SelectorExpr,
    /// Pick the nearest surviving element center before testing the count guard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nearest: Option<DVec3>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grow: Option<FaceGrowth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<SelectorGuard>,
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct FaceGrowth {
    /// No bound floods the edge-connected region. Zero retains just the seeds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<u32>,
    #[serde(
        default,
        deserialize_with = "wire::opt_angle",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_angle_deg: Option<f64>,
    #[serde(default)]
    pub stop_at_material: bool,
    #[serde(default)]
    pub stop_at_hard_edge: bool,
    #[serde(default)]
    pub stop_at_uv_seam: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SelectorScope {
    #[serde(
        default,
        deserialize_with = "wire::opt_nonempty_set",
        skip_serializing_if = "Option::is_none"
    )]
    pub parts: Option<Vec<PartId>>,
    #[serde(
        default,
        deserialize_with = "wire::opt_nonempty_tags",
        skip_serializing_if = "Option::is_none"
    )]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Aabb3>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SelectorGuard {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_count: Option<ExpectedCount>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_mapping: Option<MappingQuality>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_split: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_merged: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Semantic {
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub id: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub tag: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub role: Option<String>,
    #[serde(
        default,
        deserialize_with = "wire::opt_text",
        skip_serializing_if = "Option::is_none"
    )]
    pub origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generated_by: Option<NodeId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub material: Option<MaterialSlotId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face_group: Option<FaceGroupId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Geometric {
    All {},
    Island {
        #[serde(skip_serializing_if = "Option::is_none")]
        vertex: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        edge: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        face: Option<u32>,
    },
    Indices {
        #[serde(deserialize_with = "wire::nonempty_set")]
        indices: Vec<u32>,
    },
    Endpoints {
        vertices: [u32; 2],
    },
    NearPoint {
        point: DVec3,
        #[serde(deserialize_with = "wire::nonnegative")]
        radius: f64,
    },
    Sides {
        count: u32,
    },
    Loose {},
    NormalWithin {
        #[serde(deserialize_with = "wire::direction")]
        normal: DVec3,
        #[serde(deserialize_with = "wire::angle")]
        angle_deg: f64,
    },
    Top {
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        axis: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        tolerance: Option<f64>,
    },
    Boundary {},
    Convex {},
    Concave {},
    CutBoundary {
        #[serde(
            default,
            deserialize_with = "wire::opt_text",
            skip_serializing_if = "Option::is_none"
        )]
        tag: Option<String>,
    },
    Sharp {
        #[serde(
            default,
            deserialize_with = "wire::opt_angle",
            skip_serializing_if = "Option::is_none"
        )]
        min_angle_deg: Option<f64>,
    },
    Area {
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        min: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        max: Option<f64>,
    },
    Length {
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        min: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        max: Option<f64>,
    },
    Bounds {
        bounds: Aabb3,
        #[serde(skip_serializing_if = "Option::is_none")]
        mode: Option<BoundsMode>,
        #[serde(skip_serializing_if = "Option::is_none")]
        space: Option<Space>,
    },
    Exposed {
        #[serde(
            default,
            deserialize_with = "wire::opt_direction",
            skip_serializing_if = "Option::is_none"
        )]
        direction: Option<DVec3>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        tolerance: Option<f64>,
    },
    Crease {
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        min: Option<f64>,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        max: Option<f64>,
    },
    UvSeam {},
    HardEdge {},
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Relational {
    SupportedBy {
        target: RelationalTarget,
    },
    AttachedTo {
        target: RelationalTarget,
    },
    AdjacentTo {
        target: RelationalTarget,
        #[serde(
            default,
            deserialize_with = "wire::opt_nonnegative",
            skip_serializing_if = "Option::is_none"
        )]
        tolerance: Option<f64>,
    },
    Inside {
        target: RelationalTarget,
    },
    Near {
        target: RelationalTarget,
        #[serde(deserialize_with = "wire::nonnegative")]
        max_distance: f64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case", deny_unknown_fields)]
pub enum SpatialMask {
    Sphere {
        space: Space,
        center: DVec3,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(deserialize_with = "wire::nonnegative")]
        falloff: f64,
        curve: FalloffCurve,
        #[serde(
            default,
            deserialize_with = "mask_metric",
            skip_serializing_if = "Option::is_none"
        )]
        distance_metric: Option<DistanceMetric>,
        #[serde(skip_serializing_if = "Option::is_none")]
        invert: Option<bool>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Box {
        space: Space,
        min: DVec3,
        #[serde(deserialize_with = "wire::size3")]
        size: DVec3,
        #[serde(deserialize_with = "wire::nonnegative")]
        falloff: f64,
        curve: FalloffCurve,
        #[serde(
            default,
            deserialize_with = "mask_metric",
            skip_serializing_if = "Option::is_none"
        )]
        distance_metric: Option<DistanceMetric>,
        #[serde(skip_serializing_if = "Option::is_none")]
        invert: Option<bool>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Capsule {
        space: Space,
        start: DVec3,
        end: DVec3,
        #[serde(deserialize_with = "wire::positive")]
        radius: f64,
        #[serde(deserialize_with = "wire::nonnegative")]
        falloff: f64,
        curve: FalloffCurve,
        #[serde(
            default,
            deserialize_with = "mask_metric",
            skip_serializing_if = "Option::is_none"
        )]
        distance_metric: Option<DistanceMetric>,
        #[serde(skip_serializing_if = "Option::is_none")]
        invert: Option<bool>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
    Plane {
        space: Space,
        origin: DVec3,
        #[serde(deserialize_with = "wire::direction")]
        normal: DVec3,
        #[serde(deserialize_with = "wire::nonnegative")]
        falloff: f64,
        curve: FalloffCurve,
        #[serde(
            default,
            deserialize_with = "mask_metric",
            skip_serializing_if = "Option::is_none"
        )]
        distance_metric: Option<DistanceMetric>,
        #[serde(skip_serializing_if = "Option::is_none")]
        invert: Option<bool>,
        #[serde(default, skip_serializing_if = "Extensions::is_empty")]
        extensions: Extensions,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ElementRef {
    pub part: PartId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<InstanceId>,
    pub revision: Revision,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_hash: Option<ContentHash>,
    pub kind: ElementKind,
    #[serde(deserialize_with = "wire::nonempty_set")]
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ExpectedCount {
    Exact(u64),
    Range { min: u64, max: u64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectorExpr {
    Semantic(Semantic),
    Geometric(Geometric),
    Relational(Relational),
    And(#[serde(deserialize_with = "wire::min_items::<_, _, 1>")] Vec<Self>),
    Or(#[serde(deserialize_with = "wire::min_items::<_, _, 1>")] Vec<Self>),
    Not(Box<Self>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RelationalTarget {
    Part(PartId),
    Selector(Box<SelectorAst>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EditTarget {
    Snapshot(SnapshotTarget),
    Element(ElementRef),
    Selector(Box<SelectorAst>),
}

impl ElementRef {
    /// Verify a resolved input snapshot before dereferencing its element indices.
    pub fn validate_snapshot(
        &self,
        revision: Revision,
        hash: ContentHash,
        count: usize,
    ) -> Result<(), PolykeelError> {
        if self.revision != revision || self.snapshot_hash.is_some_and(|h| h != hash) {
            return Err(PolykeelError::Diagnostic {
                code: DiagnosticCode::RevisionConflict,
                message: format!("stale snapshot for {}", self.part),
            });
        }
        if self.indices.is_empty() || self.indices.iter().any(|&index| index as usize >= count) {
            return Err(invalid("empty or out-of-range element selection"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SnapshotElement {
    Vertex(u32),
    Edge(u32),
    Face(u32),
    Feature(FeatureId),
    Tag(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(try_from = "String")]
pub struct SnapshotTarget {
    pub part: PartId,
    pub instance: Option<InstanceId>,
    pub element: Option<SnapshotElement>,
}

impl SnapshotTarget {
    pub fn parse(input: &str) -> Result<Self, PolykeelError> {
        input.parse()
    }
}

impl FromStr for SnapshotTarget {
    type Err = PolykeelError;
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let bad = || PolykeelError::InvalidId(input.to_owned());
        let (part, tail) = match input.split_once('/') {
            None => {
                return Ok(Self {
                    part: input.parse()?,
                    instance: None,
                    element: None,
                });
            }
            Some(pair) => pair,
        };
        let (instance, element) = match tail.split_once('/') {
            Some((id, rest)) => (Some(id.parse()?), rest),
            None => (None, tail),
        };
        let (kind, token) = element.split_once(':').ok_or_else(bad)?;
        let index = || {
            if token.len() > 1 && token.starts_with('0')
                || !token.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(bad());
            }
            token.parse().map_err(|_| bad())
        };
        let element = match kind {
            "v" => SnapshotElement::Vertex(index()?),
            "e" => SnapshotElement::Edge(index()?),
            "f" => SnapshotElement::Face(index()?),
            "feature" => SnapshotElement::Feature(token.parse()?),
            "tag" => SnapshotElement::Tag(wire::checked_id(token.to_owned())?),
            _ => return Err(bad()),
        };
        Ok(Self {
            part: part.parse()?,
            instance,
            element: Some(element),
        })
    }
}

impl TryFrom<String> for SnapshotTarget {
    type Error = PolykeelError;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl fmt::Display for SnapshotTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.part)?;
        if let Some(id) = &self.instance {
            write!(f, "/{id}")?;
        }
        match &self.element {
            None => Ok(()),
            Some(SnapshotElement::Vertex(i)) => write!(f, "/v:{i}"),
            Some(SnapshotElement::Edge(i)) => write!(f, "/e:{i}"),
            Some(SnapshotElement::Face(i)) => write!(f, "/f:{i}"),
            Some(SnapshotElement::Tag(tag)) => write!(f, "/tag:{tag}"),
            Some(SnapshotElement::Feature(id)) => write!(f, "/feature:{id}"),
        }
    }
}

impl Serialize for SnapshotTarget {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

fn mask_metric<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<DistanceMetric>, D::Error> {
    let metric = Option::<DistanceMetric>::deserialize(de)?;
    if metric == Some(DistanceMetric::Geodesic) {
        return Err(serde::de::Error::custom(
            "geodesic requires soft_move.distance_metric, not a spatial mask",
        ));
    }
    Ok(metric)
}
