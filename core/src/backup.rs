//! Whole-database backup and restore with a small sidecar manifest.
//! Restore validates the backup first, saves the current DB, and rolls back on a
//! failed post-restore audit check.

use crate::error::{AppError, AppResult};
use crate::rubric::sha256_hex;
use crate::store::{now_iso, verify_audit};
use chrono::Utc;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub schema_version: String,
    pub app_version: String,
    pub created_at: String,
    pub database_file: String,
    pub database_sha256: String,
    pub event_count: usize,
    pub last_event_seq: Option<i64>,
    pub last_event_hash: Option<String>,
    pub audit_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupInfo {
    pub path: String,
    pub manifest_path: String,
    pub manifest: BackupManifest,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreResult {
    pub restored_from: String,
    pub backup_sha256: String,
    pub pre_restore_backup: String,
    pub event_count: usize,
    pub last_event_hash: Option<String>,
    pub audit_ok: bool,
}

fn manifest_path_for(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("backup.sqlite");
    path.with_file_name(format!("{name}.manifest.json"))
}

fn file_sha(path: &Path) -> AppResult<String> {
    Ok(sha256_hex(&std::fs::read(path)?))
}

fn inspect_backup_file(path: &Path) -> AppResult<(usize, Option<i64>, Option<String>)> {
    if !path.is_file() {
        return Err(AppError::new("BACKUP_NOT_FOUND", "找不到这个备份文件"));
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| AppError::new("BACKUP_INVALID", format!("打不开备份：{e}")))?;
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .map_err(|e| AppError::new("BACKUP_INVALID", format!("备份完整性检查失败：{e}")))?;
    if !integrity.eq_ignore_ascii_case("ok") {
        return Err(AppError::new(
            "BACKUP_INVALID",
            format!("备份完整性检查失败：{integrity}"),
        ));
    }
    let mut fk = conn
        .prepare("PRAGMA foreign_key_check")
        .map_err(|e| AppError::new("BACKUP_INVALID", format!("备份外键检查失败：{e}")))?;
    let mut fk_rows = fk
        .query([])
        .map_err(|e| AppError::new("BACKUP_INVALID", format!("备份外键检查失败：{e}")))?;
    if fk_rows
        .next()
        .map_err(|e| AppError::new("BACKUP_INVALID", format!("备份外键检查失败：{e}")))?
        .is_some()
    {
        return Err(AppError::new("BACKUP_INVALID", "备份的外键检查没通过"));
    }
    let report = verify_audit(&conn).map_err(|e| {
        AppError::new(
            "BACKUP_INVALID",
            format!("备份里没有可校验的审计链：{}", e.message),
        )
    })?;
    if !report.ok {
        return Err(AppError::new(
            "BACKUP_INVALID",
            format!("备份的审计链校验失败：{}", report.message),
        ));
    }
    let last: Option<(i64, String)> = conn
        .query_row(
            "SELECT seq, event_hash FROM event_log ORDER BY seq DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok((report.count, last.as_ref().map(|x| x.0), last.map(|x| x.1)))
}

fn read_and_check_manifest(path: &Path, sha: &str) -> AppResult<()> {
    let mpath = manifest_path_for(path);
    if !mpath.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(&mpath)?;
    let manifest: BackupManifest = serde_json::from_str(&raw)
        .map_err(|e| AppError::new("BACKUP_INVALID", format!("备份的 manifest 格式不对：{e}")))?;
    if manifest.database_sha256 != sha {
        return Err(AppError::new(
            "BACKUP_HASH_MISMATCH",
            "备份文件和 manifest 的 SHA-256 对不上",
        ));
    }
    Ok(())
}

fn create_backup_with_note(
    conn: &Connection,
    backups_dir: &Path,
    note: &str,
) -> AppResult<BackupInfo> {
    std::fs::create_dir_all(backups_dir)?;
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let mut path = backups_dir.join(format!("backup_{stamp}.sqlite"));
    let mut n = 2;
    while path.exists() {
        path = backups_dir.join(format!("backup_{stamp}_{n}.sqlite"));
        n += 1;
    }
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    conn.backup(rusqlite::MAIN_DB, &path, rusqlite::backup::NO_PROGRESS)?;
    let sha = file_sha(&path)?;
    let (event_count, last_event_seq, last_event_hash) = inspect_backup_file(&path)?;
    let created_at = now_iso();
    let manifest = BackupManifest {
        schema_version: "backup-1".to_string(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        created_at: created_at.clone(),
        database_file: path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string(),
        database_sha256: sha.clone(),
        event_count,
        last_event_seq,
        last_event_hash: last_event_hash.clone(),
        audit_ok: true,
    };
    let manifest_path = manifest_path_for(&path);
    std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;
    let log_id = Uuid::new_v4().to_string();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO backup_log(id, created_at, path, sha256, verified, note) VALUES(?1, ?2, ?3, ?4, 1, ?5)",
        params![log_id, created_at, path.to_string_lossy(), sha, note],
    )?;
    crate::store::append_event(
        &tx,
        "owner",
        "BACKUP_EXPORTED",
        "backup",
        &log_id,
        &json!({"path": path.to_string_lossy(), "sha256": sha, "event_count": event_count, "kind": note}),
    )?;
    tx.commit()?;
    Ok(BackupInfo {
        path: path.to_string_lossy().to_string(),
        manifest_path: manifest_path.to_string_lossy().to_string(),
        manifest,
    })
}

pub fn create_backup(conn: &Connection, backups_dir: &Path) -> AppResult<BackupInfo> {
    create_backup_with_note(conn, backups_dir, "manual")
}

/// Create one backup on the first app start of a local day, if today's daily
/// backup does not already exist.
pub fn ensure_daily_backup(conn: &Connection, backups_dir: &Path) -> AppResult<Option<BackupInfo>> {
    let last: Option<String> = conn
        .query_row(
            "SELECT created_at FROM backup_log WHERE note = 'daily' ORDER BY created_at DESC, rowid DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let today = chrono::Local::now().date_naive();
    let last_day = last
        .as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&chrono::Local).date_naive());
    if last_day == Some(today) {
        return Ok(None);
    }
    create_backup_with_note(conn, backups_dir, "daily").map(Some)
}

pub fn restore_backup(
    conn: &mut Connection,
    backup_path: &Path,
    backups_dir: &Path,
) -> AppResult<RestoreResult> {
    let sha = file_sha(backup_path)?;
    read_and_check_manifest(backup_path, &sha)?;
    let (before_count, _, _) = inspect_backup_file(backup_path)?;

    let safety = create_backup_with_note(conn, backups_dir, "pre_restore")?;
    conn.restore(
        rusqlite::MAIN_DB,
        backup_path,
        rusqlite::backup::NO_PROGRESS,
    )?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;

    match verify_audit(conn) {
        Ok(r) if r.ok => r,
        result => {
            let message = match result {
                Ok(r) => r.message,
                Err(e) => e.message,
            };
            let rollback = conn.restore(
                rusqlite::MAIN_DB,
                Path::new(&safety.path),
                rusqlite::backup::NO_PROGRESS,
            );
            if rollback.is_err() {
                return Err(AppError::new(
                    "RESTORE_ROLLBACK_FAILED",
                    format!(
                        "恢复后校验失败（{message}），并且回滚到恢复前快照也失败；恢复前快照在 {}",
                        safety.path
                    ),
                ));
            }
            return Err(AppError::new(
                "RESTORE_VERIFY_FAILED",
                format!("恢复后审计链校验失败（{message}），已回滚到恢复前快照"),
            ));
        }
    };

    let log_id = Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO backup_log(id, created_at, path, sha256, verified, note) VALUES(?1, ?2, ?3, ?4, 1, 'restore')",
        params![log_id, now_iso(), backup_path.to_string_lossy(), sha],
    )?;
    crate::store::append_event(
        conn,
        "owner",
        "BACKUP_RESTORED",
        "backup",
        &log_id,
        &json!({
            "source": backup_path.to_string_lossy(),
            "source_sha256": sha,
            "pre_restore_backup": safety.path,
            "restored_event_count": before_count,
        }),
    )?;
    let final_report = verify_audit(conn)?;
    if !final_report.ok {
        return Err(AppError::new(
            "RESTORE_VERIFY_FAILED",
            format!("恢复后补记审计事件时校验失败：{}", final_report.message),
        ));
    }

    Ok(RestoreResult {
        restored_from: backup_path.to_string_lossy().to_string(),
        backup_sha256: sha,
        pre_restore_backup: safety.path,
        event_count: final_report.count,
        last_event_hash: final_report.head,
        audit_ok: true,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupListItem {
    pub id: String,
    pub created_at: String,
    pub file_name: String,
    pub sha256: String,
    pub verified: bool,
    pub note: String,
    pub size_bytes: u64,
    pub exists: bool,
}

/// Backups shown on the "备份与恢复" page. Restore events are not files of their own.
pub fn list_backups(conn: &Connection, backups_dir: &Path) -> AppResult<Vec<BackupListItem>> {
    if !backups_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(backups_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|x| x.to_str()) != Some("sqlite") {
            continue;
        }
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if !file_name.starts_with("backup_") {
            continue;
        }
        let log: Option<(String, String, String, i64, String)> = conn
            .query_row(
                "SELECT id, created_at, sha256, verified, note FROM backup_log WHERE path = ?1 LIMIT 1",
                [path.to_string_lossy().as_ref()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let manifest: Option<BackupManifest> = std::fs::read_to_string(manifest_path_for(&path))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok());
        let (id, created_at, sha256, verified, note) = match log {
            Some((id, created_at, sha, verified, note)) => {
                (id, created_at, sha, verified != 0, note)
            }
            None => (
                format!("file:{file_name}"),
                manifest
                    .as_ref()
                    .map(|m| m.created_at.clone())
                    .unwrap_or_default(),
                manifest
                    .as_ref()
                    .map(|m| m.database_sha256.clone())
                    .or_else(|| file_sha(&path).ok())
                    .unwrap_or_default(),
                manifest.is_some(),
                "file".to_string(),
            ),
        };
        let size_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        out.push(BackupListItem {
            id,
            created_at,
            file_name,
            sha256,
            verified,
            note,
            size_bytes,
            exists: true,
        });
    }
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then(b.file_name.cmp(&a.file_name))
    });
    Ok(out)
}

pub fn restore_backup_file(
    conn: &mut Connection,
    backups_dir: &Path,
    file_name: &str,
) -> AppResult<RestoreResult> {
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return Err(AppError::new("BACKUP_INVALID", "备份文件名不合法"));
    }
    let path = backups_dir.join(file_name);
    if !path.is_file() {
        return Err(AppError::new("BACKUP_NOT_FOUND", "这个备份文件已经不在了"));
    }
    restore_backup(conn, &path, backups_dir)
}

pub fn restore_backup_by_id(
    conn: &mut Connection,
    backups_dir: &Path,
    id: &str,
) -> AppResult<RestoreResult> {
    let path: Option<String> = conn
        .query_row("SELECT path FROM backup_log WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    let path = path.ok_or_else(|| AppError::new("BACKUP_NOT_FOUND", "找不到这条备份记录"))?;
    let path = Path::new(&path);
    if !path.is_file() {
        return Err(AppError::new("BACKUP_NOT_FOUND", "这个备份文件已经不在了"));
    }
    restore_backup(conn, path, backups_dir)
}
