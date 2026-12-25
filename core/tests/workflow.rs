use screener_core::rubric::Rubric;
use screener_core::scoring::{GateMap, GateResult, GateValue, ItemScore, ScoreMap};
use screener_core::store::*;

fn gate_map(rubric: &Rubric, value: GateValue) -> GateMap {
    rubric
        .gates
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

fn all_scores(rubric: &Rubric, score: u8) -> ScoreMap {
    rubric
        .items
        .iter()
        .map(|i| {
            (
                i.code.clone(),
                ItemScore {
                    score: Some(score),
                    na: false,
                    evidence: "有证据".into(),
                },
            )
        })
        .collect()
}

fn content(title: &str) -> TopicContent {
    TopicContent {
        title: title.into(),
        question: "一句话研究问题".into(),
        ..Default::default()
    }
}

#[test]
fn first_vertical_slice_create_gate_submit_audit() {
    let conn = open_memory().unwrap();
    let rubric = Rubric::default_v0_1();

    let detail = create_topic(&conn, &content("手术患者交接质量改进"), "初稿").unwrap();
    assert_eq!(detail.topic.state, "draft");
    assert_eq!(detail.versions.len(), 1);
    let vid = detail.topic.current_version_id.clone().unwrap();

    let gate_result = submit_gate(&conn, &vid, &gate_map(&rubric, GateValue::Pass)).unwrap();
    assert!(gate_result.gate_passed);
    assert!(gate_result.issues.is_empty());
    assert_eq!(
        get_topic(&conn, &detail.topic.id).unwrap().state,
        "gate_passed"
    );
    let aid = gate_result.assessment.id.clone();
    assert_eq!(gate_result.assessment.status, "draft");

    let rec = submit_self_assessment(&conn, &aid, &all_scores(&rubric, 4)).unwrap();
    assert_eq!(rec.status, "submitted");
    assert_eq!(
        get_topic(&conn, &detail.topic.id).unwrap().state,
        "self_scored"
    );
    let snapshot = rec.computed.as_ref().unwrap();
    assert_eq!(snapshot["computed"]["band"], "A");
    assert_eq!(snapshot["computed"]["total_100"], 100.0);

    // Submitted assessment cannot be changed.
    let err = submit_self_assessment(&conn, &aid, &all_scores(&rubric, 3)).unwrap_err();
    assert_eq!(err.code, "IMMUTABLE_RECORD");

    // Event log/appends are protected.
    assert!(conn
        .execute("UPDATE event_log SET payload_json = '{}' WHERE seq = 1", [])
        .is_err());
    assert!(conn
        .execute("DELETE FROM event_log WHERE seq = 1", [])
        .is_err());
    let report = verify_audit(&conn).unwrap();
    assert!(report.ok, "{}", report.message);
    assert_eq!(report.count, 4); // topic created, version created, gate, assessment
}

#[test]
fn gate_failure_blocks_scoring_and_can_be_corrected() {
    let conn = open_memory().unwrap();
    let rubric = Rubric::default_v0_1();
    let detail = create_topic(&conn, &content("门槛失败示例"), "初稿").unwrap();
    let vid = detail.topic.current_version_id.clone().unwrap();

    let mut gm = gate_map(&rubric, GateValue::Pass);
    gm.get_mut("G3").unwrap().value = GateValue::Fail;
    gm.get_mut("G3").unwrap().note = "主要结局还不清楚".into();
    let r = submit_gate(&conn, &vid, &gm).unwrap();
    assert!(!r.gate_passed);
    assert!(r.issues.iter().any(|i| i.code == "GATE_NOT_PASSED"));
    assert_eq!(
        get_topic(&conn, &detail.topic.id).unwrap().state,
        "gate_failed"
    );

    let err = submit_self_assessment(&conn, &r.assessment.id, &all_scores(&rubric, 4)).unwrap_err();
    assert_eq!(err.code, "VALIDATION_ERROR");

    // Correct the gate on the same draft and retry.
    let r2 = submit_gate(&conn, &vid, &gate_map(&rubric, GateValue::Pass)).unwrap();
    assert!(r2.gate_passed);
    let rec = submit_self_assessment(&conn, &r2.assessment.id, &all_scores(&rubric, 4)).unwrap();
    assert_eq!(rec.status, "submitted");
}

#[test]
fn new_version_does_not_overwrite_old_version() {
    let conn = open_memory().unwrap();
    let d1 = create_topic(&conn, &content("原题目"), "初稿").unwrap();
    let v1 = d1.topic.current_version_id.clone().unwrap();
    let d2 =
        create_topic_version(&conn, &d1.topic.id, &content("修改后的题目"), "修改对象").unwrap();
    assert_eq!(d2.versions.len(), 2);
    assert_ne!(d2.topic.current_version_id.as_deref(), Some(v1.as_str()));
    let v1_record = d2.versions.iter().find(|v| v.id == v1).unwrap();
    assert_eq!(v1_record.content["title"], "原题目");
    // UPDATE directly should be refused by trigger.
    assert!(conn
        .execute(
            "UPDATE topic_versions SET content_json = '{}' WHERE id = ?1",
            [&v1]
        )
        .is_err());
}

#[test]
fn evidence_rule_returns_field_name_when_missing() {
    let conn = open_memory().unwrap();
    let rubric = Rubric::default_v0_1();
    let d = create_topic(&conn, &content("证据校验"), "初稿").unwrap();
    let vid = d.topic.current_version_id.unwrap();
    let r = submit_gate(&conn, &vid, &gate_map(&rubric, GateValue::Pass)).unwrap();
    let mut s = all_scores(&rubric, 4);
    s.get_mut("D1.1").unwrap().score = Some(3);
    s.get_mut("D1.1").unwrap().evidence.clear();
    let err = submit_self_assessment(&conn, &r.assessment.id, &s).unwrap_err();
    assert_eq!(err.code, "VALIDATION_ERROR");
    assert_eq!(err.fields.first().map(String::as_str), Some("D1.1"));
}
