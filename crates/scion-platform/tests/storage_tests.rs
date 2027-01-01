//! Tests for the typed key-value storage helper.

use std::time::{SystemTime, UNIX_EPOCH};

use scion_platform::storage;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("scion_kv_{tag}_{nanos}"));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn kv_roundtrips_typed_values_and_removes() {
    let dir = temp_dir("roundtrip");
    let kv = storage::kv_at(&dir);

    assert!(!kv.contains("token").unwrap());
    assert_eq!(kv.get::<String>("token").unwrap(), None);

    kv.set("token", &"abc123".to_string()).unwrap();
    kv.set("count", &42i32).unwrap();
    kv.set("tags", &vec!["a".to_string(), "b".to_string()]).unwrap();

    assert!(kv.contains("token").unwrap());
    assert_eq!(kv.get::<String>("token").unwrap(), Some("abc123".to_string()));
    assert_eq!(kv.get::<i32>("count").unwrap(), Some(42));
    assert_eq!(
        kv.get::<Vec<String>>("tags").unwrap(),
        Some(vec!["a".to_string(), "b".to_string()])
    );

    // Persisted across store handles (same backing file).
    let reopened = storage::kv_at(&dir);
    assert_eq!(reopened.get::<i32>("count").unwrap(), Some(42));

    kv.remove("token").unwrap();
    assert!(!kv.contains("token").unwrap());
    assert_eq!(kv.get::<String>("token").unwrap(), None);
    // Removing a missing key is a no-op.
    kv.remove("nope").unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}
