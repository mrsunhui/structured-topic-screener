//! Rubric definition and validation.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub const DEFAULT_RUBRIC_ID: &str = "rubric_v0.1";
pub const RUBRIC_V0_1_JSON: &str = include_str!("../assets/rubric_v0_1.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateDef {
    pub code: String,
    pub text: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub na_allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DimensionDef {
    pub code: String,
    pub name: String,
    /// Integer basis points; all dimensions must add to 10000.
    pub weight_bp: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemDef {
    pub code: String,
    pub dim: String,
    pub name: String,
    /// Five anchors: index 0 = score 0, ... index 4 = score 4.
    pub anchors: Vec<String>,
    #[serde(default)]
    pub na_allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BandDef {
    pub grade: String,
    #[serde(default)]
    pub min_total: Option<u32>,
    #[serde(default)]
    pub min_dim: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rubric {
    pub rubric_id: String,
    pub label: String,
    #[serde(default)]
    pub title: String,
    pub formula_version: String,
    #[serde(default)]
    pub published_at: String,
    pub gates: Vec<GateDef>,
    pub dimensions: Vec<DimensionDef>,
    pub items: Vec<ItemDef>,
    pub bands: Vec<BandDef>,
    #[serde(default)]
    pub missing_policy: serde_json::Value,
    #[serde(default)]
    pub notes: String,
}

impl Rubric {
    pub fn default_v0_1() -> Self {
        let r: Rubric = serde_json::from_str(RUBRIC_V0_1_JSON)
            .expect("embedded rubric_v0_1.json must be valid JSON");
        r.validate().expect("embedded rubric must be valid");
        r
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.gates.is_empty() {
            return Err("rubric has no gates".into());
        }
        if self.dimensions.is_empty() {
            return Err("rubric has no dimensions".into());
        }
        let mut codes = HashSet::new();
        for gate in &self.gates {
            if !codes.insert(("gate", gate.code.as_str())) {
                return Err(format!("duplicate gate code: {}", gate.code));
            }
        }
        let dim_codes: HashSet<&str> = self.dimensions.iter().map(|d| d.code.as_str()).collect();
        if dim_codes.len() != self.dimensions.len() {
            return Err("duplicate dimension code".into());
        }
        let total_w: u32 = self.dimensions.iter().map(|d| d.weight_bp).sum();
        if total_w != 10_000 {
            return Err(format!(
                "dimension weights sum to {total_w}, expected 10000"
            ));
        }
        let mut item_codes = HashSet::new();
        for item in &self.items {
            if !item_codes.insert(item.code.as_str()) {
                return Err(format!("duplicate item code: {}", item.code));
            }
            if !dim_codes.contains(item.dim.as_str()) {
                return Err(format!(
                    "item {} has unknown dimension {}",
                    item.code, item.dim
                ));
            }
            if item.anchors.len() != 5 {
                return Err(format!(
                    "item {} has {} anchors, expected 5",
                    item.code,
                    item.anchors.len()
                ));
            }
            if item.anchors.iter().any(|a| a.trim().is_empty()) {
                return Err(format!("item {} has an empty anchor", item.code));
            }
        }
        for dim in &self.dimensions {
            if !self.items.iter().any(|i| i.dim == dim.code) {
                return Err(format!("dimension {} has no items", dim.code));
            }
        }
        if self.bands.is_empty() {
            return Err("rubric has no bands".into());
        }
        let mut grades = HashSet::new();
        for band in &self.bands {
            if !grades.insert(band.grade.as_str()) {
                return Err(format!("duplicate band grade: {}", band.grade));
            }
            if band.min_total.is_none() && band.min_dim.is_none() {
                // This is the fallback band; it must be last. Verified below.
                if band.grade != self.bands.last().unwrap().grade {
                    return Err("fallback band must be last".into());
                }
            }
        }
        Ok(())
    }

    pub fn gate(&self, code: &str) -> Option<&GateDef> {
        self.gates.iter().find(|g| g.code == code)
    }

    pub fn dimension(&self, code: &str) -> Option<&DimensionDef> {
        self.dimensions.iter().find(|d| d.code == code)
    }

    pub fn item(&self, code: &str) -> Option<&ItemDef> {
        self.items.iter().find(|i| i.code == code)
    }

    pub fn items_of_dim(&self, dim: &str) -> Vec<&ItemDef> {
        self.items.iter().filter(|i| i.dim == dim).collect()
    }

    pub fn canonical_json(&self) -> String {
        canonical_json(self)
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// serde_json's default Map is key-sorted (BTreeMap) without `preserve_order`.
pub fn canonical_json<T: Serialize + ?Sized>(value: &T) -> String {
    serde_json::to_string(value).expect("value must serialize")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_rubric_is_valid_and_has_17_items() {
        let r = Rubric::default_v0_1();
        assert_eq!(r.gates.len(), 6);
        assert_eq!(r.dimensions.len(), 5);
        assert_eq!(r.items.len(), 17);
        assert_eq!(
            r.dimensions.iter().map(|d| d.weight_bp).sum::<u32>(),
            10_000
        );
    }

    #[test]
    fn rubric_hash_is_stable() {
        let r = Rubric::default_v0_1();
        let a = sha256_hex(r.canonical_json().as_bytes());
        let b = sha256_hex(r.canonical_json().as_bytes());
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
    }
}
