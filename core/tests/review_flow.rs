use screener_core::report::export_topic_report;
use screener_core::review::*;
use screener_core::rubric::Rubric;
use screener_core::scoring::{GateMap, GateResult, GateValue, ItemScore, ScoreMap};
use screener_core::store::*;
use serde_json::{json, Value};

fn gate_map(rubric: &Rubric) -> GateMap {
    rubric
        .gates
        .iter()
        .map(|g| {
            (
                g.code.clone(),
                GateResult {
                    value: GateValue::Pass,
                    note: "已核对".into(),
                },
            )
        })
        .collect()
}

fn all4(rubric: &Rubric) -> ScoreMap {
    rubric
        .items
        .iter()
        .map(|i| {
            (
                i.code.clone(),
                ItemScore {
                    score: Some(4),
                    na: false,
                    evidence: "证据".into(),
                },
            )
        })
        .collect()
}

fn seed_submitted(conn: &rusqlite::Connection) -> (String, String) {
    let rubric = Rubric::default_v0_1();
    let d = create_topic(
        conn,
        &TopicContent {
            title: "交接质量".into(),
            question: "问题".into(),
            ..Default::default()
        },
        "初稿",
    )
    .unwrap();
    let vid = d.topic.current_version_id.clone().unwrap();
    let g = submit_gate(conn, &vid, &gate_map(&rubric)).unwrap();
    submit_self_assessment(conn, &g.assessment.id, &all4(&rubric)).unwrap();
    (d.topic.id, vid)
}

#[test]
fn round_export_import_and_audit() {
    let conn = open_memory().unwrap();
    let (_topic_id, vid) = seed_submitted(&conn);
    let rounds = list_review_rounds(&conn, &_topic_id).unwrap();
    assert!(rounds.is_empty());

    let round = create_review_round(&conn, &vid, &["r1".into(), "R2".into()]).unwrap();
    assert_eq!(round.assignments.len(), 2);
    assert_eq!(get_topic(&conn, &_topic_id).unwrap().state, "in_review");

    let dir = tempfile::tempdir().unwrap();
    let path = export_review_pack(&conn, dir.path(), &round.id, "R1").unwrap();
    let pack_text = std::fs::read_to_string(&path).unwrap();
    let pack: Value = serde_json::from_str(&pack_text).unwrap();
    assert_eq!(pack["schema_version"], "reviewpack-1");
    assert_eq!(pack["payload"]["reviewer_code"], "R1");
    assert_eq!(pack["payload"]["candidate"]["title"], "交接质量");
    // The pack must not contain the owner's scores or computed result.
    let text = pack.to_string();
    assert!(!text.contains("ASSESSMENT_SUBMITTED"));
    assert!(pack["payload"].get("computed").is_none());

    let rubric = Rubric::default_v0_1();
    let g = gate_map(&rubric);
    let s = all4(&rubric);
    let checked = check_scores_against_pack(&pack_text, &g, &s, false)
        .unwrap()
        .unwrap();
    assert_eq!(checked.band.as_deref(), Some("A"));
    let mut incomplete = s.clone();
    incomplete.get_mut("D1.1").unwrap().evidence.clear();
    let err = check_scores_against_pack(&pack_text, &g, &incomplete, false).unwrap_err();
    assert_eq!(err.code, "VALIDATION_ERROR");
    // Our JSON serde enums serialize as lowercase strings.
    let result = json!({
        "schema_version": "reviewresult-1",
        "pack_id": pack["pack_id"],
        "payload_sha256": pack["payload_sha256"],
        "reviewer_code": "R1",
        "gate": g,
        "scores": s,
        "comments": "证据充分",
        "overall_recommendation": "continue",
    });
    let imported = import_review_result(&conn, &result.to_string()).unwrap();
    assert_eq!(imported.round_id, round.id);
    assert!(!imported.stopped_early);
    assert!(!imported.auto_closed);

    // The owner cannot read reviewer scores while the round is still open.
    assert_eq!(
        list_review_submissions(&conn, &round.id).unwrap_err().code,
        "ROUND_OPEN"
    );

    let closed = close_review_round(&conn, &round.id, "已收集").unwrap();
    assert_eq!(closed.status, "closed");
    assert_eq!(get_topic(&conn, &_topic_id).unwrap().state, "review_closed");
    let subs = list_review_submissions(&conn, &round.id).unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0]["reviewer_code"], "R1");
    assert_eq!(subs[0]["stopped_early"], false);
    assert_eq!(subs[0]["comments"], "证据充分");

    let report = verify_audit(&conn).unwrap();
    assert!(report.ok, "{}", report.message);
}

#[test]
fn gate_disagreement_stops_scoring_and_reveals_after_close() {
    let conn = open_memory().unwrap();
    let (topic_id, vid) = seed_submitted(&conn);
    let round = create_review_round(&conn, &vid, &["R1".into()]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = export_review_pack(&conn, dir.path(), &round.id, "R1").unwrap();
    let pack_text = std::fs::read_to_string(&path).unwrap();
    let pack: Value = serde_json::from_str(&pack_text).unwrap();
    let rubric = Rubric::default_v0_1();

    let mut g = gate_map(&rubric);
    g.get_mut("G3").unwrap().value = GateValue::Fail;
    g.get_mut("G3").unwrap().note = "主要结局还说不清".into();
    let empty: ScoreMap = Default::default();
    let checked = check_scores_against_pack(&pack_text, &g, &empty, true).unwrap();
    assert!(checked.is_none());
    let all_pass_error =
        check_scores_against_pack(&pack_text, &gate_map(&rubric), &empty, true).unwrap_err();
    assert_eq!(all_pass_error.code, "GATE_ALL_PASSED");

    let result = json!({
        "schema_version": "reviewresult-1",
        "pack_id": pack["pack_id"],
        "payload_sha256": pack["payload_sha256"],
        "reviewer_code": "R1",
        "gate": g,
        "scores": {},
        "comments": "先停，等主要结局定下来再评。",
        "gate_disagreement": "G3 主要结局还说不清",
        "overall_recommendation": "revise",
        "stopped_early": true,
    });
    let imported = import_review_result(&conn, &result.to_string()).unwrap();
    assert!(imported.stopped_early);
    assert!(imported.auto_closed);
    let round_after = get_review_round(&conn, &round.id).unwrap();
    assert_eq!(round_after.status, "closed");
    assert_eq!(
        round_after.close_reason.as_deref(),
        Some("全部评审人已提交")
    );
    let subs = list_review_submissions(&conn, &round.id).unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(subs[0]["stopped_early"], true);
    assert_eq!(subs[0]["gate_disagreement"], "G3 主要结局还说不清");
    assert!(subs[0]["computed"].is_null());

    let assessment = get_assessment(&conn, &imported.assessment_id).unwrap();
    assert!(assessment.computed.is_none());
    assert_eq!(assessment.scores, json!({}));
    assert_eq!(assessment.gate["G3"]["value"], "fail");
    assert_eq!(get_topic(&conn, &topic_id).unwrap().state, "review_closed");
    let report = verify_audit(&conn).unwrap();
    assert!(report.ok, "{}", report.message);
}

#[test]
fn tampered_result_is_rejected() {
    let conn = open_memory().unwrap();
    let (_, vid) = seed_submitted(&conn);
    let round = create_review_round(&conn, &vid, &["R1".into()]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = export_review_pack(&conn, dir.path(), &round.id, "R1").unwrap();
    let pack_text = std::fs::read_to_string(&path).unwrap();
    let pack: Value = serde_json::from_str(&pack_text).unwrap();
    let rubric = Rubric::default_v0_1();
    let result = json!({
        "schema_version": "reviewresult-1",
        "pack_id": pack["pack_id"],
        "payload_sha256": "not-the-right-hash",
        "reviewer_code": "R1",
        "gate": gate_map(&rubric),
        "scores": all4(&rubric),
    });
    let err = import_review_result(&conn, &result.to_string()).unwrap_err();
    assert_eq!(err.code, "PACK_HASH_MISMATCH");
}

#[test]
fn only_one_open_round_and_reviewer_count_checked() {
    let conn = open_memory().unwrap();
    let (_, vid) = seed_submitted(&conn);
    assert_eq!(
        create_review_round(&conn, &vid, &[]).unwrap_err().code,
        "REVIEWERS_INVALID"
    );
    let r = create_review_round(&conn, &vid, &["R1".into()]).unwrap();
    assert_eq!(r.assignments.len(), 1);
    assert_eq!(
        create_review_round(&conn, &vid, &["R2".into()])
            .unwrap_err()
            .code,
        "ROUND_ALREADY_OPEN"
    );
}

#[test]
fn owner_response_and_decision_after_review_closed() {
    let conn = open_memory().unwrap();
    let (topic_id, vid) = seed_submitted(&conn);
    let round = create_review_round(&conn, &vid, &["R1".into(), "R2".into()]).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = export_review_pack(&conn, dir.path(), &round.id, "R1").unwrap();
    let pack: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let rubric = Rubric::default_v0_1();
    let result = json!({
        "schema_version": "reviewresult-1",
        "pack_id": pack["pack_id"],
        "payload_sha256": pack["payload_sha256"],
        "reviewer_code": "R1",
        "gate": gate_map(&rubric),
        "scores": all4(&rubric),
        "comments": "样本量还需要说明",
        "overall_recommendation": "revise",
    });
    let imported = import_review_result(&conn, &result.to_string()).unwrap();
    assert_eq!(imported.round_id, round.id);
    assert!(!imported.auto_closed);

    assert_eq!(
        add_owner_response(&conn, &round.id, "x", "D1.1", "partial", "补充证据")
            .unwrap_err()
            .code,
        "ROUND_OPEN"
    );
    assert_eq!(
        record_decision(&conn, &vid, Some(&round.id), "revise", "补证据后复评")
            .unwrap_err()
            .code,
        "ROUND_OPEN"
    );

    close_review_round(&conn, &round.id, "已收集").unwrap();
    let subs = list_review_submissions(&conn, &round.id).unwrap();
    let submission_id = subs[0]["submission_id"].as_str().unwrap();

    let response = add_owner_response(
        &conn,
        &round.id,
        submission_id,
        "D4.2",
        "partial",
        "样本量会按科室数据补一版。",
    )
    .unwrap();
    assert_eq!(response.issue_code.as_deref(), Some("D4.2"));
    assert_eq!(list_owner_responses(&conn, &round.id).unwrap().len(), 1);
    assert_eq!(
        add_owner_response(&conn, &round.id, submission_id, "", "accept", "  ")
            .unwrap_err()
            .code,
        "RESPONSE_REQUIRED"
    );

    let decision = record_decision(
        &conn,
        &vid,
        Some(&round.id),
        "revise",
        "补样本量依据后修改并复评。",
    )
    .unwrap();
    assert_eq!(decision.decision, "revise");
    assert_eq!(get_topic(&conn, &topic_id).unwrap().state, "decided");
    let decisions = list_decisions(&conn, &topic_id).unwrap();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].rationale, "补样本量依据后修改并复评。");

    let report_dir = tempfile::tempdir().unwrap();
    let report_path = export_topic_report(&conn, report_dir.path(), &topic_id).unwrap();
    let html = std::fs::read_to_string(report_path).unwrap();
    assert!(html.contains("交接质量"));
    assert!(html.contains("内部筛查，不是已验证量表"));
    assert!(html.contains("D4.2"));
    assert!(html.contains("补样本量依据后修改并复评。"));
    assert!(html.contains("选题人回应"));

    let report = verify_audit(&conn).unwrap();
    assert!(report.ok, "{}", report.message);
}
