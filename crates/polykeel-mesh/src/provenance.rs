use crate::Result;
use polykeel_core::{FeatureId, PartId, PolykeelError};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MappingQuality {
    Exact,
    Traced,
    Projected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MappingShape {
    OneToOne,
    Split,
    Merged,
    ManyToMany,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub struct ProvenanceRecord {
    pub owner: PartId,
    pub origin: FeatureId,
    pub operation: String,
    pub role: String,
    pub tags: Vec<String>,
    pub mapping_quality: MappingQuality,
    pub mapping_shape: MappingShape,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub struct ProvenanceId(pub u32);

#[derive(Clone, Debug, Default)]
pub struct ProvenanceTable {
    records: Vec<ProvenanceRecord>,
    // Keep strings in one place. Hash collisions still require record equality.
    buckets: HashMap<u64, Vec<ProvenanceId>>,
}

impl ProvenanceTable {
    /// Editing only interns new records. On failure drop that suffix,
    /// preserving all existing record IDs without copying their strings.
    pub fn transaction<T>(&mut self, apply: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let n = self.records.len();
        let result = apply(self);
        if result.is_err() && self.records.len() > n {
            self.records.truncate(n);
            self.buckets.retain(|_, ids| {
                ids.retain(|id| (id.0 as usize) < n);
                !ids.is_empty()
            });
        }
        result
    }

    pub fn intern(&mut self, record: ProvenanceRecord) -> Result<ProvenanceId> {
        let mut h = DefaultHasher::new();
        record.hash(&mut h);
        let bucket = self.buckets.entry(h.finish()).or_default();
        for &id in bucket.iter() {
            if self.records[id.0 as usize] == record {
                return Ok(id);
            }
        }
        let id = ProvenanceId(
            self.records
                .len()
                .try_into()
                .map_err(|_| PolykeelError::InvalidGeometry("provenance table exceeds u32"))?,
        );
        self.records.push(record);
        bucket.push(id);
        Ok(id)
    }

    pub fn get(&self, id: ProvenanceId) -> Option<&ProvenanceRecord> {
        self.records.get(id.0 as usize)
    }
    pub fn records(&self) -> &[ProvenanceRecord] {
        &self.records
    }
    pub fn len(&self) -> usize {
        self.records.len()
    }
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}
