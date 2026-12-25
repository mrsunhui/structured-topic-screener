use screener_core::reviewer_draft::{
    delete_reviewer_draft, load_reviewer_draft, save_reviewer_draft,
};
use serde_json::json;

#[test]
fn reviewer_draft_round_trips_and_is_bound_to_the_pack_hash() {
    let dir = tempfile::tempdir().unwrap();
    let drafts = dir.path().join("reviewer-drafts");
    let values = json!({"gate": {"G1": {"value": "pass", "note": ""}}, "comments": "先写到这里"});
    let saved = save_reviewer_draft(&drafts, "pack-1", "payload-a", &values).unwrap();
    assert_eq!(saved.updated_at.len() > 0, true);
    let got = load_reviewer_draft(&drafts, "pack-1", "payload-a")
        .unwrap()
        .unwrap();
    assert_eq!(got.values["comments"], "先写到这里");
    assert_eq!(got.schema_version, "reviewdraft-1");

    assert!(load_reviewer_draft(&drafts, "pack-1", "payload-b")
        .unwrap()
        .is_none());
    assert!(load_reviewer_draft(&drafts, "pack-2", "payload-a")
        .unwrap()
        .is_none());

    delete_reviewer_draft(&drafts, "pack-1", "payload-a").unwrap();
    assert!(load_reviewer_draft(&drafts, "pack-1", "payload-a")
        .unwrap()
        .is_none());
}

#[test]
fn saving_same_reviewer_pack_replaces_only_its_own_draft() {
    let dir = tempfile::tempdir().unwrap();
    let drafts = dir.path().join("reviewer-drafts");
    save_reviewer_draft(&drafts, "a", "hash-a", &json!({"n": 1})).unwrap();
    save_reviewer_draft(&drafts, "b", "hash-b", &json!({"n": 2})).unwrap();
    save_reviewer_draft(&drafts, "a", "hash-a", &json!({"n": 3})).unwrap();
    assert_eq!(
        load_reviewer_draft(&drafts, "a", "hash-a")
            .unwrap()
            .unwrap()
            .values["n"],
        3
    );
    assert_eq!(
        load_reviewer_draft(&drafts, "b", "hash-b")
            .unwrap()
            .unwrap()
            .values["n"],
        2
    );
    assert_eq!(std::fs::read_dir(&drafts).unwrap().count(), 2);
}
