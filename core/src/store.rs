//! SQLite persistence, version snapshots, assessment workflow and audit appends.

use crate::audit::{compute_event_hash, verify_chain, AuditRecord, VerifyReport, GENESIS_HASH};
use crate::error::{AppError, AppResult};
use crate::rubric::{canonical_json, sha256_hex, Rubric, DEFAULT_RUBRIC_ID};
use crate::scoring::{compute, gate_is_passed, validate_gates, GateMap, ScoreMap, ValidationIssue};
use chrono::{SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use uuid::Uuid;

pub const MIGRATION_001: &str = include_str!("../migrations/001_init.sql");

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn connect(path: &Path) -> AppResult<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA busy_timeout=5000; PRAGMA synchronous=FULL;",
    )?;
    Ok(conn)
}

pub fn init_connection(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(MIGRATION_001)?;
    ensure_default_rubric(conn)?;
    Ok(())
}

pub fn open_db(path: &Path) -> AppResult<Connection> {
    let conn = connect(path)?;
    init_connection(&conn)?;
    Ok(conn)
}

/// For tests: an in-memory DB with the same schema and seed data.
pub fn open_memory() -> AppResult<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    init_connection(&conn)?;
    Ok(conn)
}

pub fn ensure_default_rubric(conn: &Connection) -> AppResult<()> {
    let exists: i64 = conn.query_row(
        "SELECT COUNT(*) FROM rubric_versions WHERE id = ?1",
        [DEFAULT_RUBRIC_ID],
        |r| r.get(0),
    )?;
    if exists > 0 {
        return Ok(());
    }
    let rubric = Rubric::default_v0_1();
    let raw = canonical_json(&rubric);
    let hash = sha256_hex(raw.as_bytes());
    conn.execute(
        "INSERT INTO rubric_versions(id, rubric_id, label, status, content_json, content_sha256, created_at, published_at, is_default)
         VALUES(?1, ?2, ?3, 'active', ?4, ?5, ?6, ?6, 1)",
        params![
            DEFAULT_RUBRIC_ID,
            rubric.rubric_id,
            rubric.label,
            raw,
            hash,
            now_iso()
        ],
    )?;
    Ok(())
}

pub fn load_rubric(conn: &Connection, rubric_version_id: &str) -> AppResult<Rubric> {
    let content: String = conn.query_row(
        "SELECT content_json FROM rubric_versions WHERE id = ?1",
        [rubric_version_id],
        |r| r.get(0),
    )?;
    let rubric: Rubric = serde_json::from_str(&content)?;
    Ok(rubric)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pico {
    #[serde(default)]
    pub population: String,
    #[serde(default)]
    pub intervention: String,
    #[serde(default)]
    pub comparison: String,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub time: String,
}

impl Default for Pico {
    fn default() -> Self {
        Self {
            population: String::new(),
            intervention: String::new(),
            comparison: String::new(),
            outcome: String::new(),
            time: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TopicContent {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub question: String,
    #[serde(default)]
    pub phenomenon: String,
    #[serde(default)]
    pub pico: Pico,
    #[serde(default)]
    pub evidence_notes: String,
    #[serde(default)]
    pub outcome_def: String,
    #[serde(default)]
    pub sample_basis: String,
    #[serde(default)]
    pub ethics_path: String,
    #[serde(default)]
    pub journal_target: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Topic {
    pub id: String,
    pub code: String,
    pub state: String,
    pub current_version_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopicVersionRecord {
    pub id: String,
    pub topic_id: String,
    pub version_no: i64,
    pub content: Value,
    pub content_sha256: String,
    pub change_note: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssessmentRecord {
    pub id: String,
    pub topic_version_id: String,
    pub rubric_version_id: String,
    pub kind: String,
    pub reviewer_assignment_id: Option<String>,
    pub status: String,
    pub gate: Value,
    pub scores: Value,
    /// Stored as `{ rubric_version_id, ...Computed fields }`.
    pub computed: Option<Value>,
    pub gate_passed: Option<bool>,
    pub created_at: String,
    pub submitted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopicDetail {
    pub topic: Topic,
    pub versions: Vec<TopicVersionRecord>,
    pub assessments: Vec<AssessmentRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopicSummary {
    pub id: String,
    pub code: String,
    pub title: String,
    pub state: String,
    pub current_version_id: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateSubmitResult {
    pub assessment: AssessmentRecord,
    pub gate_passed: bool,
    pub issues: Vec<ValidationIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RubricInfo {
    pub id: String,
    pub rubric_id: String,
    pub label: String,
    pub status: String,
    pub is_default: bool,
    pub content_sha256: String,
    pub content: Value,
}

fn topic_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Topic> {
    Ok(Topic {
        id: r.get(0)?,
        code: r.get(1)?,
        state: r.get(2)?,
        current_version_id: r.get(3)?,
        created_at: r.get(4)?,
        updated_at: r.get(5)?,
    })
}

const TOPIC_COLS: &str = "id, code, state, current_version_id, created_at, updated_at";

pub fn get_topic(conn: &Connection, topic_id: &str) -> AppResult<Topic> {
    let sql = format!("SELECT {TOPIC_COLS} FROM topics WHERE id = ?1");
    conn.query_row(&sql, [topic_id], topic_from_row)
        .optional()?
        .ok_or_else(|| AppError::new("TOPIC_NOT_FOUND", format!("找不到候选题 {topic_id}")))
}

pub fn list_topics(conn: &Connection) -> AppResult<Vec<TopicSummary>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.code, t.state, t.current_version_id, t.updated_at,
                COALESCE(v.content_json, '{}')
         FROM topics t LEFT JOIN topic_versions v ON v.id = t.current_version_id
         ORDER BY t.updated_at DESC, t.code DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let content: String = r.get(5)?;
        let title = serde_json::from_str::<TopicContent>(&content)
            .map(|c| c.title)
            .unwrap_or_default();
        Ok(TopicSummary {
            id: r.get(0)?,
            code: r.get(1)?,
            title,
            state: r.get(2)?,
            current_version_id: r.get(3)?,
            updated_at: r.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn version_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<TopicVersionRecord> {
    let content_raw: String = r.get(3)?;
    let content: Value = serde_json::from_str(&content_raw).unwrap_or(Value::Null);
    Ok(TopicVersionRecord {
        id: r.get(0)?,
        topic_id: r.get(1)?,
        version_no: r.get(2)?,
        content,
        content_sha256: r.get(4)?,
        change_note: r.get(5)?,
        created_at: r.get(6)?,
    })
}

pub fn list_versions(conn: &Connection, topic_id: &str) -> AppResult<Vec<TopicVersionRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id, topic_id, version_no, content_json, content_sha256, change_note, created_at
         FROM topic_versions WHERE topic_id = ?1 ORDER BY version_no DESC",
    )?;
    let rows = stmt.query_map([topic_id], version_from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

fn parse_gate_map(s: &str) -> GateMap {
    serde_json::from_str(s).unwrap_or_default()
}

fn assessment_from_row(
    conn: &Connection,
    r: &rusqlite::Row<'_>,
) -> rusqlite::Result<AssessmentRecord> {
    let gate_json: String = r.get(6)?;
    let scores_json: String = r.get(7)?;
    let computed_json: Option<String> = r.get(8)?;
    let rubric_version_id: String = r.get(2)?;
    let gate: Value = serde_json::from_str(&gate_json).unwrap_or(Value::Object(Default::default()));
    let scores: Value =
        serde_json::from_str(&scores_json).unwrap_or(Value::Object(Default::default()));
    let computed: Option<Value> = computed_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());

    let gate_passed = if gate.as_object().map(|o| o.is_empty()).unwrap_or(true) {
        None
    } else if let Ok(rubric) = load_rubric(conn, &rubric_version_id) {
        Some(gate_is_passed(&rubric, &parse_gate_map(&gate_json)))
    } else {
        None
    };

    Ok(AssessmentRecord {
        id: r.get(0)?,
        topic_version_id: r.get(1)?,
        rubric_version_id,
        kind: r.get(3)?,
        reviewer_assignment_id: r.get(4)?,
        status: r.get(5)?,
        gate,
        scores,
        computed,
        gate_passed,
        created_at: r.get(9)?,
        submitted_at: r.get(10)?,
    })
}

pub fn list_assessments(conn: &Connection, topic_id: &str) -> AppResult<Vec<AssessmentRecord>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.topic_version_id, a.rubric_version_id, a.kind, a.reviewer_assignment_id,
                a.status, a.gate_json, a.scores_json, a.computed_json, a.created_at, a.submitted_at
         FROM assessments a JOIN topic_versions v ON v.id = a.topic_version_id
         WHERE v.topic_id = ?1 ORDER BY a.created_at DESC",
    )?;
    let rows = stmt.query_map([topic_id], |r| assessment_from_row(conn, r))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn get_assessment(conn: &Connection, assessment_id: &str) -> AppResult<AssessmentRecord> {
    let mut stmt = conn.prepare(
        "SELECT id, topic_version_id, rubric_version_id, kind, reviewer_assignment_id,
                status, gate_json, scores_json, computed_json, created_at, submitted_at
         FROM assessments WHERE id = ?1",
    )?;
    let mut rows = stmt.query([assessment_id])?;
    if let Some(r) = rows.next()? {
        Ok(assessment_from_row(conn, r)?)
    } else {
        Err(AppError::new(
            "ASSESSMENT_NOT_FOUND",
            format!("找不到评分 {assessment_id}"),
        ))
    }
}

pub fn get_topic_detail(conn: &Connection, topic_id: &str) -> AppResult<TopicDetail> {
    let topic = get_topic(conn, topic_id)?;
    let versions = list_versions(conn, topic_id)?;
    let assessments = list_assessments(conn, topic_id)?;
    Ok(TopicDetail {
        topic,
        versions,
        assessments,
    })
}

fn content_json(content: &TopicContent) -> String {
    serde_json::to_string(content).expect("topic content serializes")
}

fn next_topic_code(conn: &Connection) -> AppResult<String> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM topics", [], |r| r.get(0))?;
    Ok(format!("T-{:04}", n + 1))
}

pub fn create_topic(
    conn: &Connection,
    content: &TopicContent,
    change_note: &str,
) -> AppResult<TopicDetail> {
    if content.title.trim().is_empty() {
        return Err(AppError::new("TITLE_REQUIRED", "短标题不能为空"));
    }
    let id = Uuid::new_v4().to_string();
    let code = next_topic_code(conn)?;
    let now = now_iso();
    let version_id = Uuid::new_v4().to_string();
    let content_str = content_json(content);
    let hash = sha256_hex(content_str.as_bytes());
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO topics(id, code, state, current_version_id, created_at, updated_at)
         VALUES(?1, ?2, 'draft', NULL, ?3, ?3)",
        params![id, code, now],
    )?;
    tx.execute(
        "INSERT INTO topic_versions(id, topic_id, version_no, content_json, content_sha256, change_note, created_at)
         VALUES(?1, ?2, 1, ?3, ?4, ?5, ?6)",
        params![version_id, id, content_str, hash, change_note, now],
    )?;
    tx.execute(
        "UPDATE topics SET current_version_id = ?1 WHERE id = ?2",
        params![version_id, id],
    )?;
    append_event(
        &tx,
        "owner",
        "TOPIC_CREATED",
        "topic",
        &id,
        &json!({"topic_id": id, "code": code, "version_id": version_id, "version_no": 1}),
    )?;
    append_event(
        &tx,
        "owner",
        "VERSION_CREATED",
        "topic_version",
        &version_id,
        &json!({"topic_id": id, "version_id": version_id, "version_no": 1, "change_note": change_note}),
    )?;
    tx.commit()?;
    get_topic_detail(conn, &id)
}

pub fn create_topic_version(
    conn: &Connection,
    topic_id: &str,
    content: &TopicContent,
    change_note: &str,
) -> AppResult<TopicDetail> {
    if content.title.trim().is_empty() {
        return Err(AppError::new("TITLE_REQUIRED", "短标题不能为空"));
    }
    let _topic = get_topic(conn, topic_id)?;
    let next_no: i64 = conn.query_row(
        "SELECT COALESCE(MAX(version_no), 0) + 1 FROM topic_versions WHERE topic_id = ?1",
        [topic_id],
        |r| r.get(0),
    )?;
    let vid = Uuid::new_v4().to_string();
    let now = now_iso();
    let content_str = content_json(content);
    let hash = sha256_hex(content_str.as_bytes());
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO topic_versions(id, topic_id, version_no, content_json, content_sha256, change_note, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![vid, topic_id, next_no, content_str, hash, change_note, now],
    )?;
    tx.execute(
        "UPDATE topics SET current_version_id = ?1, state = 'draft', updated_at = ?2 WHERE id = ?3",
        params![vid, now, topic_id],
    )?;
    append_event(
        &tx,
        "owner",
        "VERSION_CREATED",
        "topic_version",
        &vid,
        &json!({"topic_id": topic_id, "version_id": vid, "version_no": next_no, "change_note": change_note}),
    )?;
    tx.commit()?;
    get_topic_detail(conn, topic_id)
}

/// Submit/update gate screening. Gate entries are stored as a draft self-assessment
/// (so that later `assessment_submit` can fill scores against the same record).
pub fn submit_gate(
    conn: &Connection,
    topic_version_id: &str,
    gates: &GateMap,
) -> AppResult<GateSubmitResult> {
    let topic_id: String = conn
        .query_row(
            "SELECT topic_id FROM topic_versions WHERE id = ?1",
            [topic_version_id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::new("VERSION_NOT_FOUND", "找不到候选题版本"))?;

    let submitted: i64 = conn.query_row(
        "SELECT COUNT(*) FROM assessments WHERE topic_version_id = ?1 AND kind='self' AND status='submitted'",
        [topic_version_id],
        |r| r.get(0),
    )?;
    if submitted > 0 {
        return Err(AppError::new(
            "IMMUTABLE_RECORD",
            "此版本已提交自评；修改请创建新版本",
        ));
    }

    let rubric = load_rubric(conn, DEFAULT_RUBRIC_ID)?;
    let issues = validate_gates(&rubric, gates);
    if gates.keys().any(|c| rubric.gate(c).is_none()) {
        return Err(AppError::with_fields(
            "VALIDATION_ERROR",
            "门槛填写有误",
            issues.iter().filter_map(|i| i.field.clone()).collect(),
        ));
    }
    // We persist even a failed gate result (as draft evidence) but return the issues.
    let gate_value = serde_json::to_value(gates)?;
    let gate_str = serde_json::to_string(&gate_value)?;
    let passed = gate_is_passed(&rubric, gates);
    let now = now_iso();

    let existing: Option<String> = conn
        .query_row(
            "SELECT id FROM assessments WHERE topic_version_id = ?1 AND kind='self' AND status='draft' ORDER BY created_at DESC LIMIT 1",
            [topic_version_id],
            |r| r.get(0),
        )
        .optional()?;

    let tx = conn.unchecked_transaction()?;
    let assessment_id: String;
    if let Some(id) = existing {
        assessment_id = id;
        tx.execute(
            "UPDATE assessments SET gate_json = ?1, created_at = created_at WHERE id = ?2",
            params![gate_str, assessment_id],
        )?;
    } else {
        assessment_id = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO assessments(id, topic_version_id, rubric_version_id, kind, status, gate_json, scores_json, created_at)
             VALUES(?1, ?2, ?3, 'self', 'draft', ?4, '{}', ?5)",
            params![assessment_id, topic_version_id, DEFAULT_RUBRIC_ID, gate_str, now],
        )?;
    }
    let new_state = if passed { "gate_passed" } else { "gate_failed" };
    tx.execute(
        "UPDATE topics SET state = ?1, updated_at = ?2 WHERE id = ?3",
        params![new_state, now, topic_id],
    )?;
    append_event(
        &tx,
        "owner",
        "GATE_SUBMITTED",
        "assessment",
        &assessment_id,
        &json!({"topic_id": topic_id, "topic_version_id": topic_version_id, "gate_passed": passed}),
    )?;
    tx.commit()?;

    let assessment = get_assessment(conn, &assessment_id)?;
    Ok(GateSubmitResult {
        assessment,
        gate_passed: passed,
        issues,
    })
}

/// Validate and compute, then submit a draft self-assessment.
pub fn submit_self_assessment(
    conn: &Connection,
    assessment_id: &str,
    scores: &ScoreMap,
) -> AppResult<AssessmentRecord> {
    let rec = get_assessment(conn, assessment_id)?;
    if rec.kind != "self" {
        return Err(AppError::new("NOT_SELF_ASSESSMENT", "只能提交自己的自评"));
    }
    if rec.status != "draft" {
        return Err(AppError::new(
            "IMMUTABLE_RECORD",
            "该评分已提交，不能再次修改",
        ));
    }
    let rubric = load_rubric(conn, &rec.rubric_version_id)?;
    let gates: GateMap = serde_json::from_str(&rec.gate.to_string())?;
    let computed = match compute(&rubric, &gates, scores) {
        Ok(c) => c,
        Err(issues) => {
            let fields: Vec<String> = issues.iter().filter_map(|i| i.field.clone()).collect();
            return Err(AppError::with_fields(
                "VALIDATION_ERROR",
                format!(
                    "评分未通过校验：{}",
                    issues
                        .first()
                        .map(|i| i.message.clone())
                        .unwrap_or_default()
                ),
                fields,
            ));
        }
    };
    let topic_id: String = conn.query_row(
        "SELECT topic_id FROM topic_versions WHERE id = ?1",
        [rec.topic_version_id.as_str()],
        |r| r.get(0),
    )?;
    let scores_str = serde_json::to_string(scores)?;
    let snapshot = json!({
        "rubric_version_id": rec.rubric_version_id,
        "computed": computed,
    });
    let snapshot_str = serde_json::to_string(&snapshot)?;
    let now = now_iso();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE assessments SET scores_json = ?1, computed_json = ?2, status = 'submitted', submitted_at = ?3
         WHERE id = ?4",
        params![scores_str, snapshot_str, now, assessment_id],
    )?;
    tx.execute(
        "UPDATE topics SET state = 'self_scored', updated_at = ?1 WHERE id = ?2",
        params![now, topic_id],
    )?;
    append_event(
        &tx,
        "owner",
        "ASSESSMENT_SUBMITTED",
        "assessment",
        assessment_id,
        &json!({"topic_id": topic_id, "topic_version_id": rec.topic_version_id, "rubric_version_id": rec.rubric_version_id}),
    )?;
    tx.commit()?;
    get_assessment(conn, assessment_id)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RubricOption {
    pub id: String,
    pub label: String,
    pub rubric_id: String,
    pub is_default: bool,
}

pub fn list_rubric_versions(conn: &Connection) -> AppResult<Vec<RubricOption>> {
    let mut stmt = conn.prepare(
        "SELECT id, label, rubric_id, is_default FROM rubric_versions ORDER BY created_at",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(RubricOption {
            id: r.get(0)?,
            label: r.get(1)?,
            rubric_id: r.get(2)?,
            is_default: r.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn get_rubric_info(
    conn: &Connection,
    rubric_version_id: Option<&str>,
) -> AppResult<RubricInfo> {
    let id = rubric_version_id.unwrap_or(DEFAULT_RUBRIC_ID);
    let row = conn
        .query_row(
            "SELECT id, rubric_id, label, status, is_default, content_sha256, content_json
             FROM rubric_versions WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| AppError::new("RUBRIC_NOT_FOUND", "找不到 rubric 版本"))?;
    let content: Value = serde_json::from_str(&row.6)?;
    Ok(RubricInfo {
        id: row.0,
        rubric_id: row.1,
        label: row.2,
        status: row.3,
        is_default: row.4 != 0,
        content_sha256: row.5,
        content,
    })
}

pub fn append_event(
    conn: &Connection,
    actor: &str,
    action: &str,
    entity_type: &str,
    entity_id: &str,
    payload: &Value,
) -> AppResult<AuditRecord> {
    let last: Option<(i64, String)> = conn
        .query_row(
            "SELECT seq, event_hash FROM event_log ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (seq, prev) = match last {
        Some((s, h)) => (s + 1, h),
        None => (1, GENESIS_HASH.to_string()),
    };
    let payload_json = serde_json::to_string(payload)?;
    let mut ev = AuditRecord {
        seq,
        event_uuid: Uuid::new_v4().to_string(),
        occurred_at: now_iso(),
        actor: actor.to_string(),
        action: action.to_string(),
        entity_type: entity_type.to_string(),
        entity_id: entity_id.to_string(),
        payload_json,
        prev_hash: prev.clone(),
        event_hash: String::new(),
    };
    ev.event_hash = compute_event_hash(&prev, &ev);
    conn.execute(
        "INSERT INTO event_log(seq, event_uuid, occurred_at, actor, action, entity_type, entity_id, payload_json, prev_hash, event_hash)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            ev.seq,
            ev.event_uuid,
            ev.occurred_at,
            ev.actor,
            ev.action,
            ev.entity_type,
            ev.entity_id,
            ev.payload_json,
            ev.prev_hash,
            ev.event_hash
        ],
    )?;
    Ok(ev)
}

pub fn list_audit_events(conn: &Connection, limit: usize) -> AppResult<Vec<AuditRecord>> {
    let mut stmt = conn.prepare(
        "SELECT seq, event_uuid, occurred_at, actor, action, entity_type, entity_id, payload_json, prev_hash, event_hash
         FROM (SELECT * FROM event_log ORDER BY seq DESC LIMIT ?1) ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([limit as i64], |r| {
        Ok(AuditRecord {
            seq: r.get(0)?,
            event_uuid: r.get(1)?,
            occurred_at: r.get(2)?,
            actor: r.get(3)?,
            action: r.get(4)?,
            entity_type: r.get(5)?,
            entity_id: r.get(6)?,
            payload_json: r.get(7)?,
            prev_hash: r.get(8)?,
            event_hash: r.get(9)?,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn verify_audit(conn: &Connection) -> AppResult<VerifyReport> {
    let mut stmt = conn.prepare(
        "SELECT seq, event_uuid, occurred_at, actor, action, entity_type, entity_id, payload_json, prev_hash, event_hash
         FROM event_log ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(AuditRecord {
            seq: r.get(0)?,
            event_uuid: r.get(1)?,
            occurred_at: r.get(2)?,
            actor: r.get(3)?,
            action: r.get(4)?,
            entity_type: r.get(5)?,
            entity_id: r.get(6)?,
            payload_json: r.get(7)?,
            prev_hash: r.get(8)?,
            event_hash: r.get(9)?,
        })
    })?;
    let mut events = Vec::new();
    for row in rows {
        events.push(row?);
    }
    Ok(verify_chain(&events))
}

pub const NEW_DRAFT_KEY: &str = "__new__";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopicDraft {
    pub topic_id: Option<String>,
    pub base_version_id: Option<String>,
    pub content: TopicContent,
    pub updated_at: String,
}

/// Drafts are intentionally separate from versions and the audit chain: they
/// only help the owner finish typing and never affect workflow state.
pub fn get_draft(conn: &Connection, draft_key: &str) -> AppResult<Option<TopicDraft>> {
    let row = conn
        .query_row(
            "SELECT topic_id, base_version_id, content_json, updated_at
             FROM topic_drafts WHERE draft_key = ?1",
            [draft_key],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some((topic_id, base_version_id, content_json, updated_at)) => {
            let content: TopicContent = serde_json::from_str(&content_json)?;
            Ok(Some(TopicDraft {
                topic_id,
                base_version_id,
                content,
                updated_at,
            }))
        }
    }
}

pub fn save_draft(
    conn: &Connection,
    draft_key: &str,
    base_version_id: Option<&str>,
    content: &TopicContent,
) -> AppResult<TopicDraft> {
    let topic_id = if draft_key == NEW_DRAFT_KEY {
        None
    } else {
        Some(draft_key.to_string())
    };
    let updated_at = now_iso();
    let content_json = serde_json::to_string(content)?;
    conn.execute(
        "INSERT INTO topic_drafts(draft_key, topic_id, base_version_id, content_json, updated_at)
         VALUES(?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(draft_key) DO UPDATE SET
             topic_id = excluded.topic_id,
             base_version_id = excluded.base_version_id,
             content_json = excluded.content_json,
             updated_at = excluded.updated_at",
        params![
            draft_key,
            topic_id,
            base_version_id,
            content_json,
            updated_at
        ],
    )?;
    Ok(TopicDraft {
        topic_id,
        base_version_id: base_version_id.map(|s| s.to_string()),
        content: content.clone(),
        updated_at,
    })
}

pub fn delete_draft(conn: &Connection, draft_key: &str) -> AppResult<()> {
    conn.execute("DELETE FROM topic_drafts WHERE draft_key = ?1", [draft_key])?;
    Ok(())
}
