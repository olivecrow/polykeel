//! The concise request expands here so every caller uses the same sampling policy.
use super::*;
use serde::{Deserializer, de::Error};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Quick {
    precision: Preset,
}

impl Settings {
    pub(in crate::asset) fn read<'de, D: Deserializer<'de>>(
        d: D,
    ) -> std::result::Result<Option<Self>, D::Error> {
        let Some(raw) = Option::<Value>::deserialize(d)? else {
            return Ok(None);
        };
        if raw.get("precision").is_none() {
            return serde_json::from_value(raw)
                .map(Some)
                .map_err(D::Error::custom);
        }
        let Quick { precision } = serde_json::from_value(raw).map_err(D::Error::custom)?;
        Ok(Some(Self::automatic(precision)))
    }

    fn automatic(preset: Preset) -> Self {
        // Grid 1 and grid 2 share 26 directions. Match their pixel centres as
        // well, then rely on the tiled precise pass to retain all Standard views.
        Self {
            automatic: true,
            preset,
            resolution: (preset == Preset::Fast).then_some(1024),
            projection: if preset == Preset::Precise {
                Projection::Both
            } else {
                Projection::Orthographic
            },
            tiles: (preset != Preset::Fast).then(Tiles::default),
            containment: true,
            ..Self::default()
        }
    }
}
