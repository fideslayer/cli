use std::fs;

#[test]
fn a_failed_save_leaves_no_temp_file() {
    let dir = tempfile::tempdir().unwrap();
    // A folder at the target path makes the final rename fail.
    let target = dir.path().join("auth.json");
    fs::create_dir(&target).unwrap();
    assert!(fideslayer::store::save_json(&target, &serde_json::json!({}), 0o600).is_err());
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["auth.json"]);
}
