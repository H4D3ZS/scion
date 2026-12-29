//! The device store against a real directory.

use app_core::{CounterStore, Counters, StoreError};
use domain::Counter;
use infra_device::DeviceCounterStore;

#[test]
fn a_counter_is_there_after_a_restart_and_a_damaged_one_is_told_and_kept() {
    let directory =
        std::env::temp_dir().join(format!("__SCION_APP_NAME__-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let open = || DeviceCounterStore::open_in(&directory);

    assert_eq!(open().load(), Ok(Counter::default()));
    assert_eq!(Counters::new(open()).increment().map(Counter::taps), Ok(1));
    assert_eq!(open().load().map(Counter::taps), Ok(1));

    for file in std::fs::read_dir(&directory).unwrap().flatten() {
        std::fs::write(file.path(), "not what was saved").unwrap();
    }
    assert!(matches!(open().load(), Err(StoreError::Unreadable(_))));
    let kept = std::fs::read_dir(&directory)
        .unwrap()
        .flatten()
        .filter(|file| file.path().extension().is_some_and(|e| e == "corrupt"));
    assert_eq!(kept.count(), 1);
    // It is told once, and the counter works again.
    assert_eq!(Counters::new(open()).increment().map(Counter::taps), Ok(1));
    let _ = std::fs::remove_dir_all(&directory);
}
