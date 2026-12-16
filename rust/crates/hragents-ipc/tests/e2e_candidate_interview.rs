//! Candidate async interview: HR draft → approve → send (one-time token,
//! hash-only storage), candidate portal bearer endpoints (open → begin →
//! answer → submit), reviewer marking and expiry (410).

use hragents_core::hiring::ConsentStatus;
use hragents_ipc::portal::{PortalRuntime, dispatch_portal};
use hragents_ipc::{
    AppService, CandidateInterviewInput, CandidateQuestionInput, ImportCandidateInput, SetupInput,
};
use serde_json::{Value, json};

const PW: &str = "correct horse battery staple";

fn setup() -> AppService {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Interview Eval Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service
}

fn candidate(
    service: &mut AppService,
) -> (
    hragents_core::hiring::Candidate,
    hragents_core::hiring::Application,
) {
    let job = service.create_job("Barista", "Operasional").unwrap();
    service
        .import_candidate(ImportCandidateInput {
            full_name: "Dewi Kartika".into(),
            email: Some("dewi@example.com".into()),
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap()
}

fn question(id: &str, text: &str) -> CandidateQuestionInput {
    CandidateQuestionInput {
        id: id.into(),
        text: text.into(),
        rubric_hint: "internal hint do not leak".into(),
    }
}

fn input(application_id: hragents_core::ids::ApplicationId) -> CandidateInterviewInput {
    CandidateInterviewInput {
        application_id,
        questions: vec![
            question("q1", "Ceritakan pengalaman kerja Anda di bidang terkait."),
            question(
                "q2",
                "Bagaimana Anda menangani situasi sulit dengan rekan kerja?",
            ),
        ],
        valid_for_hours: Some(48),
    }
}

fn body_json(response: &hragents_ipc::portal::PortalResponse) -> Value {
    serde_json::from_str(&response.body).unwrap()
}

#[test]
fn candidate_page_is_served_self_contained() {
    let runtime = PortalRuntime::default();
    let mut service = setup();
    let response = dispatch_portal(
        Some(&mut service),
        &runtime,
        "GET",
        "/candidate-interview",
        None,
        b"",
    );
    assert_eq!(response.status, 200);
    assert!(response.content_type.starts_with("text/html"));
    assert!(response.body.contains("Wawancara Kandidat"));
    assert!(response.body.contains("/api/candidate-interview"));
    // Self-contained: no external scripts/styles/links.
    assert!(!response.body.contains("http://"));
    assert!(!response.body.contains("https://"));
    assert!(!response.body.contains("<script src"));
    assert!(!response.body.contains("<link "));
    // The page is static and still served when the service is locked out.
    let locked = dispatch_portal(None, &runtime, "GET", "/candidate-interview", None, b"");
    assert_eq!(locked.status, 200);
    let api = dispatch_portal(
        None,
        &runtime,
        "GET",
        "/api/candidate-interview?token=abc",
        None,
        b"",
    );
    assert_eq!(api.status, 503);
}

#[test]
fn hr_flow_and_candidate_portal_state_machine() {
    let mut service = setup();
    let (candidate, application) = candidate(&mut service);
    let runtime = PortalRuntime::default();

    // Create draft as HR.
    let draft = service
        .create_candidate_interview(input(application.id))
        .unwrap();
    assert_eq!(draft.state, "draft");
    assert_eq!(draft.questions.len(), 2);

    // Sending before approval is refused (state machine: MissingApprover).
    let err = service.send_candidate_interview(&draft.id).unwrap_err();
    assert_eq!(err.code(), "E_CANDIDATE_INTERVIEW");

    let approved = service.approve_candidate_interview(&draft.id).unwrap();
    let operator_id = service.list_operators().unwrap()[0].id.to_string();
    assert!(!approved.approved_by.is_empty());
    assert_eq!(approved.approved_by, operator_id);

    let invite = service.send_candidate_interview(&draft.id).unwrap();
    assert_eq!(invite.session.state, "sent");
    assert_eq!(invite.invite_token.len(), 64);
    assert!(invite.invite_path.contains(&invite.invite_token));
    // The raw token never lands in the stored session row.
    let stored = service
        .store()
        .candidate_interview_record(&draft.id)
        .unwrap()
        .expect("record");
    assert!(!stored.token_hash_hex.is_empty());
    assert_ne!(stored.token_hash_hex, invite.invite_token);

    // Portal GET with a bogus token is refused.
    let bogus = dispatch_portal(
        Some(&mut service),
        &runtime,
        "GET",
        "/api/candidate-interview?token=deadbeef",
        None,
        b"",
    );
    assert_eq!(bogus.status, 422);

    // Portal GET with the real token: projection omits rubric_hint + operators.
    let get_url = format!("/api/candidate-interview?token={}", invite.invite_token);
    let view = dispatch_portal(Some(&mut service), &runtime, "GET", &get_url, None, b"");
    assert_eq!(view.status, 200, "{}", view.body);
    let view_json = body_json(&view);
    assert_eq!(view_json["state"], "sent");
    assert_eq!(view_json["questions"].as_array().unwrap().len(), 2);
    assert!(!view.body.contains("rubric_hint"));
    assert!(!view.body.contains("internal hint do not leak"));
    assert!(!view.body.contains(&approved.approved_by));
    assert!(!view.body.contains(&stored.token_hash_hex));
    assert!(
        view_json["evidence_notice"]
            .as_str()
            .unwrap()
            .contains("named human")
    );

    let bearer = format!("Bearer {}", invite.invite_token);

    // Answering before open/begin is refused by the state machine.
    let early = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/answers",
        Some(&bearer),
        json!({"question_id": "q1", "text": "Terlalu dini."})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(early.status, 409, "{}", early.body);

    let opened = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/open",
        Some(&bearer),
        b"",
    );
    assert_eq!(opened.status, 200, "{}", opened.body);
    assert_eq!(body_json(&opened)["state"], "opened");

    let began = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/begin",
        Some(&bearer),
        b"",
    );
    assert_eq!(began.status, 200, "{}", began.body);
    assert_eq!(body_json(&began)["state"], "in_progress");

    let answer1 = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/answers",
        Some(&bearer),
        json!({"question_id": "q1", "text": "Saya bekerja sebagai barista selama tiga tahun di kafe pusat."}).to_string().as_bytes(),
    );
    assert_eq!(answer1.status, 200, "{}", answer1.body);

    // Duplicate answer refused; incomplete submit refused.
    let dup = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/answers",
        Some(&bearer),
        json!({"question_id": "q1", "text": "Mencoba mengubah jawaban."})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(dup.status, 409);
    let incomplete = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/submit",
        Some(&bearer),
        b"",
    );
    assert_eq!(incomplete.status, 409);

    let answer2 = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/answers",
        Some(&bearer),
        json!({"question_id": "q2", "text": "Saya tetap tenang dan mengajak bicara langsung dengan rekan tersebut."}).to_string().as_bytes(),
    );
    assert_eq!(answer2.status, 200);
    let submitted = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/submit",
        Some(&bearer),
        b"",
    );
    assert_eq!(submitted.status, 200, "{}", submitted.body);
    assert_eq!(body_json(&submitted)["state"], "submitted");

    // Post-submit mutation is refused.
    let after = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/candidate-interview/answers",
        Some(&bearer),
        json!({"question_id": "q2", "text": "Terlambat."})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(after.status, 409);

    // HR reads answers + marks reviewed (records who/when only).
    let listed = service
        .list_candidate_interviews(Some(&application.id.to_string()))
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].state, "submitted");
    assert_eq!(listed[0].answers.len(), 2);
    let reviewed = service
        .mark_candidate_interview_reviewed(&draft.id)
        .unwrap();
    assert_eq!(reviewed.state, "reviewed");
    assert!(!reviewed.reviewed_by.is_empty());

    let audit = service.audit_recent(100).unwrap();
    let actions: Vec<&str> = audit
        .iter()
        .filter(|entry| entry.subject_type == "candidate_interview")
        .map(|entry| entry.action.as_str())
        .collect();
    for expected in [
        "candidate_interview.created",
        "candidate_interview.approved",
        "candidate_interview.sent",
        "candidate_interview.opened",
        "candidate_interview.started",
        "candidate_interview.answered",
        "candidate_interview.submitted",
        "candidate_interview.reviewed",
    ] {
        assert!(
            actions.contains(&expected),
            "missing audit {expected}: {actions:?}"
        );
    }
    // No audit payload leaks the raw token.
    for entry in &audit {
        if entry.subject_type == "candidate_interview" {
            assert!(!entry.payload.to_string().contains(&invite.invite_token));
        }
    }
    // Candidate id link stays on the record.
    drop(candidate);
}

#[test]
fn expired_interview_returns_410_and_withdrawn_consent_blocks_creation() {
    use hragents_core::compliance::{ConsentPurpose, SubjectType};
    let mut service = setup();
    let (candidate, application) = candidate(&mut service);
    let draft = service
        .create_candidate_interview(input(application.id))
        .unwrap();
    service.approve_candidate_interview(&draft.id).unwrap();
    let invite = service.send_candidate_interview(&draft.id).unwrap();
    let runtime = PortalRuntime::default();

    // Force expiry by rewinding the stored expiry timestamp.
    let mut record = service
        .store()
        .candidate_interview_record(&draft.id)
        .unwrap()
        .unwrap();
    record.expires_at = 1;
    service
        .store_mut()
        .save_candidate_interview_record(&record)
        .unwrap();

    let get_url = format!("/api/candidate-interview?token={}", invite.invite_token);
    let response = dispatch_portal(Some(&mut service), &runtime, "GET", &get_url, None, b"");
    assert_eq!(response.status, 410, "{}", response.body);
    assert_eq!(body_json(&response)["code"], "E_INTERVIEW_EXPIRED");

    // Withdrawn consent blocks creating a new session.
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.id.to_string(),
            "kandidat menarik persetujuan pemrosesan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    let err = service
        .create_candidate_interview(input(application.id))
        .unwrap_err();
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");
}

#[test]
fn candidate_erasure_sweeps_interviews_messaging_outbox_and_opt_outs() {
    use hragents_core::Role;
    use hragents_core::compliance::SubjectType;
    use hragents_core::messaging::MessagingOutboxEntry;
    const PW2: &str = "second operator password";
    let mut service = setup();
    service.reauth(PW).unwrap();
    service
        .create_operator("dika", "dika", PW2, Role::HrOperator)
        .unwrap();
    let job = service.create_job("Barista", "Operasional").unwrap();
    let (cand, application) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Dewi Kartika".into(),
            email: Some("dewi@example.com".into()),
            phone: Some("081200009999".into()),
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    let draft = service
        .create_candidate_interview(input(application.id))
        .unwrap();
    service.approve_candidate_interview(&draft.id).unwrap();
    service.send_candidate_interview(&draft.id).unwrap();

    let mut entry = MessagingOutboxEntry::new(
        "twilio",
        "whatsapp",
        "+6281200009999",
        "recruitment",
        "Pesan uji penghapusan data.",
        "automation",
        hragents_core::time::UtcInstant::now(),
    );
    entry.candidate_id = Some(cand.id);
    entry.application_id = Some(application.id);
    service
        .store_mut()
        .save_messaging_outbox_entry(&entry)
        .unwrap();
    service
        .apply_inbound_messaging_keyword("whatsapp", "081200009999", "STOP")
        .unwrap();
    assert!(
        service
            .store()
            .messaging_opted_out("whatsapp", "+6281200009999")
            .unwrap()
    );

    let request = service
        .create_erasure_request(
            SubjectType::Candidate,
            &cand.id.to_string(),
            "candidate exercised their right to erasure",
        )
        .unwrap();
    service.logout().ok();
    service.login("dika", PW2).unwrap();
    service.reauth(PW2).unwrap();
    service.approve_erasure(request.id).unwrap();
    service.reauth(PW2).unwrap();
    service.execute_erasure(request.id).unwrap();

    assert!(service.candidate(cand.id).is_err());
    assert!(
        service
            .store()
            .candidate_interview_record(&draft.id)
            .unwrap()
            .is_none(),
        "interview session row must be swept by candidate erasure"
    );
    assert!(
        service
            .store()
            .candidate_interview_by_token_hash("any")
            .unwrap()
            .is_none()
    );
    assert!(
        service.list_messaging_outbox(Some(50)).unwrap().is_empty(),
        "messaging outbox rows for the erased candidate must be swept"
    );
    assert!(
        !service
            .store()
            .messaging_opted_out("whatsapp", "+6281200009999")
            .unwrap(),
        "opt-out rows holding the erased phone number must be swept"
    );
}
