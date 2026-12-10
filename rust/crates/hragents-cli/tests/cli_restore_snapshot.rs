//! Binary-level tests for the CLI snapshot-restore path: spawn the real
//! `hragents-cli` binary in temp directories.

use hragents_core::time::UtcInstant;
use std::path::Path;
use std::process::Command;

fn run_cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hragents-cli"))
        .args(args)
        .output()
        .expect("spawn hragents-cli")
}

fn seed_snapshot(path: &Path) {
    let mut store = hragents_store::Store::open(path).unwrap();
    store
        .set_company("Nusantara Labs", None, None, UtcInstant::now())
        .unwrap();
    store
        .append_audit(
            &hragents_core::audit::AuditActor::system("test"),
            "company.updated",
            "company",
            "test",
            serde_json::json!({}),
            UtcInstant::now(),
        )
        .unwrap();
    store.checkpoint().unwrap();
}

#[test]
fn restore_snapshot_installs_and_anchors_a_lone_database() {
    let dir = tempfile::tempdir().unwrap();
    let snapshot = dir.path().join("pre-migration-v21-1.db");
    seed_snapshot(&snapshot);
    let data_dir = dir.path().join("data");

    let output = run_cli(&[
        "restore-snapshot",
        snapshot.to_str().unwrap(),
        data_dir.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "restore-snapshot failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let installed = data_dir.join("hragents.db");
    assert!(installed.is_file());
    let store = hragents_store::Store::open_read_only(&installed).unwrap();
    assert_eq!(
        store.company_name().unwrap().as_deref(),
        Some("Nusantara Labs")
    );
    assert_eq!(store.integrity_check().unwrap(), "ok");
    // The audit anchor was rewritten from the snapshot's chain tail.
    assert!(data_dir.join("audit.anchor.json").is_file());

    // A second install without --force refuses to replace the database.
    let output = run_cli(&[
        "restore-snapshot",
        snapshot.to_str().unwrap(),
        data_dir.to_str().unwrap(),
    ]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--force"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn restore_snapshot_refuses_a_missing_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let output = run_cli(&[
        "restore-snapshot",
        dir.path().join("nope.db").to_str().unwrap(),
        dir.path().join("data").to_str().unwrap(),
    ]);
    assert!(!output.status.success());
}

#[test]
fn verify_is_read_only_and_does_not_migrate() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    seed_snapshot(&db);
    let _before = std::fs::read(&db).unwrap();

    let output = run_cli(&["verify", db.to_str().unwrap()]);
    assert!(
        output.status.success(),
        "verify failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("ok:"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    // No migration side effects: no backups/ snapshot directory appeared.
    assert!(!dir.path().join("backups").exists());
    assert_eq!(std::fs::read(&db).unwrap(), _before);
}
