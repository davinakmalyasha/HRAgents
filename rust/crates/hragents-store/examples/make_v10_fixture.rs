//! Build a realistic v10 plaintext database for the packaged upgrade drill.
//!
//! Usage: cargo run -p hragents-store --example make_v10_fixture -- <dir>
//!
//! The app's legacy login converts this plaintext database to SQLCipher and
//! then migrates v10 -> v12. The companion `hragents.key` is written with the
//! host's normal key protection so the packaged app can open it.

use hragents_core::password::hash_password;
use hragents_core::time::UtcInstant;
use hragents_store::keyfile;
use rusqlite::{Connection, params};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("pass a target directory")?;
    std::fs::create_dir_all(&dir)?;
    let db = dir.join("hragents.db");
    if db.exists() {
        std::fs::remove_file(&db)?;
    }
    if dir.join("hragents.key").exists() {
        std::fs::remove_file(dir.join("hragents.key"))?;
    }

    let conn = Connection::open(&db)?;
    conn.execute_batch(include_str!("../migrations/0001_init.sql"))?;
    conn.execute_batch(include_str!("../migrations/0002_indexes.sql"))?;
    conn.execute_batch(
        "ALTER TABLE import_runs ADD COLUMN source_hash TEXT;
         ALTER TABLE import_runs ADD COLUMN source_format TEXT NOT NULL DEFAULT 'hragents-export/1';
         ALTER TABLE import_runs ADD COLUMN tables_json TEXT NOT NULL DEFAULT '{}';",
    )?;
    conn.execute_batch(include_str!("../migrations/0004_import_slice.sql"))?;
    conn.execute_batch(include_str!("../migrations/0005_attendance.sql"))?;
    conn.execute_batch(include_str!("../migrations/0006_compensation.sql"))?;
    conn.execute_batch(include_str!("../migrations/0007_audit_triggers.sql"))?;
    conn.execute_batch(include_str!("../migrations/0008_schedule_confirmation.sql"))?;
    conn.execute_batch(include_str!("../migrations/0009_outbox.sql"))?;
    conn.execute_batch(include_str!("../migrations/0010_payroll_calendar.sql"))?;
    conn.execute_batch(
        "ALTER TABLE leave_types ADD COLUMN paid INTEGER NOT NULL DEFAULT 1
         CHECK (paid IN (0,1));",
    )?;

    let now = UtcInstant::now().millis();
    conn.execute(
        "INSERT INTO company (id, legal_name, npwp, address, timezone, currency, created_at)
         VALUES ('11111111-1111-4111-8111-111111111111', 'Legacy Nusantara Labs', '01.234.567.8-901.000', 'Jakarta',
                 'Asia/Jakarta', 'IDR', ?1)",
        params![now],
    )?;
    let password_hash = hash_password("correct horse battery staple")?;
    conn.execute(
        "INSERT INTO operator (id, username, display_name, password_hash, role, active, created_at)
         VALUES ('22222222-2222-4222-8222-222222222222', 'rina', 'Rina', ?1, 'hr_operator', 1, ?2)",
        params![password_hash, now],
    )?;
    conn.execute(
        "INSERT INTO employees
         (id, employee_no, full_name, job_title, org_unit, status, hire_date,
          created_at, updated_at, version)
         VALUES ('33333333-3333-4333-8333-333333333333', 'E-100', 'Ayu Lestari', 'Backend Engineer', 'Product',
                 'active', '2024-02-01', ?1, ?1, 1)",
        params![now],
    )?;
    conn.execute(
        "INSERT INTO holidays (id, date, name, is_joint)
         VALUES ('44444444-4444-4444-8444-444444444444', '2026-12-25', 'Christmas', 0)",
        [],
    )?;
    conn.execute(
        "INSERT INTO leave_types
         (id, name, annual_quota_x2, carry_over_max_x2, requires_attachment, active, paid)
         VALUES ('55555555-5555-4555-8555-555555555555', 'Annual leave', 24, 0, 0, 1, 1)",
        [],
    )?;
    conn.execute(
        "INSERT INTO leave_balances
         (employee_id, leave_type_id, year, entitled_x2, adjustment_x2, used_x2, pending_x2)
         VALUES ('33333333-3333-4333-8333-333333333333', '55555555-5555-4555-8555-555555555555', 2026, 24, 0, 0, 0)",
        [],
    )?;
    conn.execute(
        "INSERT INTO compensation
         (id, employee_id, effective_from, base_salary_sen, fixed_allowances_sen,
          variable_allowances_sen, currency, created_at, created_by)
         VALUES ('66666666-6666-4666-8666-666666666666', '33333333-3333-4333-8333-333333333333', '2024-02-01', 1000000000, 200000000,
                 0, 'IDR', ?1, 'Rina')",
        params![now],
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value, updated_at)
         VALUES ('payroll.workweek_mask', '31', ?1)",
        params![now],
    )?;
    for version in 1..=10 {
        conn.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![version, now],
        )?;
    }
    conn.pragma_update(None, "user_version", 10)?;
    drop(conn);

    let key = keyfile::generate_key()?;
    keyfile::write_key(&dir, &key)?;
    std::fs::write(dir.join("drill-recovery-key.txt"), &key)?;
    println!(
        "v10 fixture ready: {} (plaintext), key={}",
        db.display(),
        dir.join("hragents.key").display()
    );
    Ok(())
}
