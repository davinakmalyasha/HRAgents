use hragents_core::auth::{AuthService, SessionPolicy};
use hragents_core::time::BusinessDate;
use hragents_core::time::UtcInstant;
use hragents_ipc::{AppService, CreateEmployeeInput, SetupInput};

fn service() -> AppService {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: "correct horse battery staple".into(),
        })
        .unwrap();
    service
}

fn employee_input() -> CreateEmployeeInput {
    employee_input_no("E-001")
}

fn employee_input_no(no: &str) -> CreateEmployeeInput {
    CreateEmployeeInput {
        employee_no: no.into(),
        full_name: "Ayu Lestari".into(),
        job_title: "Engineer".into(),
        org_unit: "Product".into(),
        hire_date: BusinessDate::parse("2025-02-01").unwrap(),
        email: Some("ayu@example.com".into()),
        phone: None,
        ptkp_status: Some("TK/1".into()),
        dependents: 0,
        jkk_risk_class: Some(1),
        bank_name: Some("BCA".into()),
        bank_account: Some("1234567890".into()),
    }
}

/// Sign-out must always land on login: gated commands fail after logout,
/// logout is idempotent, and a fresh login restores access.
#[test]
fn logout_clears_session_and_allows_relogin() {
    let mut service = service();
    assert!(service.current_session().is_ok());
    service.create_employee(employee_input()).unwrap();

    service.logout().unwrap();
    assert!(service.current_session().is_err());
    assert!(service.create_employee(employee_input()).is_err());

    // Second logout must not fail: the UI calls it unconditionally.
    service.logout().unwrap();

    service
        .login("rina", "correct horse battery staple")
        .unwrap();
    assert!(service.current_session().is_ok());
    service.create_employee(employee_input_no("E-002")).unwrap();

    assert!(
        service
            .audit_recent(50)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "session.logout"),
        "logout must be audited"
    );
}

/// Lock then sign-out: the lock screen still reports a session, but logout
/// clears it and a fresh login unlocks.
#[test]
fn lock_then_logout_always_signs_out() {
    let mut service = service();
    service.lock().unwrap();
    let locked = service.current_session().unwrap();
    assert!(locked.locked);
    assert!(service.create_employee(employee_input()).is_err());
    assert!(
        service.today().is_err(),
        "a locked session must not read Today"
    );
    assert!(
        service.list_employees().is_err(),
        "a locked session must not read the employee directory"
    );
    assert!(
        service.search("Ayu").is_err(),
        "a locked session must not search PII"
    );

    service.logout().unwrap();
    assert!(service.current_session().is_err());

    service
        .login("rina", "correct horse battery staple")
        .unwrap();
    assert!(!service.current_session().unwrap().locked);
    service.create_employee(employee_input()).unwrap();
}

/// Regression for the removed 10-minute idle lock: the default policy
/// disables idle expiry, 10 min / 1 h of silence stay active, and only the
/// 12-hour absolute cap ends the session.
#[test]
fn no_idle_timeout_by_default() {
    assert_eq!(SessionPolicy::default().idle_timeout_seconds, 0);

    let mut auth = AuthService::default();
    let operator = hragents_core::auth::Operator::new(
        "rina",
        "Rina",
        hragents_core::password::hash_password("correct horse battery staple").unwrap(),
        UtcInstant::from_millis(1_760_000_000_000).unwrap(),
    );
    let now = UtcInstant::from_millis(1_760_000_100_000).unwrap();
    let mut session = auth
        .login(&operator, "correct horse battery staple", now)
        .unwrap()
        .session;

    assert!(auth.touch(&mut session, now.plus_seconds(601)).is_ok());
    assert!(auth.touch(&mut session, now.plus_seconds(3600)).is_ok());
    assert!(
        auth.touch(&mut session, now.plus_seconds(12 * 60 * 60 + 1))
            .is_err()
    );
}
