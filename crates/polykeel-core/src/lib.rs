//! Geometry is right-handed, +Y up, +Z forward, in metres, exterior CCW, quaternions XYZW.
mod diagnostic;
mod identity;
mod math;

pub use diagnostic::*;
pub use glam::{DMat4, DQuat, DVec2, DVec3};
pub use identity::*;
pub use math::*;

use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn check(&self) -> Result<(), PolykeelError> {
        if self.is_cancelled() {
            Err(PolykeelError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputePolicy {
    #[default]
    CpuOnly,
    Auto,
    PreferGpu,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OverlayDto {
    Point {
        position: DVec3,
        color: [f32; 4],
    },
    Line {
        start: DVec3,
        end: DVec3,
        color: [f32; 4],
    },
    Box {
        bounds: Aabb3,
        color: [f32; 4],
    },
    /// Screen-space text, in pixels.
    Text {
        position: DVec2,
        text: String,
        color: [f32; 4],
    },
    /// World-space attachment with a screen-space caption.
    Label {
        anchor: DVec3,
        text: String,
        color: [f32; 4],
    },
}
