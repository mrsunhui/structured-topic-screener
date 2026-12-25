use screener_core::ai::*;
use serde_json::json;

#[test]
fn credential_is_encrypted_and_unlocked_by_local_key() {
    let dir = tempfile::tempdir().unwrap();
    let ai_dir = dir.path().join("ai");
    save_settings(
        &ai_dir,
        &AiSettings {
            base_url: "https://api.example.test/".into(),
            model: "test-model".into(),
            enabled: true,
        },
    )
    .unwrap();
    let loaded = load_settings(&ai_dir).unwrap();
    assert_eq!(loaded.base_url, "https://api.example.test");
    assert_eq!(loaded.model, "test-model");
    assert!(loaded.enabled);

    store_credential(&ai_dir, "sk-secret-123456789").unwrap();
    assert!(has_credential(&ai_dir));
    let raw = std::fs::read_to_string(ai_dir.join("credential.json")).unwrap();
    assert!(!raw.contains("sk-secret-123456789"));
    assert!(raw.contains("xchacha20poly1305"));
    assert!(ai_dir.join("vault.key").is_file());
    assert_eq!(unlock_credential(&ai_dir).unwrap(), "sk-secret-123456789");

    delete_credential(&ai_dir).unwrap();
    assert!(!has_credential(&ai_dir));
    assert!(!ai_dir.join("vault.key").exists());
}

#[test]
fn pico_reply_accepts_code_fences_and_drops_unknown_fields() {
    let text = "```json\n{\"population\":\"患者\",\"intervention\":\"\",\"comparison\":\"常规\",\"outcome\":\"遗漏率\",\"time\":\"术后\",\"extra\":\"x\"}\n```";
    let out = parse_pico_reply(text).unwrap();
    assert_eq!(out["population"], "患者");
    assert_eq!(out["outcome"], "遗漏率");
    assert!(out.get("extra").is_none());
    assert_eq!(out.as_object().unwrap().len(), 5);
    assert_eq!(
        chat_endpoint("https://api.example.test/v1/"),
        "https://api.example.test/v1/chat/completions"
    );
    assert_eq!(
        chat_endpoint("https://api.example.test/chat/completions"),
        "https://api.example.test/chat/completions"
    );
}

#[test]
fn pico_input_does_not_forward_scores_or_reviews() {
    let content =
        json!({"title":"标题","question":"问题","computed":{"total_100":100},"owner_scores":{}});
    let input = pico_input(&content);
    assert_eq!(input["title"], "标题");
    assert!(input.get("computed").is_none());
    assert!(input.get("owner_scores").is_none());
}
