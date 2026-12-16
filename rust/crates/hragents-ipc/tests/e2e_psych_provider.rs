//! Certified psych-test provider result import: HMAC-signed evidence
//! becomes a Psikotes assessment, deterministic cutoffs derive the
//! standard, and idempotency makes webhook replays safe. Negative
//! paths first. The input type is not re-exported from the crate root
//! yet, so payloads are built as JSON values and deserialised with the
//! type inferred from the import call.

use hragents_core::compliance::{ConsentPurpose, SubjectType};
use hragents_core::hiring::{AssessmentKind, ConsentStatus};
use hragents_core::ids::{ApplicationId, CandidateId, JobId};
use hragents_core::time::UtcInstant;
use hragents_ipc::{AppService, ImportCandidateInput, RecordAssessmentInput, SetupInput};
use sha2::{Digest, Sha256};

const PW: &str = "correct horse battery staple";
const SECRET: &str = "psych-provider-test-secret-0123456789";

fn service() -> (AppService, ApplicationId, CandidateId, JobId) {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let candidate = service
        .import_candidate(ImportCandidateInput {
            full_name: "Dimas Prasetyo".into(),
            email: Some("dimas@example.com".into()),
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    (service, candidate.1.id, candidate.0.id, job.id)
}

fn payload(
    application_id: ApplicationId,
    provider_result_id: &str,
    aptitude_bp: Option<i64>,
) -> serde_json::Value {
    serde_json::json!({
        "provider_id": "acme-psych",
        "provider_result_id": provider_result_id,
        "application_id": application_id.to_string(),
        "scales": {"logic": 82.5, "verbal": 77.0},
        "aptitude_bp": aptitude_bp,
        "provider_band": "High",
        "dominant_bucket": "D",
        "min_aptitude_bp": 7000,
        "required_scale_minimums": {"logic": 60.0},
    })
}

/// Independent HMAC-SHA256 (RFC 2104 over sha2) so the production
/// implementation is cross-checked, not merely compared to itself.
fn manual_hmac_hex(canonical: &str, secret: &str) -> String {
    let mut key_block = [0u8; 64];
    if secret.len() > 64 {
        key_block[..32].copy_from_slice(&Sha256::digest(secret.as_bytes()));
    } else {
        key_block[..secret.len()].copy_from_slice(secret.as_bytes());
    }
    let mut inner = Sha256::new();
    inner.update(key_block.iter().map(|byte| byte ^ 0x36).collect::<Vec<_>>());
    inner.update(canonical.as_bytes());
    let mut outer = Sha256::new();
    outer.update(key_block.iter().map(|byte| byte ^ 0x5c).collect::<Vec<_>>());
    outer.update(inner.finalize());
    outer
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn sign(value: &serde_json::Value, secret: &str) -> String {
    let decoded = serde_json::from_value(value.clone()).unwrap();
    let canonical = AppService::psych_provider_canonical_payload(&decoded);
    manual_hmac_hex(&canonical, secret)
}

fn import_signed(
    service: &mut AppService,
    value: &serde_json::Value,
    now: UtcInstant,
) -> hragents_core::hiring::Assessment {
    let input = serde_json::from_value(value.clone()).unwrap();
    let signature = sign(value, SECRET);
    service
        .import_psych_provider_result(input, &signature, SECRET, now)
        .unwrap()
}

fn import_signed_err(
    service: &mut AppService,
    value: &serde_json::Value,
    signature: &str,
    now: UtcInstant,
) -> hragents_ipc::AppError {
    let input = serde_json::from_value(value.clone()).unwrap();
    service
        .import_psych_provider_result(input, signature, SECRET, now)
        .unwrap_err()
}

fn assessments(
    service: &AppService,
    application_id: ApplicationId,
) -> Vec<hragents_core::hiring::Assessment> {
    service.assessments_for(application_id).unwrap()
}

// ---------------------------------------------------------------------
// Canonical form + signature pin
// ---------------------------------------------------------------------

#[test]
fn canonical_payload_and_signature_are_pinned() {
    let (_service, application_id, _candidate_id, _job_id) = service();
    let value = payload(application_id, "res-001", Some(8200));
    let input = serde_json::from_value(value).unwrap();
    let canonical = AppService::psych_provider_canonical_payload(&input);
    assert_eq!(
        canonical,
        format!(
            "psych-provider-result/v1\nprovider_id=acme-psych\nprovider_result_id=res-001\napplication_id={application_id}\naptitude_bp=8200\nprovider_band=High\nscales=logic=82.5000,verbal=77.0000"
        )
    );
    assert_eq!(
        AppService::psych_provider_signature_hex(&input, SECRET),
        manual_hmac_hex(&canonical, SECRET)
    );
}

// ---------------------------------------------------------------------
// Negative paths
// ---------------------------------------------------------------------

#[test]
fn bad_signature_rejected_and_creates_nothing() {
    let (mut service, application_id, _candidate_id, _job_id) = service();
    let value = payload(application_id, "res-bad-sig", Some(8200));
    let err = import_signed_err(&mut service, &value, &"00".repeat(32), UtcInstant::now());
    assert_eq!(err.code(), "E_PSYCH_PROVIDER_SIGNATURE");
    assert!(assessments(&service, application_id).is_empty());
    // Malformed (non-hex / wrong length) signatures fail the same way.
    let err = import_signed_err(&mut service, &value, "zz", UtcInstant::now());
    assert_eq!(err.code(), "E_PSYCH_PROVIDER_SIGNATURE");
    assert!(assessments(&service, application_id).is_empty());
}

#[test]
fn tampered_payload_rejected() {
    let (mut service, application_id, _candidate_id, _job_id) = service();
    let value = payload(application_id, "res-tamper", Some(8200));
    let signature = sign(&value, SECRET);
    let mut tampered = value.clone();
    tampered["aptitude_bp"] = serde_json::json!(9900);
    let err = import_signed_err(&mut service, &tampered, &signature, UtcInstant::now());
    assert_eq!(err.code(), "E_PSYCH_PROVIDER_SIGNATURE");
    assert!(assessments(&service, application_id).is_empty());
}

#[test]
fn provider_passed_boolean_rejected() {
    let (mut service, application_id, _candidate_id, _job_id) = service();
    for (result_id, field) in [
        ("res-verdict-1", "provider_passed"),
        ("res-verdict-2", "passed"),
        ("res-verdict-3", "passed_standard"),
    ] {
        let mut value = payload(application_id, result_id, Some(8200));
        value[field] = serde_json::json!(true);
        let signature = sign(&value, SECRET);
        let err = import_signed_err(&mut service, &value, &signature, UtcInstant::now());
        assert_eq!(err.code(), "E_PSYCH_PROVIDER_VERDICT", "field {field}");
    }
    assert!(assessments(&service, application_id).is_empty());
}

#[test]
fn out_of_range_values_rejected() {
    let (mut service, application_id, _candidate_id, _job_id) = service();
    let value = payload(application_id, "res-apt-range", Some(10_001));
    let err = import_signed_err(
        &mut service,
        &value,
        &sign(&value, SECRET),
        UtcInstant::now(),
    );
    assert_eq!(err.code(), "E_PSYCH_PROVIDER_APTITUDE");

    let mut value = payload(application_id, "res-scale-range", Some(8200));
    value["scales"]["logic"] = serde_json::json!(100.5);
    let err = import_signed_err(
        &mut service,
        &value,
        &sign(&value, SECRET),
        UtcInstant::now(),
    );
    assert_eq!(err.code(), "E_PSYCH_PROVIDER_SCALES");
    assert!(assessments(&service, application_id).is_empty());
}

#[test]
fn withdrawn_consent_rejected() {
    let (mut service, application_id, candidate_id, _job_id) = service();
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate_id.to_string(),
            "kandidat menarik persetujuan pemrosesan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    let value = payload(application_id, "res-consent", Some(8200));
    let err = import_signed_err(
        &mut service,
        &value,
        &sign(&value, SECRET),
        UtcInstant::now(),
    );
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");
    assert!(assessments(&service, application_id).is_empty());
}

#[test]
fn terminal_application_rejected() {
    let (mut service, application_id, _candidate_id, _job_id) = service();
    service
        .withdraw_application(application_id, "candidate withdrew the application")
        .unwrap();
    let value = payload(application_id, "res-terminal", Some(8200));
    let err = import_signed_err(
        &mut service,
        &value,
        &sign(&value, SECRET),
        UtcInstant::now(),
    );
    assert_eq!(err.code(), "E_APPLICATION_CLOSED");
    assert!(assessments(&service, application_id).is_empty());
}

#[test]
fn unknown_application_rejected() {
    let (mut service, _application_id, _candidate_id, _job_id) = service();
    let value = payload(ApplicationId::new(), "res-ghost", Some(8200));
    let err = import_signed_err(
        &mut service,
        &value,
        &sign(&value, SECRET),
        UtcInstant::now(),
    );
    assert!(err.code() == "E_STORE" || err.code() == "E_NOT_FOUND");
}

// ---------------------------------------------------------------------
// Idempotency
// ---------------------------------------------------------------------

#[test]
fn duplicate_replay_returns_same_assessment_without_duplicating() {
    let (mut service, application_id, _candidate_id, _job_id) = service();
    let now = UtcInstant::now();
    let value = payload(application_id, "res-dup", Some(8200));
    let first = import_signed(&mut service, &value, now);
    let replay = import_signed(&mut service, &value, now.plus_seconds(3600));
    assert_eq!(replay.id, first.id);
    let stored = assessments(&service, application_id);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].id, first.id);
}

#[test]
fn conflicting_replay_rejected_including_across_applications() {
    let (mut service, application_id, _candidate_id, job_id) = service();
    let now = UtcInstant::now();
    let value = payload(application_id, "res-conflict", Some(8200));
    let first = import_signed(&mut service, &value, now);

    // Same provider + result id, different evidence (aptitude).
    let mut changed = payload(application_id, "res-conflict", Some(8300));
    let err = import_signed_err(
        &mut service,
        &changed,
        &sign(&changed, SECRET),
        now.plus_seconds(60),
    );
    assert_eq!(err.code(), "E_PSYCH_PROVIDER_CONFLICT");

    // Same provider + result id aimed at a different application.
    let other = service
        .import_candidate(ImportCandidateInput {
            full_name: "Sari Wulandari".into(),
            email: Some("sari@example.com".into()),
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    changed = payload(other.1.id, "res-conflict", Some(8200));
    let err = import_signed_err(
        &mut service,
        &changed,
        &sign(&changed, SECRET),
        now.plus_seconds(120),
    );
    assert_eq!(err.code(), "E_PSYCH_PROVIDER_CONFLICT");

    let stored = assessments(&service, application_id);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].id, first.id);
    assert_eq!(stored[0].aptitude_bp, Some(8200));
    assert!(assessments(&service, other.1.id).is_empty());
}

// ---------------------------------------------------------------------
// Happy paths + existing decision logic
// ---------------------------------------------------------------------

#[test]
fn valid_import_becomes_latest_psikotes_blocks_then_override_and_pass_unblock() {
    let (mut service, application_id, _candidate_id, _job_id) = service();

    // A prior manual pass is superseded by the later provider import.
    service
        .record_assessment(RecordAssessmentInput {
            application_id,
            kind: "psikotes".into(),
            source: "hr_manual".into(),
            external_ref: None,
            dominant_bucket: None,
            aptitude_bp: Some(9000),
            passed_standard: Some(true),
            note: None,
        })
        .unwrap();

    let failing_at = UtcInstant::now().plus_seconds(3600);
    let failing = import_signed(
        &mut service,
        &payload(application_id, "res-fail", Some(6500)),
        failing_at,
    );
    assert_eq!(failing.kind, AssessmentKind::Psikotes);
    assert_eq!(failing.source, "psych_provider:acme-psych");
    assert_eq!(failing.external_ref.as_deref(), Some("res-fail"));
    assert_eq!(failing.dominant_bucket.as_deref(), Some("D"));
    assert_eq!(failing.aptitude_bp, Some(6500));
    // 6500 bp is below the HR-configured 7000 bp minimum: derived fail.
    assert_eq!(failing.passed_standard, Some(false));
    assert!(!failing.effectively_passed());
    assert_eq!(failing.recorded_by, None);
    let evidence: serde_json::Value =
        serde_json::from_str(failing.payload_json.as_deref().unwrap()).unwrap();
    assert_eq!(evidence["provider_band"], "High");
    assert_eq!(evidence["scales"]["logic"], 82.5);
    assert_eq!(evidence["cutoffs"]["min_aptitude_bp"], 7000);

    let stored = assessments(&service, application_id);
    assert_eq!(stored.first().unwrap().id, failing.id);
    assert!(
        service
            .recommendation(application_id)
            .unwrap()
            .assessment_blocked
    );

    // HR override remains the decision path for a failed standard.
    service.reauth(PW).unwrap();
    let overridden = service
        .override_assessment(failing.id, "HR override: konteks peran mendukung kandidat")
        .unwrap();
    assert!(overridden.effectively_passed());
    assert!(
        !service
            .recommendation(application_id)
            .unwrap()
            .assessment_blocked
    );

    // A later passing import becomes the latest psikotes and passes.
    let passing = import_signed(
        &mut service,
        &payload(application_id, "res-pass", Some(8200)),
        failing_at.plus_seconds(3600),
    );
    assert_eq!(passing.passed_standard, Some(true));
    assert!(passing.effectively_passed());
    let stored = assessments(&service, application_id);
    assert_eq!(stored.first().unwrap().id, passing.id);
    assert!(
        !service
            .recommendation(application_id)
            .unwrap()
            .assessment_blocked
    );
}

#[test]
fn no_cutoffs_derives_undecided_and_blocks_like_existing_rules() {
    let (mut service, application_id, _candidate_id, _job_id) = service();
    let mut value = payload(application_id, "res-nocutoff", Some(9800));
    let object = value.as_object_mut().unwrap();
    object.remove("min_aptitude_bp");
    object.remove("required_scale_minimums");
    let imported = import_signed(&mut service, &value, UtcInstant::now());
    assert_eq!(imported.passed_standard, None);
    assert!(!imported.effectively_passed());
    assert!(
        service
            .recommendation(application_id)
            .unwrap()
            .assessment_blocked
    );
}

#[test]
fn missing_required_scale_fails_derivation() {
    let (mut service, application_id, _candidate_id, _job_id) = service();
    let mut value = payload(application_id, "res-missingscale", Some(8200));
    value["required_scale_minimums"] = serde_json::json!({"teamwork": 50.0});
    let imported = import_signed(&mut service, &value, UtcInstant::now());
    assert_eq!(imported.passed_standard, Some(false));
}
