#![cfg(feature = "sqlcipher")]

use hragents_core::time::UtcInstant;
use hragents_ipc::{AppService, SetupInput};
use hragents_store::keyvault::{KdfParams, KeyVault, VaultOperator};

const PASSWORD: &str = "correct horse battery staple";

fn vault_operator(service: &AppService) -> VaultOperator {
    let operator = service
        .store()
        .operator_by_username("rina")
        .unwrap()
        .unwrap();
    VaultOperator {
        operator_id: operator.id.to_string(),
        username: operator.username,
        display_name: operator.display_name,
    }
}

#[test]
fn key_vault_gates_database_open_and_keeps_recovery_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    let key = hragents_store::keyvault::generate_key().unwrap();
    let mut service = AppService::open_encrypted(&db, &key).unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PASSWORD.into(),
        })
        .unwrap();
    let operator = vault_operator(&service);
    KeyVault::create(
        dir.path(),
        Some("Nusantara Labs"),
        operator,
        PASSWORD,
        Some(&key),
        KdfParams::test(),
    )
    .unwrap();
    drop(service);

    let mut vault = KeyVault::load(dir.path()).unwrap().unwrap();
    assert!(vault.unlock("rina", "wrong password").is_err());
    let unlocked = vault.unlock("rina", PASSWORD).unwrap();
    assert_eq!(unlocked.db_key, key);

    let mut reopened = AppService::open_encrypted(&db, &unlocked.db_key).unwrap();
    reopened.login_verified("rina").unwrap();
    // Vault-verified sign-in deliberately does NOT stamp fresh reauth:
    // consequential gates demand a fresh password via the reauth flow so a
    // remembered session cannot sail through payroll/erasure gates.
    assert!(!reopened.current_session().unwrap().reauth_fresh);
    reopened.reauth(PASSWORD).unwrap();
    assert!(reopened.current_session().unwrap().reauth_fresh);
}

#[test]
fn restored_session_keeps_the_absolute_cap() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    let key = hragents_store::keyvault::generate_key().unwrap();
    let mut service = AppService::open_encrypted(&db, &key).unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PASSWORD.into(),
        })
        .unwrap();
    let expired = UtcInstant::now().plus_seconds(-13 * 60 * 60);
    drop(service);

    let mut reopened = AppService::open_encrypted(&db, &key).unwrap();
    assert!(reopened.restore_session("rina", expired).is_err());
    assert!(reopened.restore_session("rina", UtcInstant::now()).is_ok());
}

#[test]
fn recovery_resets_password_and_rebuilds_vault() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    let key = hragents_store::keyvault::generate_key().unwrap();
    let mut service = AppService::open_encrypted(&db, &key).unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PASSWORD.into(),
        })
        .unwrap();
    service.login_verified("rina").unwrap();
    service
        .reset_password_for_recovery("rina", "a brand new recovery password")
        .unwrap();
    let operator = vault_operator(&service);
    drop(service);

    KeyVault::rebuild(
        dir.path(),
        Some("Nusantara Labs"),
        operator,
        "a brand new recovery password",
        &key,
        KdfParams::test(),
    )
    .unwrap();
    let mut vault = KeyVault::load(dir.path()).unwrap().unwrap();
    assert!(vault.unlock("rina", PASSWORD).is_err());
    assert!(
        vault
            .unlock("rina", "a brand new recovery password")
            .is_ok()
    );
}

#[test]
fn backup_set_is_portable_with_password_and_recovery_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    let key = hragents_store::keyvault::generate_key().unwrap();
    let mut service = AppService::open_encrypted(&db, &key).unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PASSWORD.into(),
        })
        .unwrap();
    let operator = vault_operator(&service);
    KeyVault::create(
        dir.path(),
        Some("Nusantara Labs"),
        operator,
        PASSWORD,
        Some(&key),
        KdfParams::test(),
    )
    .unwrap();
    let archive = dir.path().join("portable.hrbackup");
    service.backup_set(&archive).unwrap();
    drop(service);

    {
        let file = std::fs::File::open(&archive).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        assert!(
            zip.by_name("hragents.key").is_err(),
            "the raw install key must never be archived"
        );
        assert!(zip.by_name("hragents.keys.json").is_ok());
    }
    #[cfg(windows)]
    assert!(hragents_store::security::dacl_is_protected(&archive).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&archive), 0o600);
    }

    let needs_key = dir.path().join("needs-key");
    assert!(
        hragents_ipc::backup_set::restore(&archive, &needs_key, None).is_err(),
        "a vault-only archive must require the recovery key"
    );
    assert!(
        !needs_key.with_extension("restore-staging").exists(),
        "a failed restore must remove its staging tree"
    );

    let restored = dir.path().join("restored");
    let manifest = hragents_ipc::backup_set::restore(&archive, &restored, Some(&key)).unwrap();
    assert!(manifest.keys_included);
    assert!(!manifest.key_included);
    assert_eq!(manifest.key_protection, "omitted");
    #[cfg(windows)]
    {
        assert!(hragents_store::security::dacl_is_protected(&restored).unwrap());
        assert!(
            hragents_store::security::dacl_is_protected(&restored.join("hragents.db")).unwrap()
        );
        assert!(
            hragents_store::security::dacl_is_protected(&restored.join("hragents.keys.json"))
                .unwrap()
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&restored), 0o700);
        assert_eq!(mode(&restored.join("hragents.db")), 0o600);
        assert_eq!(mode(&restored.join("hragents.keys.json")), 0o600);
    }
    let mut vault = KeyVault::load(&restored).unwrap().unwrap();
    let unlocked = vault.unlock("rina", PASSWORD).unwrap();
    let mut reopened =
        AppService::open_encrypted(&restored.join("hragents.db"), &unlocked.db_key).unwrap();
    reopened.login_verified("rina").unwrap();
    // Same contract as above: vault sign-in is not fresh reauth until the
    // operator re-enters the password through the reauth flow.
    assert!(!reopened.current_session().unwrap().reauth_fresh);
    reopened.reauth(PASSWORD).unwrap();
    assert!(reopened.current_session().unwrap().reauth_fresh);
}
