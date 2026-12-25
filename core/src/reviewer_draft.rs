//! Reviewer-only drafts, kept separate from the owner database and audit trail.

use crate::error::{AppError, AppResult};
use crate::rubric::sha256_hex;
use crate::store::now_iso;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewerDraft {
    pub schema_version: String,
    pub pack_id: String,
    pub payload_sha256: String,
    pub updated_at: String,
    pub values: Value,
}

fn draft_path(dir: &Path, pack_id: &str, payload_sha256: &str) -> PathBuf {
    let key = sha256_hex(format!("{pack_id}\u{1f}{payload_sha256}").as_bytes());
    dir.join(format!("{key}.json"))
}

pub fn load_reviewer_draft(
    dir: &Path,
    pack_id: &str,
    payload_sha256: &str,
) -> AppResult<Option<ReviewerDraft>> {
    let path = draft_path(dir, pack_id, payload_sha256);
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path)?;
    let draft: ReviewerDraft = serde_json::from_str(&raw)
        .map_err(|_| AppError::new("REVIEWER_DRAFT_INVALID", "评审草稿文件格式不对"))?;
    if draft.schema_version != "reviewdraft-1"
        || draft.pack_id != pack_id
        || draft.payload_sha256 != payload_sha256
    {
        return Ok(None);
    }
    Ok(Some(draft))
}

pub fn save_reviewer_draft(
    dir: &Path,
    pack_id: &str,
    payload_sha256: &str,
    values: &Value,
) -> AppResult<ReviewerDraft> {
    let draft = ReviewerDraft {
        schema_version: "reviewdraft-1".to_string(),
        pack_id: pack_id.to_string(),
        payload_sha256: payload_sha256.to_string(),
        updated_at: now_iso(),
        values: values.clone(),
    };
    fs::create_dir_all(dir)?;
    let path = draft_path(dir, pack_id, payload_sha256);
    fs::write(&path, serde_json::to_string_pretty(&draft)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(draft)
}

pub fn delete_reviewer_draft(dir: &Path, pack_id: &str, payload_sha256: &str) -> AppResult<()> {
    let path = draft_path(dir, pack_id, payload_sha256);
    if path.is_file() {
        fs::remove_file(path)?;
    }
    Ok(())
}
