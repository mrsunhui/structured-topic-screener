//! Deterministic scoring engine for the structured topic maturity screener.
//!
//! All arithmetic uses exact rational numbers for comparisons. Floating point is
//! only produced for display in JSON output.

use crate::rubric::Rubric;
use num_rational::Ratio;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GateValue {
    Pass,
    Fail,
    Na,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateResult {
    pub value: GateValue,
    #[serde(default)]
    pub note: String,
}

pub type GateMap = BTreeMap<String, GateResult>;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ItemScore {
    #[serde(default)]
    pub score: Option<u8>,
    #[serde(default)]
    pub na: bool,
    #[serde(default)]
    pub evidence: String,
}

pub type ScoreMap = BTreeMap<String, ItemScore>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationIssue {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub field: Option<String>,
}

impl ValidationIssue {
    fn field(code: &str, message: impl Into<String>, field: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            field: Some(field.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DimensionScore {
    pub code: String,
    pub name: String,
    pub weight_bp: u32,
    pub mean_04: Option<f64>,
    pub mean_100: Option<f64>,
    pub n_used: usize,
    pub n_na: usize,
    pub n_missing: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Computed {
    pub formula_version: String,
    pub dimensions: Vec<DimensionScore>,
    pub total_04: Option<f64>,
    pub total_100: Option<f64>,
    pub band: Option<String>,
    pub min_dim: Option<f64>,
    pub complete: bool,
    pub warnings: Vec<String>,
}

/// True only if every gate is pass, or an explicitly allowed `na` with a note.
/// Callers should still validate missing gates with `validate_gates`.
pub fn gate_is_passed(rubric: &Rubric, gates: &GateMap) -> bool {
    rubric.gates.iter().all(|def| match gates.get(&def.code) {
        Some(GateResult {
            value: GateValue::Pass,
            ..
        }) => true,
        Some(GateResult {
            value: GateValue::Na,
            note,
        }) => def.na_allowed && !note.trim().is_empty(),
        _ => false,
    })
}

/// Validate gate entries. Failed gates are also reported as issues; the caller can
/// use this both for submission checks and for showing "what is missing".
pub fn validate_gates(rubric: &Rubric, gates: &GateMap) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();
    for def in &rubric.gates {
        let Some(entry) = gates.get(&def.code) else {
            issues.push(ValidationIssue::field(
                "GATE_MISSING",
                format!("门槛 {}（{}）尚未填写", def.code, def.text),
                &def.code,
            ));
            continue;
        };
        match entry.value {
            GateValue::Pass => {}
            GateValue::Fail => {
                if entry.note.trim().is_empty() {
                    issues.push(ValidationIssue::field(
                        "GATE_NOTE_REQUIRED",
                        format!("门槛 {} 未通过时必须写理由", def.code),
                        &def.code,
                    ));
                }
                issues.push(ValidationIssue::field(
                    "GATE_NOT_PASSED",
                    format!("门槛 {}（{}）未通过", def.code, def.text),
                    &def.code,
                ));
            }
            GateValue::Na => {
                if !def.na_allowed {
                    issues.push(ValidationIssue::field(
                        "GATE_NA_NOT_ALLOWED",
                        format!("门槛 {} 不允许标NA", def.code),
                        &def.code,
                    ));
                }
                if entry.note.trim().is_empty() {
                    issues.push(ValidationIssue::field(
                        "GATE_NA_REASON_REQUIRED",
                        format!("门槛 {} 标NA时必须写理由", def.code),
                        &def.code,
                    ));
                }
            }
        }
    }
    for code in gates.keys() {
        if rubric.gate(code).is_none() {
            issues.push(ValidationIssue::field(
                "GATE_UNKNOWN",
                format!("未知门槛：{code}"),
                code,
            ));
        }
    }
    issues
}

/// Validate a full score map (normally the submitted assessment).
pub fn validate_scores(rubric: &Rubric, scores: &ScoreMap) -> Vec<ValidationIssue> {
    let mut issues = Vec::new();

    for item in &rubric.items {
        let Some(entry) = scores.get(&item.code) else {
            issues.push(ValidationIssue::field(
                "SCORE_MISSING",
                format!("条目 {}（{}）未填写", item.code, item.name),
                &item.code,
            ));
            continue;
        };
        if entry.na {
            if !item.na_allowed {
                issues.push(ValidationIssue::field(
                    "SCORE_NA_NOT_ALLOWED",
                    format!("条目 {} 不允许标NA", item.code),
                    &item.code,
                ));
            }
            if entry.evidence.trim().is_empty() {
                issues.push(ValidationIssue::field(
                    "SCORE_NA_REASON_REQUIRED",
                    format!("条目 {} 标NA时必须写理由", item.code),
                    &item.code,
                ));
            }
            if entry.score.is_some() {
                issues.push(ValidationIssue::field(
                    "SCORE_NA_CONFLICT",
                    format!("条目 {} 同时填了分数和NA", item.code),
                    &item.code,
                ));
            }
        } else {
            match entry.score {
                Some(score) if score <= 4 => {
                    if score >= 3 && entry.evidence.trim().is_empty() {
                        issues.push(ValidationIssue::field(
                            "SCORE_EVIDENCE_REQUIRED",
                            format!("条目 {} 得{score}分时必须写证据说明", item.code),
                            &item.code,
                        ));
                    }
                }
                Some(score) => {
                    issues.push(ValidationIssue::field(
                        "SCORE_OUT_OF_RANGE",
                        format!("条目 {} 分数 {score} 超出0–4", item.code),
                        &item.code,
                    ));
                }
                None => {
                    issues.push(ValidationIssue::field(
                        "SCORE_MISSING",
                        format!("条目 {}（{}）未选择分数", item.code, item.name),
                        &item.code,
                    ));
                }
            }
        }
    }

    for code in scores.keys() {
        if rubric.item(code).is_none() {
            issues.push(ValidationIssue::field(
                "SCORE_UNKNOWN_ITEM",
                format!("未知条目：{code}"),
                code,
            ));
        }
    }

    for dim in &rubric.dimensions {
        let any_scored = rubric.items_of_dim(&dim.code).iter().any(|item| {
            scores
                .get(&item.code)
                .map_or(false, |e| !e.na && e.score.is_some())
        });
        if !any_scored {
            issues.push(ValidationIssue::field(
                "DIMENSION_NO_SCORE",
                format!("维度 {}（{}）至少需要一个非NA评分", dim.code, dim.name),
                &dim.code,
            ));
        }
    }

    issues
}

fn ratio_to_f64(r: Ratio<i64>) -> f64 {
    *r.numer() as f64 / *r.denom() as f64
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Computes dimension means, total score, band and warnings. Returns validation
/// issues if the assessment cannot be computed (gate not passed or incomplete).
pub fn compute(
    rubric: &Rubric,
    gates: &GateMap,
    scores: &ScoreMap,
) -> Result<Computed, Vec<ValidationIssue>> {
    let mut issues = validate_gates(rubric, gates);
    issues.extend(validate_scores(rubric, scores));
    if !issues.is_empty() {
        // Do not duplicate GATE_NOT_PASSED for every dimension missing etc — caller
        // renders the issue list directly. Keep issues deterministic.
        return Err(issues);
    }

    let mut dims = Vec::new();
    let mut weighted_04: Ratio<i64> = Ratio::new(0, 1);
    let mut complete = true;
    let mut warnings = Vec::new();

    for dim in &rubric.dimensions {
        let items = rubric.items_of_dim(&dim.code);
        let mut sum: i64 = 0;
        let mut n_used: usize = 0;
        let mut n_na: usize = 0;
        let mut n_missing: usize = 0;
        for item in items {
            let entry = scores
                .get(&item.code)
                .expect("validated scores must contain item");
            if entry.na {
                n_na += 1;
            } else if let Some(s) = entry.score {
                sum += s as i64;
                n_used += 1;
            } else {
                n_missing += 1;
            }
        }
        if n_used == 0 {
            complete = false;
            warnings.push(format!("维度 {} 没有有效评分", dim.code));
            dims.push(DimensionScore {
                code: dim.code.clone(),
                name: dim.name.clone(),
                weight_bp: dim.weight_bp,
                mean_04: None,
                mean_100: None,
                n_used,
                n_na,
                n_missing,
            });
            continue;
        }
        let mean = Ratio::new(sum, n_used as i64);
        weighted_04 += mean * Ratio::from_integer(dim.weight_bp as i64);
        dims.push(DimensionScore {
            code: dim.code.clone(),
            name: dim.name.clone(),
            weight_bp: dim.weight_bp,
            mean_04: Some(round1(ratio_to_f64(mean))),
            mean_100: Some(round1(ratio_to_f64(mean * Ratio::from_integer(25)))),
            n_used,
            n_na,
            n_missing,
        });
    }

    if !complete {
        return Ok(Computed {
            formula_version: rubric.formula_version.clone(),
            dimensions: dims,
            total_04: None,
            total_100: None,
            band: None,
            min_dim: None,
            complete: false,
            warnings,
        });
    }

    let total_04 = weighted_04 / Ratio::from_integer(10_000);
    let total_100 = total_04 * Ratio::from_integer(25);
    let min_04 = dims
        .iter()
        .filter_map(|d| d.mean_04)
        .fold(f64::INFINITY, f64::min);

    let band = rubric
        .bands
        .iter()
        .find(|band| {
            band.min_total
                .map_or(true, |t| total_100 >= Ratio::from_integer(t as i64))
                && band.min_dim.map_or(true, |t| min_04 >= t as f64 - 1e-9)
        })
        .map(|b| b.grade.clone());

    if band.is_none() {
        warnings.push("没有匹配的分档规则".into());
    }

    Ok(Computed {
        formula_version: rubric.formula_version.clone(),
        dimensions: dims,
        total_04: Some(round1(ratio_to_f64(total_04))),
        total_100: Some(round1(ratio_to_f64(total_100))),
        band,
        min_dim: Some(round1(min_04)),
        complete: true,
        warnings,
    })
}

/// Compare two computed results on the 0–100 scale. The caller decides what to
/// display; nulls are preserved as None.
pub fn delta(old: &Computed, new: &Computed) -> serde_json::Value {
    let mut dims = Vec::new();
    for (d_old, d_new) in old.dimensions.iter().zip(new.dimensions.iter()) {
        dims.push(serde_json::json!({
            "code": d_new.code,
            "old": d_old.mean_04,
            "new": d_new.mean_04,
            "delta": match (d_old.mean_04, d_new.mean_04) {
                (Some(a), Some(b)) => Some(round1(b - a)),
                _ => None,
            }
        }));
    }
    serde_json::json!({
        "old_total_100": old.total_100,
        "new_total_100": new.total_100,
        "old_band": old.band,
        "new_band": new.band,
        "dimensions": dims
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gates(r: &Rubric, value: GateValue) -> GateMap {
        r.gates
            .iter()
            .map(|g| {
                (
                    g.code.clone(),
                    GateResult {
                        value,
                        note: "已核对".into(),
                    },
                )
            })
            .collect()
    }

    fn scores(r: &Rubric, score: u8) -> ScoreMap {
        r.items
            .iter()
            .map(|i| {
                (
                    i.code.clone(),
                    ItemScore {
                        score: Some(score),
                        na: false,
                        evidence: "证据".into(),
                    },
                )
            })
            .collect()
    }

    fn rubric() -> Rubric {
        Rubric::default_v0_1()
    }

    #[test]
    fn all_pass_all_4_is_band_a_100() {
        let r = rubric();
        let c = compute(&r, &gates(&r, GateValue::Pass), &scores(&r, 4)).unwrap();
        assert!(c.complete);
        assert_eq!(c.total_100, Some(100.0));
        assert_eq!(c.band.as_deref(), Some("A"));
        assert_eq!(c.min_dim, Some(4.0));
    }

    #[test]
    fn a_low_dimension_blocks_band_a_even_if_total_is_high() {
        let r = rubric();
        let mut s = scores(&r, 4);
        for i in r.items_of_dim("D4") {
            s.get_mut(&i.code).unwrap().score = Some(2);
        }
        // .2*4 + .2*4 + .25*4 + .25*2 + .1*4 = 3.5 → 87.5
        let c = compute(&r, &gates(&r, GateValue::Pass), &s).unwrap();
        assert_eq!(c.total_100, Some(87.5));
        assert_eq!(c.min_dim, Some(2.0));
        assert_eq!(c.band.as_deref(), Some("B"));
    }

    #[test]
    fn failed_gate_returns_validation_error() {
        let r = rubric();
        let mut g = gates(&r, GateValue::Pass);
        g.get_mut("G3").unwrap().value = GateValue::Fail;
        let err = compute(&r, &g, &scores(&r, 4)).unwrap_err();
        assert!(err.iter().any(|i| i.code == "GATE_NOT_PASSED"));
    }

    #[test]
    fn score_3_without_evidence_is_rejected() {
        let r = rubric();
        let mut s = scores(&r, 4);
        s.get_mut("D1.1").unwrap().score = Some(3);
        s.get_mut("D1.1").unwrap().evidence = "".into();
        let err = compute(&r, &gates(&r, GateValue::Pass), &s).unwrap_err();
        assert!(err.iter().any(|i| i.code == "SCORE_EVIDENCE_REQUIRED"));
    }

    #[test]
    fn allowed_na_is_excluded_from_mean() {
        let r = rubric();
        let mut s = scores(&r, 4);
        let e = s.get_mut("D3.4").unwrap();
        e.na = true;
        e.score = None;
        e.evidence = "不适用：非干预研究".into();
        let c = compute(&r, &gates(&r, GateValue::Pass), &s).unwrap();
        let d3 = c.dimensions.iter().find(|d| d.code == "D3").unwrap();
        assert_eq!(d3.n_na, 1);
        assert_eq!(d3.mean_04, Some(4.0));
        assert_eq!(c.band.as_deref(), Some("A"));
    }

    #[test]
    fn disallowed_na_is_rejected() {
        let r = rubric();
        let mut s = scores(&r, 4);
        s.get_mut("D1.1").unwrap().na = true;
        s.get_mut("D1.1").unwrap().score = None;
        s.get_mut("D1.1").unwrap().evidence = "无".into();
        let err = compute(&r, &gates(&r, GateValue::Pass), &s).unwrap_err();
        assert!(err.iter().any(|i| i.code == "SCORE_NA_NOT_ALLOWED"));
    }
}
