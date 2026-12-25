//! Optional AI assistance: encrypted local API-key vault and PICO-draft prompts.
//! AI output is only a draft; this module never writes formal scoring fields.

use crate::error::{AppError, AppResult};
use crate::rubric::sha256_hex;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_BASE_URL: &str = "https://api.deepseek.com";
pub const DEFAULT_MODEL: &str = "deepseek-chat";
pub const PICO_PROMPT_TEMPLATE: &str = "pico-draft-v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub base_url: String,
    pub model: String,
    pub enabled: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            model: DEFAULT_MODEL.to_string(),
            enabled: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiStatus {
    pub base_url: String,
    pub model: String,
    pub enabled: bool,
    pub has_key: bool,
    pub unlocked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CredentialFile {
    schema_version: String,
    cipher: String,
    nonce_hex: String,
    ciphertext_hex: String,
}

fn settings_path(ai_dir: &Path) -> PathBuf {
    ai_dir.join("settings.json")
}

fn credential_path(ai_dir: &Path) -> PathBuf {
    ai_dir.join("credential.json")
}

fn vault_key_path(ai_dir: &Path) -> PathBuf {
    ai_dir.join("vault.key")
}

fn write_private(path: &Path, content: &str) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn load_settings(ai_dir: &Path) -> AppResult<AiSettings> {
    let path = settings_path(ai_dir);
    if !path.is_file() {
        return Ok(AiSettings::default());
    }
    let raw = fs::read_to_string(path)?;
    serde_json::from_str(&raw)
        .map_err(|e| AppError::new("AI_SETTINGS_INVALID", format!("AI 设置文件格式不对：{e}")))
}

pub fn save_settings(ai_dir: &Path, settings: &AiSettings) -> AppResult<()> {
    let clean = AiSettings {
        base_url: settings.base_url.trim().trim_end_matches('/').to_string(),
        model: settings.model.trim().to_string(),
        enabled: settings.enabled,
    };
    write_private(
        &settings_path(ai_dir),
        &serde_json::to_string_pretty(&clean)?,
    )
}

pub fn has_credential(ai_dir: &Path) -> bool {
    credential_path(ai_dir).is_file()
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

fn load_or_create_vault_key(ai_dir: &Path) -> AppResult<[u8; 32]> {
    let path = vault_key_path(ai_dir);
    if path.is_file() {
        let raw = fs::read_to_string(&path)?;
        let bytes = hex::decode(raw.trim())
            .map_err(|_| AppError::new("AI_CREDENTIAL_INVALID", "本机密钥文件损坏"))?;
        if bytes.len() != 32 {
            return Err(AppError::new("AI_CREDENTIAL_INVALID", "本机密钥文件损坏"));
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        return Ok(key);
    }
    let key = random_bytes::<32>();
    write_private(&path, &hex::encode(key))?;
    Ok(key)
}

fn load_vault_key(ai_dir: &Path) -> AppResult<[u8; 32]> {
    let path = vault_key_path(ai_dir);
    if !path.is_file() {
        return Err(AppError::new(
            "AI_KEY_UNLOCK_FAILED",
            "本机密钥文件丢失，请重新输入 API Key",
        ));
    }
    let raw = fs::read_to_string(&path)?;
    let bytes = hex::decode(raw.trim())
        .map_err(|_| AppError::new("AI_CREDENTIAL_INVALID", "本机密钥文件损坏"))?;
    if bytes.len() != 32 {
        return Err(AppError::new("AI_CREDENTIAL_INVALID", "本机密钥文件损坏"));
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&bytes);
    Ok(key)
}

pub fn store_credential(ai_dir: &Path, api_key: &str) -> AppResult<()> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err(AppError::new("AI_KEY_REQUIRED", "请输入 API Key"));
    }
    let key = load_or_create_vault_key(ai_dir)?;
    let nonce = random_bytes::<24>();
    let cipher = XChaCha20Poly1305::new_from_slice(&key)
        .map_err(|_| AppError::new("AI_KEY_ENCRYPT_FAILED", "密钥初始化失败"))?;
    let ciphertext = cipher
        .encrypt(XNonce::from_slice(&nonce), api_key.as_bytes())
        .map_err(|_| AppError::new("AI_KEY_ENCRYPT_FAILED", "API Key 加密失败"))?;
    let file = CredentialFile {
        schema_version: "ai-credential-2".to_string(),
        cipher: "xchacha20poly1305".to_string(),
        nonce_hex: hex::encode(nonce),
        ciphertext_hex: hex::encode(ciphertext),
    };
    write_private(
        &credential_path(ai_dir),
        &serde_json::to_string_pretty(&file)?,
    )
}

pub fn unlock_credential(ai_dir: &Path) -> AppResult<String> {
    let path = credential_path(ai_dir);
    if !path.is_file() {
        return Err(AppError::new("AI_KEY_NOT_FOUND", "还没有保存 API Key"));
    }
    let file: CredentialFile = serde_json::from_str(&fs::read_to_string(&path)?)
        .map_err(|e| AppError::new("AI_CREDENTIAL_INVALID", format!("密钥文件格式不对：{e}")))?;
    if file.schema_version != "ai-credential-2" {
        return Err(AppError::new(
            "AI_CREDENTIAL_INVALID",
            "旧版密钥文件，请重新输入 API Key",
        ));
    }
    let nonce = hex::decode(&file.nonce_hex)
        .map_err(|_| AppError::new("AI_CREDENTIAL_INVALID", "密钥文件损坏"))?;
    let ciphertext = hex::decode(&file.ciphertext_hex)
        .map_err(|_| AppError::new("AI_CREDENTIAL_INVALID", "密钥文件损坏"))?;
    if nonce.len() != 24 {
        return Err(AppError::new("AI_CREDENTIAL_INVALID", "密钥文件损坏"));
    }
    let key = load_vault_key(ai_dir)?;
    let cipher = XChaCha20Poly1305::new_from_slice(&key)
        .map_err(|_| AppError::new("AI_KEY_UNLOCK_FAILED", "本机密钥无法解开这个文件"))?;
    let plaintext = cipher
        .decrypt(XNonce::from_slice(&nonce), ciphertext.as_ref())
        .map_err(|_| {
            AppError::new(
                "AI_KEY_UNLOCK_FAILED",
                "本机密钥无法解开这个文件，请重新输入 API Key",
            )
        })?;
    String::from_utf8(plaintext).map_err(|_| AppError::new("AI_CREDENTIAL_INVALID", "密钥文件损坏"))
}

pub fn delete_credential(ai_dir: &Path) -> AppResult<()> {
    for path in [credential_path(ai_dir), vault_key_path(ai_dir)] {
        if path.is_file() {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

pub fn status(ai_dir: &Path, unlocked: bool) -> AppResult<AiStatus> {
    let settings = load_settings(ai_dir)?;
    Ok(AiStatus {
        base_url: settings.base_url,
        model: settings.model,
        enabled: settings.enabled,
        has_key: has_credential(ai_dir),
        unlocked,
    })
}

pub fn chat_endpoint(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    }
}

pub fn pico_input(content: &Value) -> Value {
    let fields = [
        "title",
        "question",
        "phenomenon",
        "pico",
        "evidence_notes",
        "outcome_def",
        "sample_basis",
        "ethics_path",
        "journal_target",
        "notes",
    ];
    let mut out = serde_json::Map::new();
    for key in fields {
        if let Some(value) = content.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    Value::Object(out)
}

pub fn pico_messages(input: &Value) -> (String, String) {
    let system = "你是护理研究选题的辅助工具，只给出草稿，不替用户做决定。根据候选题材料提炼 PICO 五要素初稿。只返回一个 JSON 对象，不要 Markdown 代码块或额外解释。字段必须是 population、intervention、comparison、outcome、time，每个值是简洁中文短语。信息不足时该字段用空字符串；不要编造文献、样本量或研究结论。".to_string();
    let user = format!(
        "以下是候选题材料（JSON）：\n{}\n\n请只返回 PICO 五要素的 JSON 草稿。",
        serde_json::to_string_pretty(input).unwrap_or_else(|_| "{}".to_string())
    );
    (system, user)
}

pub fn pico_request_body(model: &str, input: &Value) -> Value {
    let (system, user) = pico_messages(input);
    json!({
        "model": model,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user}
        ],
        "temperature": 0.2,
        "stream": false
    })
}

pub fn extract_chat_text(response: &Value) -> AppResult<String> {
    response
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .map(|s| s.to_string())
        .ok_or_else(|| AppError::new("AI_RESPONSE_INVALID", "AI 返回中没有可用的文本"))
}

pub fn parse_pico_reply(text: &str) -> AppResult<Value> {
    let trimmed = text.trim();
    let candidate = if trimmed.starts_with("```") {
        trimmed
            .split_once('\n')
            .map(|(_, rest)| rest.trim())
            .unwrap_or(trimmed)
            .trim_end_matches("```")
            .trim()
    } else {
        trimmed
    };
    let value: Value = match serde_json::from_str(candidate) {
        Ok(v) => v,
        Err(_) => {
            let start = candidate
                .find('{')
                .ok_or_else(|| AppError::new("AI_RESPONSE_INVALID", "AI 没有返回可解析的 JSON"))?;
            let end = candidate
                .rfind('}')
                .ok_or_else(|| AppError::new("AI_RESPONSE_INVALID", "AI 没有返回可解析的 JSON"))?;
            serde_json::from_str(&candidate[start..=end])
                .map_err(|_| AppError::new("AI_RESPONSE_INVALID", "AI 返回的 JSON 解析失败"))?
        }
    };
    let obj = value.get("pico").unwrap_or(&value);
    let get = |key: &str| {
        obj.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    Ok(json!({
        "population": get("population"),
        "intervention": get("intervention"),
        "comparison": get("comparison"),
        "outcome": get("outcome"),
        "time": get("time")
    }))
}

pub async fn post_chat(endpoint: &str, api_key: &str, body: &Value) -> AppResult<Value> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| AppError::new("AI_NETWORK_ERROR", format!("无法创建请求：{e}")))?;
    let response = client
        .post(endpoint)
        .header("Authorization", format!("Bearer {api_key}"))
        .json(body)
        .send()
        .await
        .map_err(|e| AppError::new("AI_NETWORK_ERROR", format!("请求失败：{e}")))?;
    let http_status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !http_status.is_success() {
        let snippet: String = text.chars().take(400).collect();
        return Err(AppError::new(
            "AI_HTTP_ERROR",
            format!("AI 接口返回 HTTP {}：{}", http_status.as_u16(), snippet),
        ));
    }
    serde_json::from_str(&text).map_err(|e| {
        AppError::new(
            "AI_RESPONSE_INVALID",
            format!("AI 接口返回的不是 JSON：{e}"),
        )
    })
}

pub fn record_run(
    conn: &rusqlite::Connection,
    topic_version_id: &str,
    task: &str,
    model: &str,
    prompt_template: &str,
    prompt_text: &str,
    input: &Value,
    output: &Value,
    status: &str,
) -> AppResult<String> {
    let id = uuid::Uuid::new_v4().to_string();
    let prompt_hash = sha256_hex(prompt_text.as_bytes());
    let input_hash = sha256_hex(serde_json::to_string(input)?.as_bytes());
    let now = crate::store::now_iso();
    conn.execute(
        "INSERT INTO ai_runs(id, topic_version_id, task, provider, model, prompt_template, prompt_sha256, input_sha256, output_json, status, created_at)
         VALUES(?1, ?2, ?3, 'openai-compatible', ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        rusqlite::params![id, topic_version_id, task, model, prompt_template, prompt_hash, input_hash, serde_json::to_string(output)?, status, now],
    )?;
    crate::store::append_event(
        conn,
        "owner",
        "AI_RUN",
        "ai_run",
        &id,
        &json!({"task": task, "model": model, "status": status, "topic_version_id": topic_version_id}),
    )?;
    Ok(id)
}
