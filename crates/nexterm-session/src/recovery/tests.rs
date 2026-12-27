use super::*;
use tempfile::tempdir;

#[test]
fn active_instance_is_ignored_and_interrupted_publications_are_not_replayed() {
    let root = tempdir().unwrap();
    let a = Journal::open(root.path()).unwrap();
    let b = Journal::open(root.path()).unwrap();
    a.begin().unwrap();
    a.begin().unwrap();
    a.end();
    // The first of two confirmations cannot clear both.
    assert_eq!(a.state.lock().unwrap().marker.flag, WRITING);
    let c = Journal::open(root.path()).unwrap();
    assert_eq!(c.history(), History::default());
    c.stop().unwrap();
    drop(c);
    drop(a); // Lost acknowledgement
    drop(b); // Ordinary interruption
    let next = Journal::open(root.path()).unwrap();
    let h = next.history();
    assert_eq!((h.crashes, h.unconfirmed), (2, 1));
    for file in next.previous.lock().unwrap().iter() {
        assert_eq!(file.file.metadata().unwrap().len(), 1);
    }
    drop(next); // dismissing the dialog is not an acknowledgement
    let another = Journal::open(root.path()).unwrap();
    assert_eq!(another.history().crashes, 3);
    another.acknowledge().unwrap();
    another.stop().unwrap();
    assert!(another.begin().is_err());
    drop(another);
    let final_run = Journal::open(root.path()).unwrap();
    assert_eq!(final_run.history(), History::default());
    final_run.stop().unwrap();
}

#[test]
fn normal_exit_preserves_only_uncertain_results_and_skips_foreign_files() {
    let root = tempdir().unwrap();
    let first = Journal::open(root.path()).unwrap();
    first.begin().unwrap();
    first.end();
    assert_eq!(first.state.lock().unwrap().marker.flag, RUNNING);
    first.begin().unwrap();
    first.stop().unwrap();
    drop(first);
    let foreign = root.path().join("runs/v1-unknown.run");
    fs::write(&foreign, "user file").unwrap();
    let next = Journal::open(root.path()).unwrap();
    assert_eq!(
        next.history(),
        History {
            crashes: 0,
            unconfirmed: 1,
            unavailable: false
        }
    );
    next.acknowledge().unwrap();
    assert_eq!(fs::read_to_string(foreign).unwrap(), "user file");
    next.stop().unwrap();
}
