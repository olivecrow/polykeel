use crate::{Aabb3, FeatureId, NodeId, PartId, Revision};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DiagnosticCode {
    InvalidGeometry,
    DegenerateFace,
    NonManifold,
    SelfIntersection,
    Penetration,
    Floating,
    SupportLost,
    FloorGap,
    Disconnected,
    ExposedCoplanar,
    SweepBlocked,
    ClearanceBlocked,
    ThinFeature,
    LodDeviation,
    ProfileSelfIntersection,
    LatheAxisCrossing,
    SweepDegenerateTangent,
    SweepSelfIntersection,
    SolidifyInvalidBoundary,
    SolidifySelfIntersection,
    ChamferWidthExceeded,
    CsgInvalidInput,
    CsgBackendFailure,
    ProvenanceIncomplete,
    SelectorGuardFailed,
    ResourceBudgetExceeded,
    SubdivTransitionUnsupported,
    ModifierCycleDetected,
    CageTopologyMismatch,
    UvMappingAmbiguous,
    UvRebindRequired,
    AttachmentUnresolved,
    SceneReferenceCycle,
    RevisionConflict,
    OperationIdConflict,
    InspectFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Fatal,
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnostic_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_id: Option<String>,
    pub code: DiagnosticCode,
    pub severity: Severity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub parts: Vec<PartId>,
    pub features: Vec<FeatureId>,
    pub measurement: Value,
    pub threshold: Value,
    pub witness: Option<Map<String, Value>>,
    pub bounds: Option<Aabb3>,
    pub method: String,
    pub source_nodes: Vec<NodeId>,
    pub suggested_actions: Vec<String>,
    pub confidence: f64,
    pub revision: Revision,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub extensions: Map<String, Value>,
}

#[derive(Debug, Error)]
pub enum PolykeelError {
    #[error("invalid identifier {0:?}")]
    InvalidId(String),
    #[error("expected a blake3 digest with 64 lowercase hexadecimal digits")]
    InvalidHash,
    #[error("non-finite coordinate or scalar")]
    NonFinite,
    #[error("invalid geometry: {0}")]
    InvalidGeometry(&'static str),
    #[error("{code:?}: {message}")]
    Diagnostic {
        code: DiagnosticCode,
        message: String,
    },
    #[error("operation cancelled")]
    Cancelled,
}
