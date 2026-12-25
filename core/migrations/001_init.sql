-- Screener schema v1 (draft, 2026-12-25)
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS rubric_versions (
    id TEXT PRIMARY KEY,
    rubric_id TEXT NOT NULL,
    label TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('draft', 'active', 'retired')),
    content_json TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    created_at TEXT NOT NULL,
    published_at TEXT,
    is_default INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS topics (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    state TEXT NOT NULL DEFAULT 'draft',
    current_version_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS topic_versions (
    id TEXT PRIMARY KEY,
    topic_id TEXT NOT NULL REFERENCES topics(id),
    version_no INTEGER NOT NULL,
    content_json TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    change_note TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    UNIQUE (topic_id, version_no)
);

CREATE TABLE IF NOT EXISTS assessments (
    id TEXT PRIMARY KEY,
    topic_version_id TEXT NOT NULL REFERENCES topic_versions(id),
    rubric_version_id TEXT NOT NULL REFERENCES rubric_versions(id),
    kind TEXT NOT NULL CHECK (kind IN ('self', 'reviewer')),
    reviewer_assignment_id TEXT,
    status TEXT NOT NULL CHECK (status IN ('draft', 'submitted', 'voided')),
    gate_json TEXT NOT NULL DEFAULT '{}',
    scores_json TEXT NOT NULL DEFAULT '{}',
    computed_json TEXT,
    created_at TEXT NOT NULL,
    submitted_at TEXT,
    voided_at TEXT
);

CREATE TABLE IF NOT EXISTS review_rounds (
    id TEXT PRIMARY KEY,
    topic_version_id TEXT NOT NULL REFERENCES topic_versions(id),
    round_no INTEGER NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('open', 'closed', 'cancelled')),
    pack_manifest_json TEXT,
    pack_sha256 TEXT,
    created_at TEXT NOT NULL,
    closed_at TEXT,
    close_reason TEXT,
    UNIQUE (topic_version_id, round_no)
);

CREATE TABLE IF NOT EXISTS reviewer_assignments (
    id TEXT PRIMARY KEY,
    round_id TEXT NOT NULL REFERENCES review_rounds(id),
    reviewer_code TEXT NOT NULL,
    display_name TEXT NOT NULL DEFAULT '',
    invite_method TEXT NOT NULL DEFAULT 'offline' CHECK (invite_method IN ('offline', 'link')),
    token_hash TEXT,
    expires_at TEXT,
    status TEXT NOT NULL DEFAULT 'invited'
        CHECK (status IN ('invited', 'opened', 'submitted', 'revoked', 'expired')),
    created_at TEXT NOT NULL,
    UNIQUE (round_id, reviewer_code)
);

CREATE TABLE IF NOT EXISTS reviewer_submissions (
    id TEXT PRIMARY KEY,
    assignment_id TEXT NOT NULL UNIQUE REFERENCES reviewer_assignments(id),
    assessment_id TEXT NOT NULL UNIQUE REFERENCES assessments(id),
    comments_json TEXT NOT NULL DEFAULT '{}',
    overall_recommendation TEXT NOT NULL DEFAULT '',
    payload_sha256 TEXT NOT NULL,
    submitted_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS owner_responses (
    id TEXT PRIMARY KEY,
    round_id TEXT NOT NULL REFERENCES review_rounds(id),
    submission_id TEXT REFERENCES reviewer_submissions(id),
    issue_code TEXT,
    disposition TEXT NOT NULL CHECK (disposition IN ('accept', 'partial', 'reject')),
    response TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS decisions (
    id TEXT PRIMARY KEY,
    topic_version_id TEXT NOT NULL REFERENCES topic_versions(id),
    round_id TEXT,
    decision TEXT NOT NULL,
    rationale TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS ai_runs (
    id TEXT PRIMARY KEY,
    topic_version_id TEXT NOT NULL,
    task TEXT NOT NULL,
    provider TEXT NOT NULL DEFAULT '',
    model TEXT NOT NULL DEFAULT '',
    prompt_template TEXT NOT NULL DEFAULT '',
    prompt_sha256 TEXT NOT NULL DEFAULT '',
    input_sha256 TEXT NOT NULL DEFAULT '',
    output_json TEXT NOT NULL DEFAULT 'null',
    status TEXT NOT NULL DEFAULT 'success',
    created_at TEXT NOT NULL,
    user_action TEXT NOT NULL DEFAULT '',
    accepted_fields_json TEXT
);

CREATE TABLE IF NOT EXISTS attachments (
    id TEXT PRIMARY KEY,
    topic_version_id TEXT NOT NULL REFERENCES topic_versions(id),
    filename TEXT NOT NULL,
    mime TEXT NOT NULL DEFAULT '',
    bytes INTEGER NOT NULL DEFAULT 0,
    sha256 TEXT NOT NULL,
    stored_path TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS event_log (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    event_uuid TEXT NOT NULL UNIQUE,
    occurred_at TEXT NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    prev_hash TEXT NOT NULL,
    event_hash TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS outcome_records (
    id TEXT PRIMARY KEY,
    topic_id TEXT NOT NULL REFERENCES topics(id),
    followup_month INTEGER NOT NULL,
    status TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    recorded_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS backup_log (
    id TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    verified INTEGER NOT NULL DEFAULT 0,
    note TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS app_setting (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_topic_versions_topic ON topic_versions(topic_id, version_no);
CREATE INDEX IF NOT EXISTS idx_assessments_version ON assessments(topic_version_id, kind, status);
CREATE INDEX IF NOT EXISTS idx_review_rounds_version ON review_rounds(topic_version_id, round_no);
CREATE INDEX IF NOT EXISTS idx_reviewer_assignments_round ON reviewer_assignments(round_id);
CREATE INDEX IF NOT EXISTS idx_event_entity ON event_log(entity_type, entity_id, seq);
CREATE UNIQUE INDEX IF NOT EXISTS idx_assignments_token
    ON reviewer_assignments(token_hash) WHERE token_hash IS NOT NULL;

-- SQLite does not allow a partial uniqueness with WHERE and also easy because the
-- design says one submission per assessment. Those are enforced in service layer.

-- Immutability triggers (defence in depth).
CREATE TRIGGER IF NOT EXISTS event_log_no_update
BEFORE UPDATE ON event_log
BEGIN
    SELECT RAISE(ABORT, 'event_log is append-only: update is forbidden');
END;

CREATE TRIGGER IF NOT EXISTS event_log_no_delete
BEFORE DELETE ON event_log
BEGIN
    SELECT RAISE(ABORT, 'event_log is append-only: delete is forbidden');
END;

CREATE TRIGGER IF NOT EXISTS assessment_submitted_immutable
BEFORE UPDATE ON assessments
WHEN OLD.status = 'submitted'
BEGIN
    SELECT RAISE(ABORT, 'submitted assessment is immutable');
END;

CREATE TRIGGER IF NOT EXISTS assessment_submitted_no_delete
BEFORE DELETE ON assessments
WHEN OLD.status = 'submitted'
BEGIN
    SELECT RAISE(ABORT, 'submitted assessment cannot be deleted');
END;

CREATE TRIGGER IF NOT EXISTS topic_version_immutable
BEFORE UPDATE ON topic_versions
BEGIN
    SELECT RAISE(ABORT, 'topic_version is immutable; create a new version');
END;

CREATE TRIGGER IF NOT EXISTS topic_version_no_delete
BEFORE DELETE ON topic_versions
BEGIN
    SELECT RAISE(ABORT, 'topic_version cannot be deleted');
END;

CREATE TABLE IF NOT EXISTS topic_drafts (
    draft_key TEXT PRIMARY KEY,
    topic_id TEXT,
    base_version_id TEXT,
    content_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
