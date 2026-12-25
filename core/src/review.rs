//! Offline review pack: create a round, export a pack, import a returned result.

use crate::error::{AppError, AppResult};
use crate::rubric::sha256_hex;
use crate::rubric::Rubric;
use crate::scoring::{compute, gate_is_passed, validate_gates, Computed, GateMap, ScoreMap};
use crate::store::{self, get_rubric_info, now_iso};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewerAssignment {
    pub id: String,
    pub round_id: String,
    pub reviewer_code: String,
    pub display_name: String,
    pub invite_method: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewRoundRecord {
    pub id: String,
    pub topic_version_id: String,
    pub round_no: i64,
    pub status: String,
    pub created_at: String,
    pub closed_at: Option<String>,
    pub close_reason: Option<String>,
    pub assignments: Vec<ReviewerAssignment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewImportResult {
    pub submission_id: String,
    pub assessment_id: String,
    pub round_id: String,
    pub stopped_early: bool,
    pub auto_closed: bool,
}

fn assignments_for_round(conn: &Connection, round_id: &str) -> AppResult<Vec<ReviewerAssignment>> {
    let mut stmt = conn.prepare(
        "SELECT id, round_id, reviewer_code, display_name, invite_method, status, created_at
         FROM reviewer_assignments WHERE round_id = ?1 ORDER BY reviewer_code",
    )?;
    let rows = stmt.query_map([round_id], |r| {
        Ok(ReviewerAssignment {
            id: r.get(0)?,
            round_id: r.get(1)?,
            reviewer_code: r.get(2)?,
            display_name: r.get(3)?,
            invite_method: r.get(4)?,
            status: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn round_from_row(conn: &Connection, r: &rusqlite::Row<'_>) -> rusqlite::Result<ReviewRoundRecord> {
    let id: String = r.get(0)?;
    Ok(ReviewRoundRecord {
        assignments: assignments_for_round(conn, &id).unwrap_or_default(),
        id,
        topic_version_id: r.get(1)?,
        round_no: r.get(2)?,
        status: r.get(3)?,
        created_at: r.get(4)?,
        closed_at: r.get(5)?,
        close_reason: r.get(6)?,
    })
}

pub fn list_review_rounds(conn: &Connection, topic_id: &str) -> AppResult<Vec<ReviewRoundRecord>> {
    let mut stmt = conn.prepare(
        "SELECT rr.id, rr.topic_version_id, rr.round_no, rr.status, rr.created_at, rr.closed_at, rr.close_reason
         FROM review_rounds rr JOIN topic_versions v ON v.id = rr.topic_version_id
         WHERE v.topic_id = ?1 ORDER BY rr.round_no DESC",
    )?;
    let rows = stmt.query_map([topic_id], |r| round_from_row(conn, r))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn get_review_round(conn: &Connection, round_id: &str) -> AppResult<ReviewRoundRecord> {
    let mut stmt = conn.prepare(
        "SELECT id, topic_version_id, round_no, status, created_at, closed_at, close_reason
         FROM review_rounds WHERE id = ?1",
    )?;
    let mut rows = stmt.query([round_id])?;
    if let Some(r) = rows.next()? {
        Ok(round_from_row(conn, r)?)
    } else {
        Err(AppError::new("ROUND_NOT_FOUND", "找不到评审轮次"))
    }
}

fn submitted_self_rubric(conn: &Connection, version_id: &str) -> AppResult<Option<String>> {
    let id: Option<String> = conn
        .query_row(
            "SELECT rubric_version_id FROM assessments
             WHERE topic_version_id = ?1 AND kind='self' AND status='submitted'
             ORDER BY submitted_at DESC LIMIT 1",
            [version_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(id)
}

pub fn create_review_round(
    conn: &Connection,
    topic_version_id: &str,
    reviewer_codes: &[String],
) -> AppResult<ReviewRoundRecord> {
    if reviewer_codes.is_empty() || reviewer_codes.len() > 3 {
        return Err(AppError::new("REVIEWERS_INVALID", "评审人需为 1–3 名"));
    }
    let mut codes: Vec<String> = reviewer_codes
        .iter()
        .map(|c| c.trim().to_uppercase())
        .filter(|c| !c.is_empty())
        .collect();
    codes.sort();
    codes.dedup();
    if codes.len() != reviewer_codes.len() {
        return Err(AppError::new(
            "REVIEWERS_INVALID",
            "评审人代码不能为空或重复",
        ));
    }
    if submitted_self_rubric(conn, topic_version_id)?.is_none() {
        return Err(AppError::new(
            "NO_SUBMITTED_SELF",
            "需要先提交本版本的自评，才能发起评审",
        ));
    }
    let open: i64 = conn.query_row(
        "SELECT COUNT(*) FROM review_rounds WHERE topic_version_id = ?1 AND status = 'open'",
        [topic_version_id],
        |r| r.get(0),
    )?;
    if open > 0 {
        return Err(AppError::new(
            "ROUND_ALREADY_OPEN",
            "这个版本已经有一个进行中的评审轮次",
        ));
    }
    let topic_id: String = conn.query_row(
        "SELECT topic_id FROM topic_versions WHERE id = ?1",
        [topic_version_id],
        |r| r.get(0),
    )?;
    let round_no: i64 = conn.query_row(
        "SELECT COALESCE(MAX(round_no), 0) + 1 FROM review_rounds WHERE topic_version_id = ?1",
        [topic_version_id],
        |r| r.get(0),
    )?;
    let round_id = Uuid::new_v4().to_string();
    let now = now_iso();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO review_rounds(id, topic_version_id, round_no, status, created_at)
         VALUES(?1, ?2, ?3, 'open', ?4)",
        params![round_id, topic_version_id, round_no, now],
    )?;
    for code in &codes {
        tx.execute(
            "INSERT INTO reviewer_assignments(id, round_id, reviewer_code, display_name, invite_method, status, created_at)
             VALUES(?1, ?2, ?3, ?3, 'offline', 'invited', ?4)",
            params![Uuid::new_v4().to_string(), round_id, code, now],
        )?;
    }
    tx.execute(
        "UPDATE topics SET state = 'in_review', updated_at = ?1 WHERE id = ?2",
        params![now, topic_id],
    )?;
    store::append_event(
        &tx,
        "owner",
        "REVIEW_OPENED",
        "review_round",
        &round_id,
        &json!({"topic_id": topic_id, "topic_version_id": topic_version_id, "reviewer_codes": codes}),
    )?;
    tx.commit()?;
    get_review_round(conn, &round_id)
}

fn build_pack_payload(
    conn: &Connection,
    round: &ReviewRoundRecord,
    assignment: &ReviewerAssignment,
    rubric_version_id: &str,
) -> AppResult<Value> {
    let row = conn
        .query_row(
            "SELECT v.content_json, v.content_sha256, v.version_no, t.code, t.id
             FROM topic_versions v JOIN topics t ON t.id = v.topic_id WHERE v.id = ?1",
            [round.topic_version_id.as_str()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| AppError::new("VERSION_NOT_FOUND", "找不到候选题版本"))?;
    let rubric = get_rubric_info(conn, Some(rubric_version_id))?;
    let content: Value = serde_json::from_str(&row.0)?;
    Ok(json!({
        "round_id": round.id,
        "round_no": round.round_no,
        "assignment_id": assignment.id,
        "reviewer_code": assignment.reviewer_code,
        "topic_id": row.4,
        "topic_code": row.3,
        "topic_version_id": round.topic_version_id,
        "version_no": row.2,
        "topic_version_sha256": row.1,
        "rubric_version_id": rubric.id,
        "rubric_sha256": rubric.content_sha256,
        "candidate": content,
        "rubric": rubric.content,
    }))
}

/// Export a JSON review pack for one assignment. No owner self-assessment is included.
pub fn export_review_pack(
    conn: &Connection,
    exports_dir: &Path,
    round_id: &str,
    reviewer_code: &str,
) -> AppResult<String> {
    let round = get_review_round(conn, round_id)?;
    if round.status != "open" {
        return Err(AppError::new("ROUND_CLOSED", "评审轮次已关闭"));
    }
    let assignment = round
        .assignments
        .iter()
        .find(|a| a.reviewer_code == reviewer_code)
        .ok_or_else(|| AppError::new("ASSIGNMENT_NOT_FOUND", "找不到评审人"))?;
    if assignment.status == "submitted" {
        return Err(AppError::new(
            "IMMUTABLE_RECORD",
            "该评审人已提交，不能再发新包",
        ));
    }
    let rubric_id = submitted_self_rubric(conn, &round.topic_version_id)?
        .ok_or_else(|| AppError::new("NO_SUBMITTED_SELF", "找不到已提交的自评 rubric"))?;
    let payload = build_pack_payload(conn, &round, assignment, &rubric_id)?;
    let payload_text = serde_json::to_string(&payload)?;
    let payload_sha = sha256_hex(payload_text.as_bytes());
    let pack = json!({
        "schema_version": "reviewpack-1",
        "pack_id": assignment.id,
        "payload_sha256": payload_sha,
        "payload": payload,
    });
    std::fs::create_dir_all(exports_dir)?;
    let short = assignment.id.chars().take(8).collect::<String>();
    let file = exports_dir.join(format!("reviewpack_{}_{}.json", reviewer_code, short));
    std::fs::write(&file, serde_json::to_string_pretty(&pack)?)?;
    store::append_event(
        conn,
        "owner",
        "PACK_EXPORTED",
        "reviewer_assignment",
        &assignment.id,
        &json!({"round_id": round_id, "reviewer_code": reviewer_code, "file": file.to_string_lossy()}),
    )?;
    Ok(file.to_string_lossy().to_string())
}

#[derive(Debug, Clone, Deserialize)]
struct ReviewResultInput {
    schema_version: String,
    pack_id: String,
    payload_sha256: String,
    reviewer_code: String,
    gate: GateMap,
    scores: ScoreMap,
    #[serde(default)]
    comments: String,
    #[serde(default)]
    overall_recommendation: String,
    #[serde(default)]
    gate_disagreement: String,
    #[serde(default)]
    stopped_early: bool,
}

/// Import the JSON text returned by the reviewer. Re-validates pack hash and scoring rules.
pub fn import_review_result(conn: &Connection, content: &str) -> AppResult<ReviewImportResult> {
    let input: ReviewResultInput = serde_json::from_str(content).map_err(|e| {
        AppError::new(
            "REVIEW_RESULT_INVALID",
            format!("评审结果文件格式不对：{e}"),
        )
    })?;
    if input.schema_version != "reviewresult-1" {
        return Err(AppError::new(
            "REVIEW_RESULT_INVALID",
            "不支持的评审结果版本",
        ));
    }
    let assignment: (String, String, String) = conn
        .query_row(
            "SELECT a.round_id, a.reviewer_code, rr.topic_version_id
             FROM reviewer_assignments a JOIN review_rounds rr ON rr.id = a.round_id
             WHERE a.id = ?1",
            [input.pack_id.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::new("ASSIGNMENT_NOT_FOUND", "评审包对应的评审人不存在"))?;
    let (round_id, reviewer_code, version_id) = assignment;
    if reviewer_code != input.reviewer_code {
        return Err(AppError::new(
            "REVIEWER_MISMATCH",
            "评审人代码与评审包不一致",
        ));
    }
    let round = get_review_round(conn, &round_id)?;
    if round.status != "open" {
        return Err(AppError::new("ROUND_CLOSED", "评审轮次已关闭"));
    }
    let already: i64 = conn.query_row(
        "SELECT COUNT(*) FROM reviewer_submissions WHERE assignment_id = ?1",
        [input.pack_id.as_str()],
        |r| r.get(0),
    )?;
    if already > 0 {
        return Err(AppError::new("IMMUTABLE_RECORD", "该评审人已提交过结果"));
    }
    let rubric_id = submitted_self_rubric(conn, &version_id)?
        .ok_or_else(|| AppError::new("NO_SUBMITTED_SELF", "找不到已提交的自评 rubric"))?;
    let assignment_rec = round
        .assignments
        .iter()
        .find(|a| a.id == input.pack_id)
        .cloned()
        .ok_or_else(|| AppError::new("ASSIGNMENT_NOT_FOUND", "找不到评审人"))?;
    let expected_payload = build_pack_payload(conn, &round, &assignment_rec, &rubric_id)?;
    let expected_sha = sha256_hex(serde_json::to_string(&expected_payload)?.as_bytes());
    if expected_sha != input.payload_sha256 {
        return Err(AppError::new(
            "PACK_HASH_MISMATCH",
            "评审包哈希不匹配，可能被改过或版本已变化",
        ));
    }
    let rubric = get_rubric_info(conn, Some(rubric_id.as_str()))?;
    let parsed: crate::rubric::Rubric = serde_json::from_value(rubric.content)?;
    let computed: Option<Computed> = if input.stopped_early {
        check_gate_disagreement(&parsed, &input.gate)?;
        if input.gate_disagreement.trim().is_empty() {
            return Err(AppError::new(
                "GATE_DISAGREEMENT_REQUIRED",
                "提前停止评分时要写门槛异议",
            ));
        }
        None
    } else {
        Some(
            compute(&parsed, &input.gate, &input.scores).map_err(|issues| {
                AppError::with_fields(
                    "VALIDATION_ERROR",
                    format!(
                        "评审评分未通过校验：{}",
                        issues
                            .first()
                            .map(|i| i.message.clone())
                            .unwrap_or_default()
                    ),
                    issues.iter().filter_map(|i| i.field.clone()).collect(),
                )
            })?,
        )
    };
    let assessment_id = Uuid::new_v4().to_string();
    let submission_id = Uuid::new_v4().to_string();
    let now = now_iso();
    let gate_str = serde_json::to_string(&input.gate)?;
    let scores_str = if input.stopped_early {
        "{}".to_string()
    } else {
        serde_json::to_string(&input.scores)?
    };
    let snapshot_str: Option<String> = computed
        .as_ref()
        .map(|c| serde_json::to_string(&json!({"rubric_version_id": rubric_id, "computed": c})))
        .transpose()?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO assessments(id, topic_version_id, rubric_version_id, kind, reviewer_assignment_id, status, gate_json, scores_json, computed_json, created_at, submitted_at)
         VALUES(?1, ?2, ?3, 'reviewer', ?4, 'submitted', ?5, ?6, ?7, ?8, ?8)",
        params![assessment_id, version_id, rubric_id, input.pack_id, gate_str, scores_str, snapshot_str, now],
    )?;
    let comments_json = serde_json::to_string(&json!({
        "text": input.comments,
        "gate_disagreement": input.gate_disagreement,
        "stopped_early": input.stopped_early,
    }))?;
    tx.execute(
        "INSERT INTO reviewer_submissions(id, assignment_id, assessment_id, comments_json, overall_recommendation, payload_sha256, submitted_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            submission_id,
            input.pack_id,
            assessment_id,
            comments_json,
            input.overall_recommendation,
            input.payload_sha256,
            now
        ],
    )?;
    tx.execute(
        "UPDATE reviewer_assignments SET status = 'submitted' WHERE id = ?1",
        [input.pack_id.as_str()],
    )?;
    append_import_event(
        &tx,
        &input.pack_id,
        &round_id,
        &assessment_id,
        &reviewer_code,
    )?;
    tx.commit()?;
    let outstanding: i64 = conn.query_row(
        "SELECT COUNT(*) FROM reviewer_assignments WHERE round_id = ?1 AND status IN ('invited', 'opened')",
        [round_id.as_str()],
        |r| r.get(0),
    )?;
    let auto_closed = outstanding == 0;
    if auto_closed {
        close_review_round(conn, &round_id, "全部评审人已提交")?;
    }
    Ok(ReviewImportResult {
        submission_id,
        assessment_id,
        round_id,
        stopped_early: input.stopped_early,
        auto_closed,
    })
}

/// Gates may legitimately be marked not passed for an early-stop submission.
/// Only structural problems (missing gate, missing reason, bad NA, unknown code) block it.
fn check_gate_disagreement(rubric: &crate::rubric::Rubric, gate: &GateMap) -> AppResult<()> {
    let blocking: Vec<_> = validate_gates(rubric, gate)
        .into_iter()
        .filter(|i| i.code != "GATE_NOT_PASSED")
        .collect();
    if !blocking.is_empty() {
        return Err(AppError::with_fields(
            "VALIDATION_ERROR",
            format!(
                "门槛异议未通过校验：{}",
                blocking
                    .first()
                    .map(|i| i.message.clone())
                    .unwrap_or_default()
            ),
            blocking.iter().filter_map(|i| i.field.clone()).collect(),
        ));
    }
    if gate_is_passed(rubric, gate) {
        return Err(AppError::new(
            "GATE_ALL_PASSED",
            "门槛全部通过时不能提前停止评分",
        ));
    }
    Ok(())
}

fn append_import_event(
    conn: &Connection,
    assignment_id: &str,
    round_id: &str,
    assessment_id: &str,
    reviewer_code: &str,
) -> AppResult<()> {
    store::append_event(
        conn,
        &format!("reviewer:{reviewer_code}"),
        "REVIEWER_SUBMITTED",
        "reviewer_assignment",
        assignment_id,
        &json!({"round_id": round_id, "assessment_id": assessment_id}),
    )?;
    Ok(())
}

pub fn close_review_round(
    conn: &Connection,
    round_id: &str,
    reason: &str,
) -> AppResult<ReviewRoundRecord> {
    let round = get_review_round(conn, round_id)?;
    if round.status != "open" {
        return Err(AppError::new("ROUND_CLOSED", "评审轮次已经关闭"));
    }
    let now = now_iso();
    let topic_id: Option<String> = conn
        .query_row(
            "SELECT v.topic_id FROM review_rounds rr JOIN topic_versions v ON v.id = rr.topic_version_id WHERE rr.id = ?1",
            [round_id],
            |r| r.get(0),
        )
        .optional()?;
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE review_rounds SET status = 'closed', closed_at = ?1, close_reason = ?2 WHERE id = ?3",
        params![now, reason, round_id],
    )?;
    if let Some(tid) = &topic_id {
        tx.execute(
            "UPDATE topics SET state = 'review_closed', updated_at = ?1 WHERE id = ?2",
            params![now, tid],
        )?;
    }
    store::append_event(
        &tx,
        "owner",
        "REVIEW_CLOSED",
        "review_round",
        round_id,
        &json!({"reason": reason}),
    )?;
    tx.commit()?;
    get_review_round(conn, round_id)
}

/// Returns reviewer submissions with their computed snapshot. Used for the compare view.
pub fn list_review_submissions(conn: &Connection, round_id: &str) -> AppResult<Vec<Value>> {
    let round = get_review_round(conn, round_id)?;
    if round.status != "closed" {
        return Err(AppError::new("ROUND_OPEN", "关闭本轮后才能查看评审结果"));
    }
    let mut stmt = conn.prepare(
        "SELECT s.id, s.assessment_id, a.reviewer_code, s.comments_json, s.overall_recommendation, s.submitted_at,
                asm.computed_json, asm.scores_json
         FROM reviewer_submissions s
         JOIN reviewer_assignments a ON a.id = s.assignment_id
         JOIN assessments asm ON asm.id = s.assessment_id
         WHERE a.round_id = ?1 ORDER BY a.reviewer_code",
    )?;
    let rows = stmt.query_map([round_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, aid, code, comments, overall, submitted, computed, scores) = row?;
        let envelope: Value = serde_json::from_str(&comments).unwrap_or(Value::Null);
        let text = envelope
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or(&comments)
            .to_string();
        out.push(json!({
            "submission_id": id,
            "assessment_id": aid,
            "reviewer_code": code,
            "comments": text,
            "gate_disagreement": envelope.get("gate_disagreement").and_then(Value::as_str).unwrap_or(""),
            "stopped_early": envelope.get("stopped_early").and_then(Value::as_bool).unwrap_or(false),
            "overall_recommendation": overall,
            "submitted_at": submitted,
            "computed": computed.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
            "scores": serde_json::from_str::<Value>(&scores).unwrap_or(Value::Null),
        }));
    }
    Ok(out)
}

/// Pure check used by the reviewer-side UI before exporting a reviewresult file.
pub fn check_scores_against_pack(
    pack_content: &str,
    gate: &GateMap,
    scores: &ScoreMap,
    stopped_early: bool,
) -> AppResult<Option<Computed>> {
    let pack: Value = serde_json::from_str(pack_content)
        .map_err(|e| AppError::new("REVIEW_PACK_INVALID", format!("评审包不是合法 JSON：{e}")))?;
    if pack.get("schema_version").and_then(Value::as_str) != Some("reviewpack-1") {
        return Err(AppError::new("REVIEW_PACK_INVALID", "不支持的评审包版本"));
    }
    let rubric_value = pack
        .get("payload")
        .and_then(|p| p.get("rubric"))
        .cloned()
        .ok_or_else(|| AppError::new("REVIEW_PACK_INVALID", "评审包里没有 rubric"))?;
    let rubric: Rubric = serde_json::from_value(rubric_value)?;
    if stopped_early {
        check_gate_disagreement(&rubric, gate)?;
        return Ok(None);
    }
    compute(&rubric, gate, scores).map(Some).map_err(|issues| {
        AppError::with_fields(
            "VALIDATION_ERROR",
            format!(
                "评审评分未通过校验：{}",
                issues
                    .first()
                    .map(|i| i.message.clone())
                    .unwrap_or_default()
            ),
            issues.iter().filter_map(|i| i.field.clone()).collect(),
        )
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OwnerResponseRecord {
    pub id: String,
    pub round_id: String,
    pub submission_id: String,
    pub issue_code: Option<String>,
    pub disposition: String,
    pub response: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionRecord {
    pub id: String,
    pub topic_version_id: String,
    pub round_id: Option<String>,
    pub decision: String,
    pub rationale: String,
    pub created_at: String,
}

pub fn add_owner_response(
    conn: &Connection,
    round_id: &str,
    submission_id: &str,
    issue_code: &str,
    disposition: &str,
    response: &str,
) -> AppResult<OwnerResponseRecord> {
    if !matches!(disposition, "accept" | "partial" | "reject") {
        return Err(AppError::new(
            "DISPOSITION_INVALID",
            "回应态度只能是采纳、部分采纳或不采纳",
        ));
    }
    if response.trim().is_empty() {
        return Err(AppError::new("RESPONSE_REQUIRED", "回应要写理由"));
    }
    let round = get_review_round(conn, round_id)?;
    if round.status != "closed" {
        return Err(AppError::new("ROUND_OPEN", "关闭本轮后才能逐条回应"));
    }
    let belongs: Option<String> = conn
        .query_row(
            "SELECT s.id FROM reviewer_submissions s
             JOIN reviewer_assignments a ON a.id = s.assignment_id
             WHERE s.id = ?1 AND a.round_id = ?2",
            params![submission_id, round_id],
            |r| r.get(0),
        )
        .optional()?;
    if belongs.is_none() {
        return Err(AppError::new(
            "SUBMISSION_NOT_FOUND",
            "这条评审提交不属于当前轮次",
        ));
    }
    let issue_code = {
        let trimmed = issue_code.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    let id = Uuid::new_v4().to_string();
    let now = now_iso();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO owner_responses(id, round_id, submission_id, issue_code, disposition, response, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, round_id, submission_id, issue_code, disposition, response.trim(), now],
    )?;
    store::append_event(
        &tx,
        "owner",
        "OWNER_RESPONSE_ADDED",
        "owner_response",
        &id,
        &json!({
            "round_id": round_id,
            "submission_id": submission_id,
            "issue_code": issue_code,
            "disposition": disposition,
        }),
    )?;
    tx.commit()?;
    Ok(OwnerResponseRecord {
        id,
        round_id: round_id.to_string(),
        submission_id: submission_id.to_string(),
        issue_code,
        disposition: disposition.to_string(),
        response: response.trim().to_string(),
        created_at: now,
    })
}

pub fn list_owner_responses(
    conn: &Connection,
    round_id: &str,
) -> AppResult<Vec<OwnerResponseRecord>> {
    let round = get_review_round(conn, round_id)?;
    if round.status != "closed" {
        return Err(AppError::new("ROUND_OPEN", "关闭本轮后才能查看回应"));
    }
    let mut stmt = conn.prepare(
        "SELECT id, round_id, submission_id, issue_code, disposition, response, created_at
         FROM owner_responses WHERE round_id = ?1 ORDER BY created_at, rowid",
    )?;
    let rows = stmt.query_map([round_id], |r| {
        Ok(OwnerResponseRecord {
            id: r.get(0)?,
            round_id: r.get(1)?,
            submission_id: r.get(2)?,
            issue_code: r.get(3)?,
            disposition: r.get(4)?,
            response: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn record_decision(
    conn: &Connection,
    topic_version_id: &str,
    round_id: Option<&str>,
    decision: &str,
    rationale: &str,
) -> AppResult<DecisionRecord> {
    let new_state = match decision {
        "continue" => "decided",
        "revise" => "decided",
        "park" => "parked",
        "archive" => "archived",
        _ => return Err(AppError::new("DECISION_INVALID", "不认识的最终决定")),
    };
    if rationale.trim().is_empty() {
        return Err(AppError::new("RATIONALE_REQUIRED", "最终决定要写一句理由"));
    }
    let topic_id: String = conn
        .query_row(
            "SELECT topic_id FROM topic_versions WHERE id = ?1",
            [topic_version_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::new("VERSION_NOT_FOUND", "找不到候选题版本"))?;
    if let Some(rid) = round_id {
        let round = get_review_round(conn, rid)?;
        if round.topic_version_id != topic_version_id {
            return Err(AppError::new(
                "ROUND_VERSION_MISMATCH",
                "这个评审轮次不属于当前版本",
            ));
        }
        if round.status != "closed" {
            return Err(AppError::new("ROUND_OPEN", "关闭本轮后才能记录最终决定"));
        }
    }
    let id = Uuid::new_v4().to_string();
    let now = now_iso();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO decisions(id, topic_version_id, round_id, decision, rationale, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id,
            topic_version_id,
            round_id,
            decision,
            rationale.trim(),
            now
        ],
    )?;
    tx.execute(
        "UPDATE topics SET state = ?1, updated_at = ?2 WHERE id = ?3",
        params![new_state, now, topic_id],
    )?;
    store::append_event(
        &tx,
        "owner",
        "DECISION_RECORDED",
        "decision",
        &id,
        &json!({
            "topic_id": topic_id,
            "topic_version_id": topic_version_id,
            "round_id": round_id,
            "decision": decision,
        }),
    )?;
    tx.commit()?;
    Ok(DecisionRecord {
        id,
        topic_version_id: topic_version_id.to_string(),
        round_id: round_id.map(str::to_string),
        decision: decision.to_string(),
        rationale: rationale.trim().to_string(),
        created_at: now,
    })
}

pub fn list_decisions(conn: &Connection, topic_id: &str) -> AppResult<Vec<DecisionRecord>> {
    let mut stmt = conn.prepare(
        "SELECT d.id, d.topic_version_id, d.round_id, d.decision, d.rationale, d.created_at
         FROM decisions d JOIN topic_versions v ON v.id = d.topic_version_id
         WHERE v.topic_id = ?1 ORDER BY d.created_at DESC, d.rowid DESC",
    )?;
    let rows = stmt.query_map([topic_id], |r| {
        Ok(DecisionRecord {
            id: r.get(0)?,
            topic_version_id: r.get(1)?,
            round_id: r.get(2)?,
            decision: r.get(3)?,
            rationale: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
