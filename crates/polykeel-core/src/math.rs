use crate::{DMat4, DQuat, DVec3, PolykeelError};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aabb3 {
    pub min: DVec3,
    pub max: DVec3,
}

impl Aabb3 {
    pub fn from_points(points: &[DVec3]) -> Option<Self> {
        let &first = points.first()?;
        let mut bounds = Self {
            min: first,
            max: first,
        };
        for &p in points {
            if !p.is_finite() {
                return None;
            }
            bounds.min = bounds.min.min(p);
            bounds.max = bounds.max.max(p);
        }
        Some(bounds)
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn center(self) -> DVec3 {
        (self.min + self.max) * 0.5
    }
    pub fn size(self) -> DVec3 {
        self.max - self.min
    }
    pub fn diagonal(self) -> f64 {
        self.size().length()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transform3 {
    pub translation: DVec3,
    pub rotation: DQuat,
    pub scale: DVec3,
}

impl Default for Transform3 {
    fn default() -> Self {
        Self {
            translation: DVec3::ZERO,
            rotation: DQuat::IDENTITY,
            scale: DVec3::ONE,
        }
    }
}

impl Transform3 {
    pub fn matrix(self) -> Result<DMat4, PolykeelError> {
        if !self.translation.is_finite() || !self.rotation.is_finite() || !self.scale.is_finite() {
            return Err(PolykeelError::NonFinite);
        }
        if !self.rotation.is_normalized() || self.scale.abs().min_element() == 0.0 {
            return Err(PolykeelError::InvalidGeometry(
                "non-unit rotation or singular scale",
            ));
        }
        Ok(DMat4::from_scale_rotation_translation(
            self.scale,
            self.rotation,
            self.translation,
        ))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tolerance {
    pub abs: f64,
    pub rel: f64,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self {
            abs: 1e-6,
            rel: 1e-9,
        }
    }
}

impl Tolerance {
    pub fn at(self, diagonal: f64) -> f64 {
        self.abs.max(diagonal * self.rel)
    }
}
