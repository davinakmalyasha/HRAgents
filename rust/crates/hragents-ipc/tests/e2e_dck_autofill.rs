//! DCK auto-fill from CV text + completeness-reminder draft: deterministic,
//! offline, fills only missing fields, consent-gated.

use hragents_core::compliance::ConsentPurpose;
use hragents_core::hiring::ConsentStatus;
use hragents_core::hiring_comms::MessageChannel;
use hragents_ipc::{
    AppService, DocumentInput, ImportCandidateInput, SetupInput, WebApplicationInput,
};

const PW: &str = "correct horse battery staple";

const CV_TEXT: &str = "Budi Santoso\nEmail: budi.santoso@example.co.id\nTelepon: +62 812-3456-7890\n\
Alamat: Jl. Merdeka No. 10, Bandung\nJurusan: Teknik Informatika\n\
Universitas: Universitas Indonesia\nAkreditasi: Unggul\nIPK: 3.75 / 4.00\n\
Pengalaman kerja: 3 tahun 6 bulan sebagai backend engineer.";

fn service_with_cv_import() -> (
    AppService,
    hragents_core::ids::ApplicationId,
    hragents_core::ids::CandidateId,
) {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "AutoFill Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate, application) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Budi Santoso".into(),
            email: None,
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: Some(DocumentInput {
                filename: "budi-cv.txt".into(),
                mime_type: "text/plain".into(),
                bytes: CV_TEXT.as_bytes().to_vec(),
                expires_on: None,
                tags: Vec::new(),
            }),
        })
        .unwrap();
    (service, application.id, candidate.id)
}

#[test]
fn autofill_fills_only_missing_fields_and_never_overwrites() {
    let (mut service, application_id, candidate_id) = service_with_cv_import();

    let updated = service.autofill_candidate_profile(application_id).unwrap();
    assert_eq!(updated.email.as_deref(), Some("budi.santoso@example.co.id"));
    assert_eq!(updated.phone.as_deref(), Some("+62 812-3456-7890"));
    assert_eq!(updated.major.as_deref(), Some("Teknik Informatika"));
    assert!(
        updated
            .university
            .as_deref()
            .is_some_and(|value| value.contains("Universitas Indonesia"))
    );
    assert_eq!(updated.accreditation.as_deref(), Some("Unggul"));
    assert_eq!(updated.gpa_centi, Some(375));
    assert_eq!(updated.experience_months, Some(42));
    assert_eq!(
        updated.address.as_deref(),
        Some("Jl. Merdeka No. 10, Bandung")
    );

    // Persisted: reload through the read path.
    let reloaded = service.candidate(candidate_id).unwrap();
    assert_eq!(reloaded.gpa_centi, Some(375));
    assert!(
        service
            .audit_recent(10)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "candidate.profile_autofilled")
    );

    // Second run changes nothing (all fields present).
    let again = service.autofill_candidate_profile(application_id).unwrap();
    assert_eq!(again, reloaded);
}

#[test]
fn autofill_keeps_operator_entered_values() {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "AutoFill Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    // A web application already carries operator/web-entered structured
    // fields — auto-fill must not touch them.
    let outcome = service
        .import_web_applications(vec![WebApplicationInput {
            external_id: "WEB-9001".into(),
            job_id: Some(job.id.to_string()),
            full_name: "Budi Santoso".into(),
            email: Some("operator-entered@example.co.id".into()),
            major: Some("Sistem Informasi".into()),
            gpa_centi: Some(350),
            cv_filename: Some("cv.txt".into()),
            cv_text: Some(CV_TEXT.to_owned()),
            consent: true,
            ..WebApplicationInput::default()
        }])
        .unwrap();
    assert_eq!(outcome.imported, 1);
    let application_id = outcome.application_ids[0];
    let updated = service.autofill_candidate_profile(application_id).unwrap();
    assert_eq!(
        updated.email.as_deref(),
        Some("operator-entered@example.co.id")
    );
    assert_eq!(updated.major.as_deref(), Some("Sistem Informasi"));
    assert_eq!(updated.gpa_centi, Some(350));
    // Missing fields were still filled from the CV.
    assert!(updated.university.is_some());
    assert_eq!(updated.experience_months, Some(42));
}

#[test]
fn autofill_requires_consent_and_a_cv_document() {
    let (mut service, application_id, candidate_id) = service_with_cv_import();
    service
        .withdraw_consent(
            hragents_core::compliance::SubjectType::Candidate,
            &candidate_id.to_string(),
            "pulled",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    let error = service
        .autofill_candidate_profile(application_id)
        .unwrap_err();
    assert_eq!(error.code(), "E_CONSENT_REQUIRED");

    let (mut service, application_id, _) = {
        let mut service = AppService::open_in_memory().unwrap();
        service
            .setup_first_run(SetupInput {
                company_name: "AutoFill Co".into(),
                operator_name: "Rina".into(),
                username: "rina".into(),
                password: PW.into(),
            })
            .unwrap();
        let job = service.create_job("Backend Engineer", "Product").unwrap();
        let (_candidate, application) = service
            .import_candidate(ImportCandidateInput {
                full_name: "No CV".into(),
                email: None,
                phone: None,
                source: "Manual".into(),
                headline: None,
                job_id: job.id,
                consent: ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
        (service, application.id, application.candidate_id)
    };
    let error = service
        .autofill_candidate_profile(application_id)
        .unwrap_err();
    assert_eq!(error.code(), "E_DOCUMENT_REQUIRED");
}

#[test]
fn dck_reminder_lists_missing_fields_and_refuses_when_complete() {
    let (mut service, application_id, _) = service_with_cv_import();
    // Before auto-fill nearly everything is missing.
    let message = service
        .draft_dck_reminder(application_id, MessageChannel::Whatsapp)
        .unwrap();
    assert_eq!(format!("{:?}", message.channel), "Whatsapp");
    assert!(message.body.contains("Budi Santoso"));
    for label in ["Telepon", "Jurusan", "IPK", "Alamat"] {
        assert!(message.body.contains(label), "body: {}", message.body);
    }
    assert!(!message.body.contains("CV,"));

    // After auto-fill the reminder is refused as complete.
    service.autofill_candidate_profile(application_id).unwrap();
    let error = service
        .draft_dck_reminder(application_id, MessageChannel::Whatsapp)
        .unwrap_err();
    assert_eq!(error.code(), "E_DCK_COMPLETE");
}
