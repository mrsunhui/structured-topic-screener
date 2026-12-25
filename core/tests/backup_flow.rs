use screener_core::backup::{
    create_backup, ensure_daily_backup, list_backups, restore_backup, restore_backup_file,
};
use screener_core::store::{self, create_topic, list_topics, verify_audit, TopicContent};
use std::path::Path;

fn title(s: &str) -> TopicContent {
    TopicContent {
        title: s.into(),
        question: "问题".into(),
        ..Default::default()
    }
}

#[test]
fn backup_restore_roundtrip_restores_data_and_chain() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("app.sqlite");
    let backups = dir.path().join("backups");
    let mut conn = store::open_db(&db_path).unwrap();
    create_topic(&conn, &title("备份前"), "初稿").unwrap();
    let saved = create_backup(&conn, &backups).unwrap();
    assert!(Path::new(&saved.path).is_file());
    let listed = list_backups(&conn, &backups).unwrap();
    assert!(listed.iter().any(|b| b.file_name
        == Path::new(&saved.path)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()));
    assert!(Path::new(&saved.manifest_path).is_file());
    assert_eq!(saved.manifest.database_sha256.len(), 64);
    assert!(saved.manifest.audit_ok);
    assert_eq!(saved.manifest.event_count, 2);

    create_topic(&conn, &title("备份后新建"), "初稿").unwrap();
    assert_eq!(list_topics(&conn).unwrap().len(), 2);

    let restored = restore_backup(&mut conn, Path::new(&saved.path), &backups).unwrap();
    assert!(restored.audit_ok);
    assert_eq!(restored.event_count, 3);
    let topics = list_topics(&conn).unwrap();
    assert_eq!(topics.len(), 1);
    assert_eq!(topics[0].title, "备份前");
    assert!(Path::new(&restored.pre_restore_backup).is_file());

    let report = verify_audit(&conn).unwrap();
    assert!(report.ok, "{}", report.message);
    assert_eq!(report.count, restored.event_count);
    assert_eq!(report.head, restored.last_event_hash);
    let events = store::list_audit_events(&conn, 20).unwrap();
    assert_eq!(events.last().unwrap().action, "BACKUP_RESTORED");
}

#[test]
fn restore_rejects_a_bad_manifest_without_touching_current_data() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("app.sqlite");
    let backups = dir.path().join("backups");
    let mut conn = store::open_db(&db_path).unwrap();
    create_topic(&conn, &title("现在"), "初稿").unwrap();
    let saved = create_backup(&conn, &backups).unwrap();
    let manifest_path = Path::new(&saved.manifest_path);
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(manifest_path).unwrap()).unwrap();
    manifest["database_sha256"] = serde_json::json!("not-the-hash");
    std::fs::write(manifest_path, manifest.to_string()).unwrap();

    let err = restore_backup(&mut conn, Path::new(&saved.path), &backups).unwrap_err();
    assert_eq!(err.code, "BACKUP_HASH_MISMATCH");
    assert_eq!(list_topics(&conn).unwrap().len(), 1);
    assert!(verify_audit(&conn).unwrap().ok);
}

#[test]
fn daily_backup_runs_once_per_local_day() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("app.sqlite");
    let backups = dir.path().join("backups");
    let conn = store::open_db(&db_path).unwrap();

    let first = ensure_daily_backup(&conn, &backups).unwrap().unwrap();
    assert!(Path::new(&first.path).is_file());
    let note: String = conn
        .query_row(
            "SELECT note FROM backup_log WHERE path = ?1",
            [first.path.as_str()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(note, "daily");
    assert!(ensure_daily_backup(&conn, &backups).unwrap().is_none());

    conn.execute(
        "UPDATE backup_log SET created_at = '2000-01-01T00:00:00Z' WHERE note = 'daily'",
        [],
    )
    .unwrap();
    let next = ensure_daily_backup(&conn, &backups).unwrap().unwrap();
    assert_ne!(first.path, next.path);
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM backup_log WHERE note='daily'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn restore_backup_file_accepts_an_internal_filename_and_rejects_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("app.sqlite");
    let backups = dir.path().join("backups");
    let mut conn = store::open_db(&db_path).unwrap();
    create_topic(&conn, &title("原样"), "初稿").unwrap();
    let saved = create_backup(&conn, &backups).unwrap();
    let file_name = Path::new(&saved.path)
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    create_topic(&conn, &title("后加"), "初稿").unwrap();
    restore_backup_file(&mut conn, &backups, &file_name).unwrap();
    assert_eq!(list_topics(&conn).unwrap().len(), 1);
    assert_eq!(
        restore_backup_file(&mut conn, &backups, "../app.sqlite")
            .unwrap_err()
            .code,
        "BACKUP_INVALID"
    );
    // After restore, the on-disk snapshot list is rebuilt from the directory even if
    // that snapshot happened before its own backup_log row was written.
    assert!(!list_backups(&conn, &backups).unwrap().is_empty());
}
