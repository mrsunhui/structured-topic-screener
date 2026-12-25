//! Append-only audit event hash chain.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub seq: i64,
    pub event_uuid: String,
    pub occurred_at: String,
    pub actor: String,
    pub action: String,
    pub entity_type: String,
    pub entity_id: String,
    pub payload_json: String,
    pub prev_hash: String,
    pub event_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyReport {
    pub ok: bool,
    pub count: usize,
    pub head: Option<String>,
    pub first_bad_seq: Option<i64>,
    pub message: String,
}

/// Hash covers every stored field of the event except event_hash itself.
/// Fields are joined with newlines; payload_json is stored as canonical JSON.
pub fn compute_event_hash(prev_hash: &str, ev: &AuditRecord) -> String {
    let mut material = String::new();
    material.push_str(prev_hash);
    material.push('\n');
    material.push_str(&ev.seq.to_string());
    material.push('\n');
    material.push_str(&ev.event_uuid);
    material.push('\n');
    material.push_str(&ev.occurred_at);
    material.push('\n');
    material.push_str(&ev.actor);
    material.push('\n');
    material.push_str(&ev.action);
    material.push('\n');
    material.push_str(&ev.entity_type);
    material.push('\n');
    material.push_str(&ev.entity_id);
    material.push('\n');
    material.push_str(&ev.payload_json);
    hex::encode(Sha256::digest(material.as_bytes()))
}

pub fn verify_chain(events: &[AuditRecord]) -> VerifyReport {
    let mut expected_prev = GENESIS_HASH.to_string();
    for ev in events {
        if ev.prev_hash != expected_prev {
            return VerifyReport {
                ok: false,
                count: events.len(),
                head: events.last().map(|e| e.event_hash.clone()),
                first_bad_seq: Some(ev.seq),
                message: "prev_hash 与上一条事件不连续".into(),
            };
        }
        let recomputed = compute_event_hash(&ev.prev_hash, ev);
        if recomputed != ev.event_hash {
            return VerifyReport {
                ok: false,
                count: events.len(),
                head: events.last().map(|e| e.event_hash.clone()),
                first_bad_seq: Some(ev.seq),
                message: "event_hash 与事件内容不符（可能被修改）".into(),
            };
        }
        expected_prev = ev.event_hash.clone();
    }
    VerifyReport {
        ok: true,
        count: events.len(),
        head: events.last().map(|e| e.event_hash.clone()),
        first_bad_seq: None,
        message: "审计链完整".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(seq: i64, prev: &str) -> AuditRecord {
        let mut r = AuditRecord {
            seq,
            event_uuid: format!("uuid-{seq}"),
            occurred_at: "2026-12-25T00:00:00Z".into(),
            actor: "owner".into(),
            action: "TOPIC_CREATED".into(),
            entity_type: "topic".into(),
            entity_id: "t1".into(),
            payload_json: r#"{"a":1}"#.into(),
            prev_hash: prev.into(),
            event_hash: String::new(),
        };
        r.event_hash = compute_event_hash(prev, &r);
        r
    }

    #[test]
    fn chain_of_two_verifies() {
        let a = make(1, GENESIS_HASH);
        let b = make(2, &a.event_hash);
        let report = verify_chain(&[a, b]);
        assert!(report.ok, "{}", report.message);
        assert_eq!(report.count, 2);
    }

    #[test]
    fn tampering_is_found_at_first_bad_seq() {
        let a = make(1, GENESIS_HASH);
        let b = make(2, &a.event_hash);
        let mut list = vec![a, b];
        list[1].payload_json = r#"{"a":2}"#.into();
        let report = verify_chain(&list);
        assert!(!report.ok);
        assert_eq!(report.first_bad_seq, Some(2));
    }

    #[test]
    fn broken_prev_hash_is_detected() {
        let a = make(1, GENESIS_HASH);
        let b = make(2, &a.event_hash);
        let mut list = vec![a, b];
        list[1].prev_hash = "f".repeat(64);
        list[1].event_hash = compute_event_hash(&list[1].prev_hash, &list[1]);
        let report = verify_chain(&list);
        assert!(!report.ok);
        assert_eq!(report.first_bad_seq, Some(2));
    }
}
