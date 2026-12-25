//! Tauri 2 command layer for the personal topic screener.

#[allow(dead_code)]
mod linux_desktop;
mod portable;

use screener_core::ai as ai_core;
use screener_core::audit::{AuditRecord, VerifyReport};
use screener_core::backup::{BackupInfo, BackupListItem, RestoreResult};
use screener_core::error::{AppError, AppResult};
use screener_core::report;
use screener_core::review::{self, ReviewImportResult, ReviewRoundRecord};
use screener_core::reviewer_draft;
use screener_core::scoring::{Computed, GateMap, ScoreMap};
use screener_core::store::{
    self, AssessmentRecord, GateSubmitResult, RubricInfo, TopicContent, TopicDetail, TopicDraft,
    TopicSummary,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Manager, State};

pub struct AppState {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub write_lock: Mutex<()>,
    pub ai_key: Mutex<Option<String>>,
    pub window_normal_size: Mutex<Option<(u32, u32)>>,
    pub window_mode_name: Mutex<String>,
    pub window_center: Mutex<Option<(i32, i32)>>,
}

fn conn(state: &State<'_, AppState>) -> AppResult<rusqlite::Connection> {
    store::open_db(&state.db_path)
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub app_version: String,
    pub data_dir: String,
    pub db_path: String,
}

fn window_error(e: tauri::Error) -> AppError {
    AppError::new("WINDOW_ERROR", format!("窗口尺寸调整失败：{e}"))
}

fn set_outer_size(window: &tauri::WebviewWindow, width: f64, height: f64) -> AppResult<()> {
    let scale = window.scale_factor().map_err(window_error)?;
    let inner = window
        .inner_size()
        .map_err(window_error)?
        .to_logical::<f64>(scale);
    let outer = window
        .outer_size()
        .map_err(window_error)?
        .to_logical::<f64>(scale);
    window
        .set_size(tauri::LogicalSize::new(
            width - (outer.width - inner.width),
            height - (outer.height - inner.height),
        ))
        .map_err(window_error)?;
    Ok(())
}

#[tauri::command]
fn window_mode(
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    mode: String,
) -> AppResult<()> {
    let (width, height, min_width, min_height) = match mode.as_str() {
        "identity" => (480.0, 260.0, 420.0, 220.0),
        "chooser" => (640.0, 520.0, 540.0, 420.0),
        "main" => (1180.0, 820.0, 960.0, 680.0),
        _ => return Err(AppError::new("WINDOW_MODE_INVALID", "未知的窗口模式")),
    };
    let mut current = state
        .window_mode_name
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "窗口状态不可用"))?;
    if current.as_str() == mode {
        return Ok(());
    }
    if current.as_str() == "main" && mode != "main" {
        let size = window.inner_size().map_err(window_error)?;
        *state
            .window_normal_size
            .lock()
            .map_err(|_| AppError::new("LOCK_ERROR", "窗口状态不可用"))? =
            Some((size.width, size.height));
    }
    if mode == "main" {
        window.set_resizable(true).map_err(window_error)?;
        window
            .set_min_size(Some(tauri::LogicalSize::new(min_width, min_height)))
            .map_err(window_error)?;
        let size = *state
            .window_normal_size
            .lock()
            .map_err(|_| AppError::new("LOCK_ERROR", "窗口状态不可用"))?;
        if let Some((w, h)) = size {
            window
                .set_size(tauri::PhysicalSize::new(w, h))
                .map_err(window_error)?;
        } else {
            set_outer_size(&window, width, height)?;
        }
    } else {
        window
            .set_min_size(Some(tauri::LogicalSize::new(min_width, min_height)))
            .map_err(window_error)?;
        window.set_resizable(false).map_err(window_error)?;
        set_outer_size(&window, width, height)?;
    }
    *current = mode;
    Ok(())
}

/// Recenter the window after a mode resize has been applied.
///
/// We cannot rely on NSWindow.center(): on macOS it deliberately places the
/// window slightly above the screen's center. The borderless splash, by
/// contrast, is centered in the window manager itself. Remember that anchor
/// once and reuse it for every mode so the identity page and main window stay
/// visually centered in exactly the same way.
#[tauri::command]
fn window_recenter(window: tauri::WebviewWindow, state: State<'_, AppState>) -> AppResult<()> {
    let center = *state
        .window_center
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "窗口状态不可用"))?;
    let Some((cx, cy)) = center else {
        return Ok(());
    };
    let size = window.outer_size().map_err(window_error)?;
    window
        .set_position(tauri::PhysicalPosition::new(
            cx - size.width as i32 / 2,
            cy - size.height as i32 / 2,
        ))
        .map_err(window_error)?;
    Ok(())
}

#[tauri::command]
fn window_chrome(window: tauri::WebviewWindow, state: State<'_, AppState>) -> AppResult<()> {
    // Capture the splash window's center before the titlebar changes its frame.
    let position = window.outer_position().map_err(window_error)?;
    let size = window.outer_size().map_err(window_error)?;
    *state
        .window_center
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "窗口状态不可用"))? = Some((
        position.x + size.width as i32 / 2,
        position.y + size.height as i32 / 2,
    ));
    // Linux starts decorated via tauri.linux.conf.json. Switching decorations on
    // Wayland after the window is mapped is unreliable (the titlebar can appear
    // without dragging working), so only do the splash-to-window transition here
    // on the platforms where it is reliable.
    #[cfg(not(target_os = "linux"))]
    window.set_decorations(true).map_err(window_error)?;
    set_outer_size(&window, 480.0, 260.0)?;
    Ok(())
}

#[tauri::command]
fn app_info(state: State<'_, AppState>) -> AppResult<AppInfo> {
    Ok(AppInfo {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        data_dir: state.data_dir.to_string_lossy().to_string(),
        db_path: state.db_path.to_string_lossy().to_string(),
    })
}

#[tauri::command]
fn rubric_default(state: State<'_, AppState>) -> AppResult<RubricInfo> {
    let c = conn(&state)?;
    store::get_rubric_info(&c, None)
}

#[tauri::command]
fn topic_list(state: State<'_, AppState>) -> AppResult<Vec<TopicSummary>> {
    let c = conn(&state)?;
    store::list_topics(&c)
}

#[tauri::command(rename_all = "snake_case")]
fn topic_create(
    state: State<'_, AppState>,
    content: TopicContent,
    note: String,
) -> AppResult<TopicDetail> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    store::create_topic(&c, &content, &note)
}

#[tauri::command(rename_all = "snake_case")]
fn topic_detail(state: State<'_, AppState>, topic_id: String) -> AppResult<TopicDetail> {
    let c = conn(&state)?;
    store::get_topic_detail(&c, &topic_id)
}

#[tauri::command(rename_all = "snake_case")]
fn topic_version_create(
    state: State<'_, AppState>,
    topic_id: String,
    content: TopicContent,
    note: String,
) -> AppResult<TopicDetail> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    store::create_topic_version(&c, &topic_id, &content, &note)
}

#[tauri::command(rename_all = "snake_case")]
fn draft_get(state: State<'_, AppState>, draft_key: String) -> AppResult<Option<TopicDraft>> {
    let c = conn(&state)?;
    store::get_draft(&c, &draft_key)
}

#[tauri::command(rename_all = "snake_case")]
fn draft_save(
    state: State<'_, AppState>,
    draft_key: String,
    base_version_id: Option<String>,
    content: TopicContent,
) -> AppResult<TopicDraft> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    store::save_draft(&c, &draft_key, base_version_id.as_deref(), &content)
}

#[tauri::command(rename_all = "snake_case")]
fn draft_delete(state: State<'_, AppState>, draft_key: String) -> AppResult<()> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    store::delete_draft(&c, &draft_key)
}

#[tauri::command(rename_all = "snake_case")]
fn gate_submit(
    state: State<'_, AppState>,
    version_id: String,
    gates: GateMap,
) -> AppResult<GateSubmitResult> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    store::submit_gate(&c, &version_id, &gates)
}

#[tauri::command(rename_all = "snake_case")]
fn assessment_submit(
    state: State<'_, AppState>,
    assessment_id: String,
    scores: ScoreMap,
) -> AppResult<AssessmentRecord> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    store::submit_self_assessment(&c, &assessment_id, &scores)
}

#[tauri::command(rename_all = "snake_case")]
fn audit_list(state: State<'_, AppState>, limit: Option<usize>) -> AppResult<Vec<AuditRecord>> {
    let c = conn(&state)?;
    store::list_audit_events(&c, limit.unwrap_or(100).min(1000))
}

#[tauri::command]
fn audit_verify(state: State<'_, AppState>) -> AppResult<VerifyReport> {
    let c = conn(&state)?;
    store::verify_audit(&c)
}

#[tauri::command(rename_all = "snake_case")]
fn review_round_list(
    state: State<'_, AppState>,
    topic_id: String,
) -> AppResult<Vec<ReviewRoundRecord>> {
    let c = conn(&state)?;
    review::list_review_rounds(&c, &topic_id)
}

#[tauri::command(rename_all = "snake_case")]
fn review_round_create(
    state: State<'_, AppState>,
    version_id: String,
    reviewer_codes: Vec<String>,
) -> AppResult<ReviewRoundRecord> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    review::create_review_round(&c, &version_id, &reviewer_codes)
}

#[tauri::command(rename_all = "snake_case")]
fn review_pack_export(
    state: State<'_, AppState>,
    round_id: String,
    reviewer_code: String,
) -> AppResult<String> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    let exports = state.data_dir.join("exports");
    review::export_review_pack(&c, &exports, &round_id, &reviewer_code)
}

#[tauri::command(rename_all = "snake_case")]
fn review_import_result(
    state: State<'_, AppState>,
    content: String,
) -> AppResult<ReviewImportResult> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    review::import_review_result(&c, &content)
}

#[tauri::command(rename_all = "snake_case")]
fn review_round_close(
    state: State<'_, AppState>,
    round_id: String,
    reason: String,
) -> AppResult<ReviewRoundRecord> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    review::close_review_round(&c, &round_id, &reason)
}

#[tauri::command(rename_all = "snake_case")]
fn review_submission_list(
    state: State<'_, AppState>,
    round_id: String,
) -> AppResult<Vec<serde_json::Value>> {
    let c = conn(&state)?;
    review::list_review_submissions(&c, &round_id)
}

#[tauri::command(rename_all = "snake_case")]
fn review_result_check(
    pack_content: String,
    gate: GateMap,
    scores: ScoreMap,
    stopped_early: bool,
) -> AppResult<Option<Computed>> {
    review::check_scores_against_pack(&pack_content, &gate, &scores, stopped_early)
}

#[tauri::command(rename_all = "snake_case")]
fn reviewer_draft_get(
    state: State<'_, AppState>,
    pack_id: String,
    payload_sha256: String,
) -> AppResult<Option<reviewer_draft::ReviewerDraft>> {
    reviewer_draft::load_reviewer_draft(
        &state.data_dir.join("reviewer-drafts"),
        &pack_id,
        &payload_sha256,
    )
}

#[tauri::command(rename_all = "snake_case")]
fn reviewer_draft_save(
    state: State<'_, AppState>,
    pack_id: String,
    payload_sha256: String,
    values: Value,
) -> AppResult<reviewer_draft::ReviewerDraft> {
    reviewer_draft::save_reviewer_draft(
        &state.data_dir.join("reviewer-drafts"),
        &pack_id,
        &payload_sha256,
        &values,
    )
}

#[tauri::command(rename_all = "snake_case")]
fn reviewer_draft_delete(
    state: State<'_, AppState>,
    pack_id: String,
    payload_sha256: String,
) -> AppResult<()> {
    reviewer_draft::delete_reviewer_draft(
        &state.data_dir.join("reviewer-drafts"),
        &pack_id,
        &payload_sha256,
    )
}

#[tauri::command(rename_all = "snake_case")]
fn review_result_save(state: State<'_, AppState>, content: String) -> AppResult<String> {
    let value: serde_json::Value = serde_json::from_str(&content)?;
    if value.get("schema_version").and_then(|v| v.as_str()) != Some("reviewresult-1") {
        return Err(AppError::new(
            "REVIEW_RESULT_INVALID",
            "结果文件版本不是 reviewresult-1",
        ));
    }
    let code = value
        .get("reviewer_code")
        .and_then(|v| v.as_str())
        .unwrap_or("reviewer");
    let safe_code: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let safe_code = if safe_code.is_empty() {
        "reviewer".to_string()
    } else {
        safe_code
    };
    let pack_id = value.get("pack_id").and_then(|v| v.as_str()).unwrap_or("");
    let short: String = pack_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let dir = state.data_dir.join("exports");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("reviewresult_{safe_code}_{short}.json"));
    std::fs::write(&path, content)?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command(rename_all = "snake_case")]
fn owner_response_list(
    state: State<'_, AppState>,
    round_id: String,
) -> AppResult<Vec<review::OwnerResponseRecord>> {
    let c = conn(&state)?;
    review::list_owner_responses(&c, &round_id)
}

#[tauri::command(rename_all = "snake_case")]
fn owner_response_add(
    state: State<'_, AppState>,
    round_id: String,
    submission_id: String,
    issue_code: String,
    disposition: String,
    response: String,
) -> AppResult<review::OwnerResponseRecord> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    review::add_owner_response(
        &c,
        &round_id,
        &submission_id,
        &issue_code,
        &disposition,
        &response,
    )
}

#[tauri::command(rename_all = "snake_case")]
fn decision_record(
    state: State<'_, AppState>,
    topic_version_id: String,
    round_id: Option<String>,
    decision: String,
    rationale: String,
) -> AppResult<review::DecisionRecord> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    review::record_decision(
        &c,
        &topic_version_id,
        round_id.as_deref(),
        &decision,
        &rationale,
    )
}

#[tauri::command(rename_all = "snake_case")]
fn decision_list(
    state: State<'_, AppState>,
    topic_id: String,
) -> AppResult<Vec<review::DecisionRecord>> {
    let c = conn(&state)?;
    review::list_decisions(&c, &topic_id)
}

#[tauri::command(rename_all = "snake_case")]
fn report_export(state: State<'_, AppState>, topic_id: String) -> AppResult<String> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    report::export_topic_report(&c, &state.data_dir.join("exports"), &topic_id)
}

#[tauri::command]
fn backup_export(state: State<'_, AppState>) -> AppResult<BackupInfo> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    screener_core::backup::create_backup(&c, &state.data_dir.join("backups"))
}

#[tauri::command(rename_all = "snake_case")]
fn backup_restore(state: State<'_, AppState>, path: String) -> AppResult<RestoreResult> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let mut c = conn(&state)?;
    screener_core::backup::restore_backup(&mut c, Path::new(&path), &state.data_dir.join("backups"))
}

#[tauri::command(rename_all = "snake_case")]
fn backup_restore_bytes(
    state: State<'_, AppState>,
    bytes: Vec<u8>,
    name: Option<String>,
) -> AppResult<RestoreResult> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    if bytes.len() < 512 {
        return Err(AppError::new(
            "BACKUP_INVALID",
            "备份文件太小，不像一个 SQLite 数据库",
        ));
    }
    let dir = state.data_dir.join("backups");
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!("restore_upload_{stamp}.sqlite"));
    std::fs::write(&tmp, &bytes)?;
    let mut c = conn(&state)?;
    let result = screener_core::backup::restore_backup(&mut c, &tmp, &dir);
    let _ = std::fs::remove_file(&tmp);
    let mut result = result?;
    if let Some(name) = name {
        result.restored_from = name;
    }
    Ok(result)
}

#[tauri::command]
fn backup_list(state: State<'_, AppState>) -> AppResult<Vec<BackupListItem>> {
    let c = conn(&state)?;
    screener_core::backup::list_backups(&c, &state.data_dir.join("backups"))
}

#[tauri::command(rename_all = "snake_case")]
fn backup_restore_saved(state: State<'_, AppState>, id: String) -> AppResult<RestoreResult> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let mut c = conn(&state)?;
    screener_core::backup::restore_backup_by_id(&mut c, &state.data_dir.join("backups"), &id)
}

#[tauri::command(rename_all = "snake_case")]
fn report_read(state: State<'_, AppState>, path: String) -> AppResult<String> {
    let file = Path::new(&path);
    let root = std::fs::canonicalize(&state.data_dir)?;
    let file = std::fs::canonicalize(file)?;
    if !file.starts_with(&root) {
        return Err(AppError::new("FILE_OUTSIDE_DATA", "只能读取程序自己的文件"));
    }
    Ok(std::fs::read_to_string(file)?)
}

#[tauri::command(rename_all = "snake_case")]
fn file_save_copy(
    state: State<'_, AppState>,
    source: String,
    destination: String,
) -> AppResult<()> {
    let root = std::fs::canonicalize(&state.data_dir)?;
    let source = std::fs::canonicalize(Path::new(&source))?;
    if !source.starts_with(&root) {
        return Err(AppError::new("FILE_OUTSIDE_DATA", "只能另存程序自己的文件"));
    }
    std::fs::copy(&source, Path::new(&destination))?;
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
fn backup_restore_file(state: State<'_, AppState>, file_name: String) -> AppResult<RestoreResult> {
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let mut c = conn(&state)?;
    screener_core::backup::restore_backup_file(&mut c, &state.data_dir.join("backups"), &file_name)
}

fn read_ai_status(state: &State<'_, AppState>) -> AppResult<ai_core::AiStatus> {
    let unlocked = state
        .ai_key
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "AI 密钥状态不可用"))?
        .is_some();
    ai_core::status(&state.data_dir.join("ai"), unlocked)
}

#[tauri::command]
fn ai_status(state: State<'_, AppState>) -> AppResult<ai_core::AiStatus> {
    read_ai_status(&state)
}

#[tauri::command(rename_all = "snake_case")]
fn ai_settings_save(
    state: State<'_, AppState>,
    base_url: String,
    model: String,
    enabled: bool,
) -> AppResult<ai_core::AiStatus> {
    let base_url = base_url.trim().trim_end_matches('/');
    let model = model.trim();
    if enabled && (base_url.is_empty() || model.is_empty()) {
        return Err(AppError::new(
            "AI_CONFIG_INVALID",
            "启用 AI 前要填写接口地址和模型",
        ));
    }
    ai_core::save_settings(
        &state.data_dir.join("ai"),
        &ai_core::AiSettings {
            base_url: base_url.to_string(),
            model: model.to_string(),
            enabled,
        },
    )?;
    read_ai_status(&state)
}

#[tauri::command(rename_all = "snake_case")]
fn ai_key_store(state: State<'_, AppState>, api_key: String) -> AppResult<ai_core::AiStatus> {
    ai_core::store_credential(&state.data_dir.join("ai"), &api_key)?;
    *state
        .ai_key
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "AI 密钥状态不可用"))? =
        Some(api_key.trim().to_string());
    read_ai_status(&state)
}

#[tauri::command]
fn ai_delete_key(state: State<'_, AppState>) -> AppResult<ai_core::AiStatus> {
    ai_core::delete_credential(&state.data_dir.join("ai"))?;
    *state
        .ai_key
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "AI 密钥状态不可用"))? = None;
    read_ai_status(&state)
}

#[tauri::command]
async fn ai_test(state: State<'_, AppState>) -> AppResult<String> {
    let settings = ai_core::load_settings(&state.data_dir.join("ai"))?;
    if settings.base_url.trim().is_empty() || settings.model.trim().is_empty() {
        return Err(AppError::new("AI_CONFIG_INVALID", "请先填写接口地址和模型"));
    }
    let key = state
        .ai_key
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "AI 密钥状态不可用"))?
        .clone()
        .ok_or_else(|| AppError::new("AI_KEY_LOCKED", "请先解锁 API Key"))?;
    let body = json!({
        "model": settings.model,
        "messages": [{"role": "user", "content": "请只回复：连接成功"}],
        "max_tokens": 16,
        "temperature": 0
    });
    let response =
        ai_core::post_chat(&ai_core::chat_endpoint(&settings.base_url), &key, &body).await?;
    ai_core::extract_chat_text(&response)
}

fn log_ai_failure(
    state: &State<'_, AppState>,
    version_id: &str,
    settings: &ai_core::AiSettings,
    prompt_text: &str,
    input: &Value,
    error: &AppError,
) {
    if let Ok(_guard) = state.write_lock.lock() {
        if let Ok(c) = conn(state) {
            let _ = ai_core::record_run(
                &c,
                version_id,
                "pico_draft",
                &settings.model,
                ai_core::PICO_PROMPT_TEMPLATE,
                prompt_text,
                input,
                &json!({"error": error.message}),
                "error",
            );
        }
    }
}

#[tauri::command(rename_all = "snake_case")]
async fn ai_pico_draft(state: State<'_, AppState>, topic_id: String) -> AppResult<Value> {
    let settings = ai_core::load_settings(&state.data_dir.join("ai"))?;
    if !settings.enabled {
        return Err(AppError::new(
            "AI_DISABLED",
            "请先在“AI 设置”里配置模型和 API Key",
        ));
    }
    if settings.base_url.trim().is_empty() || settings.model.trim().is_empty() {
        return Err(AppError::new("AI_CONFIG_INVALID", "请先填写接口地址和模型"));
    }
    let key = state
        .ai_key
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "AI 密钥状态不可用"))?
        .clone()
        .ok_or_else(|| AppError::new("AI_KEY_LOCKED", "请先解锁 API Key"))?;

    let (version_id, content) = {
        let c = conn(&state)?;
        let detail = store::get_topic_detail(&c, &topic_id)?;
        let version_id = detail
            .topic
            .current_version_id
            .clone()
            .ok_or_else(|| AppError::new("VERSION_NOT_FOUND", "当前版本不存在"))?;
        let version = detail
            .versions
            .into_iter()
            .find(|v| v.id == version_id)
            .ok_or_else(|| AppError::new("VERSION_NOT_FOUND", "当前版本不存在"))?;
        (version_id, version.content)
    };
    let input = ai_core::pico_input(&content);
    let body = ai_core::pico_request_body(&settings.model, &input);
    let (system, user) = ai_core::pico_messages(&input);
    let prompt_text = format!("{system}\n{user}");

    let response =
        match ai_core::post_chat(&ai_core::chat_endpoint(&settings.base_url), &key, &body).await {
            Ok(r) => r,
            Err(e) => {
                log_ai_failure(&state, &version_id, &settings, &prompt_text, &input, &e);
                return Err(e);
            }
        };
    let draft = match ai_core::extract_chat_text(&response)
        .and_then(|text| ai_core::parse_pico_reply(&text))
    {
        Ok(d) => d,
        Err(e) => {
            log_ai_failure(&state, &version_id, &settings, &prompt_text, &input, &e);
            return Err(e);
        }
    };
    let _guard = state
        .write_lock
        .lock()
        .map_err(|_| AppError::new("LOCK_ERROR", "写锁不可用"))?;
    let c = conn(&state)?;
    let run_id = ai_core::record_run(
        &c,
        &version_id,
        "pico_draft",
        &settings.model,
        ai_core::PICO_PROMPT_TEMPLATE,
        &prompt_text,
        &input,
        &draft,
        "success",
    )?;
    Ok(json!({"run_id": run_id, "topic_version_id": version_id, "draft": draft}))
}

#[tauri::command]
fn review_pack_local_list(state: State<'_, AppState>) -> AppResult<Vec<Value>> {
    let exports = state.data_dir.join("exports");
    let mut items: Vec<(std::time::SystemTime, Value)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&exports) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let file_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            if !file_name.starts_with("reviewpack_") {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(pack) = serde_json::from_str::<Value>(&content) else {
                continue;
            };
            let payload = &pack["payload"];
            let topic_code = payload["topic_code"].as_str().unwrap_or("候选题");
            let title = payload["candidate"]["title"].as_str().unwrap_or("");
            let reviewer = payload["reviewer_code"].as_str().unwrap_or("");
            let round = payload["round_no"].as_u64().unwrap_or(0);
            let label = format!("{topic_code} · {title} · 评审人 {reviewer} · 第 {round} 轮");
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            items.push((
                modified,
                json!({"file_name": file_name, "label": label, "content": content}),
            ));
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0));
    items.truncate(20);
    Ok(items.into_iter().map(|(_, v)| v).collect())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let env_data = std::env::var_os("SCREENER_DATA_DIR")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
            let appimage = std::env::var_os("APPIMAGE")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
            #[cfg(target_os = "linux")]
            if let Some(image) = appimage.as_deref() {
                if let Err(err) = linux_desktop::integrate_appimage(image) {
                    eprintln!("Linux desktop integration skipped: {err}");
                }
            }
            let executable = std::env::current_exe().ok();
            let app_data = app.path().app_data_dir().ok();
            let data_dir = portable::resolve_data_dir(
                env_data.as_deref(),
                executable.as_deref(),
                appimage.as_deref(),
                app_data.as_deref(),
            )
            .ok_or_else(|| AppError::new("DATA_DIR_ERROR", "无法定位应用数据目录"))?;
            std::fs::create_dir_all(&data_dir)?;
            for sub in ["attachments", "backups", "exports"] {
                std::fs::create_dir_all(data_dir.join(sub))?;
            }
            let db_path = data_dir.join("app.sqlite");
            let c = store::open_db(&db_path)?;
            if let Err(e) =
                screener_core::backup::ensure_daily_backup(&c, &data_dir.join("backups"))
            {
                eprintln!("daily backup skipped: {}", e.message);
            }
            drop(c);
            let initial_ai_key = ai_core::unlock_credential(&data_dir.join("ai")).ok();
            app.manage(AppState {
                data_dir,
                db_path,
                write_lock: Mutex::new(()),
                ai_key: Mutex::new(initial_ai_key),
                window_normal_size: Mutex::new(None),
                window_mode_name: Mutex::new("identity".to_string()),
                window_center: Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            window_mode,
            window_chrome,
            window_recenter,
            rubric_default,
            topic_list,
            topic_create,
            topic_detail,
            topic_version_create,
            draft_get,
            draft_save,
            draft_delete,
            gate_submit,
            assessment_submit,
            audit_list,
            audit_verify,
            review_round_list,
            review_round_create,
            review_pack_export,
            reviewer_draft_get,
            reviewer_draft_save,
            reviewer_draft_delete,
            review_pack_local_list,
            review_import_result,
            review_round_close,
            review_submission_list,
            review_result_check,
            review_result_save,
            owner_response_list,
            owner_response_add,
            decision_record,
            decision_list,
            report_export,
            backup_export,
            backup_restore,
            backup_restore_bytes,
            backup_list,
            backup_restore_saved,
            backup_restore_file,
            report_read,
            file_save_copy,
            ai_status,
            ai_settings_save,
            ai_key_store,
            ai_delete_key,
            ai_test,
            ai_pico_draft,
        ])
        .run(tauri::generate_context!())
        .expect("error while running structured topic screener");
}
