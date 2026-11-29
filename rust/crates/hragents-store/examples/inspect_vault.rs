//! Inspect a drilled app data directory through its password-bound vault.
//!
//! Usage: cargo run -p hragents-store --features sqlcipher --example inspect_vault -- <dir>

use hragents_store::{Store, keyvault::KeyVault};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("pass the app data directory")?;
    let mut vault = KeyVault::load(&dir)?.ok_or("no key vault in that directory")?;
    let unlocked = vault.unlock("rina", "correct horse battery staple")?;
    let store = Store::open_encrypted(dir.join("hragents.db"), &unlocked.db_key)?;
    println!(
        "schema={} employees={} holidays={} compensations={} leave_balances={} audit={} integrity={}",
        store.schema_version()?,
        store.query_count("employees")?,
        store.list_public_holidays()?.len(),
        store
            .list_compensations(store.list_employees()?.first().ok_or("no employee")?.id)?
            .len(),
        store.list_leave_balances(2026)?.len(),
        store.verify_audit()?.entries,
        store.integrity_check()?,
    );
    Ok(())
}
