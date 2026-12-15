//! Binary-level test for the CLI demo harness: spawn the real
//! `hragents-cli` binary against a temp database and require the whole
//! story (setup, gated rejection override, leave, verified demo payroll,
//! audit, backup) to complete with exit 0.

use std::process::Command;

fn run_cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hragents-cli"))
        .args(args)
        .output()
        .expect("spawn hragents-cli")
}

#[test]
fn demo_runs_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("demo.db");

    let output = run_cli(&["demo", db.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "demo failed: {stderr}\n{stdout}");

    // Above-floor rejection went through the signed override flow.
    assert!(
        stdout.contains("override: above-floor rejection approved"),
        "{stdout}"
    );
    assert!(stdout.contains("decision: rejected"), "{stdout}");
    // Payroll gates were satisfied through verify + recorded fixture reviews.
    assert!(
        stdout.contains("payroll rates: demo tables verified"),
        "{stdout}"
    );
    assert!(stdout.contains("payroll sign-off:"), "{stdout}");
    assert!(stdout.contains("demo complete"), "{stdout}");

    assert!(db.is_file());
    assert!(dir.path().join("hragents-demo-backup.db").is_file());
}
