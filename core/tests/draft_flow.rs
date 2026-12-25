use screener_core::store::{self, TopicContent, NEW_DRAFT_KEY};

#[test]
fn topic_draft_does_not_create_a_version_or_audit_event() {
    let conn = store::open_memory().unwrap();
    let detail = store::create_topic(
        &conn,
        &TopicContent {
            title: "草稿暂存测试".into(),
            ..Default::default()
        },
        "初稿",
    )
    .unwrap();
    let topic_id = detail.topic.id.clone();
    let version_id = detail.topic.current_version_id.clone().unwrap();
    let state_before = detail.topic.state.clone();
    let version_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM topic_versions WHERE topic_id = ?1",
            [&topic_id],
            |r| r.get(0),
        )
        .unwrap();
    let event_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM event_log", [], |r| r.get(0))
        .unwrap();

    let mut content: TopicContent =
        serde_json::from_value(detail.versions[0].content.clone()).unwrap();
    content.question = "先写到一半，明天继续".into();
    let saved = store::save_draft(&conn, &topic_id, Some(&version_id), &content).unwrap();
    assert_eq!(saved.topic_id.as_deref(), Some(topic_id.as_str()));
    assert_eq!(saved.base_version_id.as_deref(), Some(version_id.as_str()));
    assert_eq!(
        store::get_draft(&conn, &topic_id)
            .unwrap()
            .unwrap()
            .content
            .question,
        "先写到一半，明天继续"
    );

    let detail_after = store::get_topic_detail(&conn, &topic_id).unwrap();
    assert_eq!(detail_after.topic.state, state_before);
    assert_eq!(detail_after.versions.len(), version_count as usize);
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM topic_versions WHERE topic_id = ?1",
            [&topic_id],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        version_count
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM event_log", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        event_count
    );

    let mut edited = content;
    edited.title = "第二次暂存".into();
    store::save_draft(&conn, &topic_id, Some(&version_id), &edited).unwrap();
    let draft_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM topic_drafts WHERE draft_key = ?1",
            [&topic_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(draft_count, 1);
    assert_eq!(
        store::get_draft(&conn, &topic_id)
            .unwrap()
            .unwrap()
            .content
            .title,
        "第二次暂存"
    );

    store::delete_draft(&conn, &topic_id).unwrap();
    assert!(store::get_draft(&conn, &topic_id).unwrap().is_none());
}

#[test]
fn new_topic_draft_allows_an_empty_title_and_round_trips() {
    let conn = store::open_memory().unwrap();
    let content = TopicContent {
        question: "还没想好标题".into(),
        ..Default::default()
    };
    let saved = store::save_draft(&conn, NEW_DRAFT_KEY, None, &content).unwrap();
    assert!(saved.topic_id.is_none());
    assert!(saved.base_version_id.is_none());
    let got = store::get_draft(&conn, NEW_DRAFT_KEY).unwrap().unwrap();
    assert_eq!(got.content.title, "");
    assert_eq!(got.content.question, "还没想好标题");
    store::delete_draft(&conn, NEW_DRAFT_KEY).unwrap();
    assert!(store::get_draft(&conn, NEW_DRAFT_KEY).unwrap().is_none());
}
