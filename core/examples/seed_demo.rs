//! Tiny local helper for creating a demo topic, self assessment and one review pack.
//! Usage: cargo run -p screener-core --example seed_demo -- <db_path> <exports_dir>

use screener_core::review::{create_review_round, export_review_pack, list_review_rounds};
use screener_core::rubric::Rubric;
use screener_core::scoring::{GateMap, GateResult, GateValue, ItemScore, ScoreMap};
use screener_core::store::*;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let db_path = Path::new(&args[1]);
    let exports = Path::new(&args[2]);
    let conn = open_db(db_path)?;

    let existing = list_topics(&conn)?;
    let topic_id = if let Some(t) = existing.first() {
        t.id.clone()
    } else {
        let content = TopicContent {
            title: "手术患者交接质量改进".into(),
            question: "在手术患者转运交接中，风险分层的结构化交接方案能否减少关键信息遗漏？".into(),
            phenomenon: "术后交接依赖口头和纸质记录，关键风险信息容易遗漏。".into(),
            pico: Pico {
                population: "全麻术后转入 PACU 或病房的成年手术患者".into(),
                intervention: "风险分层的结构化交接清单".into(),
                comparison: "现行交接流程".into(),
                outcome: "关键信息遗漏率".into(),
                time: "术后转运交接时".into(),
            },
            ..Default::default()
        };
        create_topic(&conn, &content, "演示数据")?.topic.id
    };

    let detail = get_topic_detail(&conn, &topic_id)?;
    let vid = detail.topic.current_version_id.clone().unwrap();
    let rubric = Rubric::default_v0_1();

    let has_self = detail
        .assessments
        .iter()
        .any(|a| a.kind == "self" && a.topic_version_id == vid && a.status == "submitted");
    if !has_self {
        let gates: GateMap = rubric
            .gates
            .iter()
            .map(|g| {
                (
                    g.code.clone(),
                    GateResult {
                        value: GateValue::Pass,
                        note: "演示门槛记录".into(),
                    },
                )
            })
            .collect();
        let gate_result = submit_gate(&conn, &vid, &gates)?;
        let scores: ScoreMap = rubric
            .items
            .iter()
            .map(|item| {
                (
                    item.code.clone(),
                    ItemScore {
                        score: Some(3),
                        na: false,
                        evidence: "演示评分：已按锚点核对".into(),
                    },
                )
            })
            .collect();
        submit_self_assessment(&conn, &gate_result.assessment.id, &scores)?;
    }

    if list_review_rounds(&conn, &topic_id)?.is_empty() {
        let round = create_review_round(&conn, &vid, &["R1".to_string()])?;
        let path = export_review_pack(&conn, exports, &round.id, "R1")?;
        println!("{path}");
    } else {
        println!("review round already exists");
    }
    Ok(())
}
