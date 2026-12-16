//! AI-assisted interview e2e: offline guide → transcript → human-only
//! scorecard → deterministic aggregate → confirmed summary, with consent,
//! stage, fabricated-quote, and lockdown gates exercised negatively first.

use hragents_core::compliance::{ConsentPurpose, SubjectType};
use hragents_core::hiring::{ConsentStatus, Dimension, Rubric};
use hragents_core::interview::{ScorecardRating, TranscriptEvidence};
use hragents_ipc::{AppService, ImportCandidateInput, SetupInput};

const PW: &str = "correct horse battery staple";

fn service() -> (
    AppService,
    hragents_core::ids::ApplicationId,
    hragents_core::ids::CandidateId,
) {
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
    service
        .save_job_rubric(
            job.id,
            Rubric {
                id: "backend-v1".into(),
                name: "Backend".into(),
                dimensions: vec![
                    Dimension {
                        key: "skills".into(),
                        label: "Skills".into(),
                        weight_bp: 6_000,
                    },
                    Dimension {
                        key: "impact".into(),
                        label: "Impact".into(),
                        weight_bp: 4_000,
                    },
                ],
                merit_floor_bp: 6_000,
                sigma_limit_bp: 500,
            },
        )
        .unwrap();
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
    (service, candidate.1.id, candidate.0.id)
}

fn to_interview(service: &mut AppService, application_id: hragents_core::ids::ApplicationId) {
    for stage in ["screening", "review", "interview"] {
        service.advance_application(application_id, stage).unwrap();
    }
    // DAA gate: user-interview approval must be approved before sessions.
    let daa = service
        .request_user_interview(application_id, "mohon review user")
        .unwrap();
    service.reauth(PW).unwrap();
    service
        .decide_approval(&daa.id, true, "disetujui untuk wawancara")
        .unwrap();
}

fn rating(dimension: &str, value: u8, quote: &str) -> ScorecardRating {
    ScorecardRating {
        dimension_key: dimension.into(),
        rating: value,
        rationale: "answered with concrete, specific evidence".into(),
        evidence: vec![TranscriptEvidence {
            dimension_key: dimension.into(),
            span_index: 0,
            quote: quote.into(),
            ai_extracted: false,
        }],
    }
}

const TRANSCRIPT: &str = "Interviewer: Tell me about your migration work.\n\nCandidate: I shipped the payment migration with zero downtime for 40k users.\n\nCandidate: I also wrote the runbook so on-call could roll back in minutes.";

#[test]
fn full_offline_interview_flow_aggregates_and_confirms() {
    let (mut service, application_id, candidate_id) = service();
    to_interview(&mut service, application_id);

    let session = service
        .create_interview_session(application_id, None)
        .unwrap();
    assert_eq!(session.status.as_str(), "scheduled");

    // Offline guide needs no AI consent and stays inside the frozen rubric.
    let view = service.generate_interview_guide(session.id).unwrap();
    let guide = view.session.guide().unwrap();
    assert!(!guide.is_empty());
    let rubric = view.session.rubric().unwrap();
    for question in &guide {
        assert!(
            rubric
                .dimensions
                .iter()
                .any(|d| d.key == question.dimension_key)
        );
    }

    let view = service
        .save_interview_transcript(session.id, TRANSCRIPT, true)
        .unwrap();
    assert!(view.session.transcript_document_id.is_some());

    // Human-only rating with verbatim evidence.
    let dims: Vec<String> = rubric.dimensions.iter().map(|d| d.key.clone()).collect();
    let ratings: Vec<ScorecardRating> = dims
        .iter()
        .map(|d| {
            rating(
                d,
                4,
                "I shipped the payment migration with zero downtime for 40k users.",
            )
        })
        .collect();
    service
        .save_interview_scorecard(session.id, ratings, true)
        .unwrap();

    let view = service.submit_interview(session.id).unwrap();
    assert_eq!(view.aggregate.submitted_scorecards, 1);
    assert!(view.aggregate.flags.contains(&"single_rater".to_owned()));
    assert_eq!(view.aggregate.weighted_average_centi, Some(400));

    // Offline summary is the deterministic aggregate text.
    let view = service.draft_interview_summary(session.id).unwrap();
    let draft = view.session.summary_ai.clone().unwrap();
    assert!(!draft.is_empty());

    let view = service
        .confirm_interview_summary(session.id, &format!("Confirmed debrief: {draft}"))
        .unwrap();
    assert_eq!(view.session.status.as_str(), "debrief_confirmed");

    // Locked: no new scorecards after debrief confirmation.
    let late = service.save_interview_scorecard(
        session.id,
        vec![rating(
            &dims[0],
            5,
            "I shipped the payment migration with zero downtime for 40k users.",
        )],
        true,
    );
    assert!(late.is_err());
    let _ = candidate_id;
}

#[test]
fn interview_gates_block_wrong_stage_fabricated_quotes_and_missing_consent() {
    let (mut service, application_id, candidate_id) = service();

    // Wrong stage: still imported.
    let err = service
        .create_interview_session(application_id, None)
        .unwrap_err();
    assert_eq!(err.code(), "E_INTERVIEW_STAGE");

    to_interview(&mut service, application_id);
    let session = service
        .create_interview_session(application_id, None)
        .unwrap();

    // Transcript requires the recording-consent attestation.
    let err = service
        .save_interview_transcript(session.id, TRANSCRIPT, false)
        .unwrap_err();
    assert_eq!(err.code(), "E_INTERVIEW_RECORDING_CONSENT");

    service
        .save_interview_transcript(session.id, TRANSCRIPT, true)
        .unwrap();

    // Fabricated evidence quote is rejected even though the rating is fine.
    let rubric = service
        .interview_session_view(session.id)
        .unwrap()
        .session
        .rubric()
        .unwrap();
    let fabricated = vec![rating(
        &rubric.dimensions[0].key,
        5,
        "I have never written a line of code in my life at all.",
    )];
    let err = service
        .save_interview_scorecard(session.id, fabricated, true)
        .unwrap_err();
    assert_eq!(err.code(), "E_INTERVIEW_EVIDENCE_QUOTE");

    // Incomplete submission (missing dimensions) is rejected.
    let partial = vec![rating(
        &rubric.dimensions[0].key,
        4,
        "I shipped the payment migration with zero downtime for 40k users.",
    )];
    let err = service
        .save_interview_scorecard(session.id, partial, true)
        .unwrap_err();
    assert_eq!(err.code(), "E_SCORECARD_INCOMPLETE");

    // AI extraction without interview-AI consent is blocked before any
    // provider call (no provider configured either way, consent first).
    let err = service.extract_interview_evidence(session.id).unwrap_err();
    assert_eq!(err.code(), "E_INTERVIEW_AI_CONSENT");

    // Granting AI consent flips only that purpose, not recruitment state.
    service
        .grant_consent(
            SubjectType::Candidate,
            &candidate_id.to_string(),
            ConsentPurpose::InterviewAiProcessing,
            "signed interview form",
        )
        .unwrap();
    let consent = service
        .consent_for_purpose_pub(
            SubjectType::Candidate,
            &candidate_id.to_string(),
            ConsentPurpose::InterviewAiProcessing,
        )
        .unwrap();
    assert!(consent.is_some());
}

#[test]
fn erasure_removes_interview_sessions_and_scorecards() {
    let (mut service, application_id, _candidate_id) = service();
    to_interview(&mut service, application_id);
    let session = service
        .create_interview_session(application_id, None)
        .unwrap();
    service
        .save_interview_transcript(session.id, TRANSCRIPT, true)
        .unwrap();
    let rubric = service
        .interview_session_view(session.id)
        .unwrap()
        .session
        .rubric()
        .unwrap();
    let ratings: Vec<ScorecardRating> = rubric
        .dimensions
        .iter()
        .map(|d| {
            rating(
                &d.key,
                3,
                "I shipped the payment migration with zero downtime for 40k users.",
            )
        })
        .collect();
    service
        .save_interview_scorecard(session.id, ratings, true)
        .unwrap();

    let store = service.store_mut();
    assert_eq!(
        store.list_interview_sessions(application_id).unwrap().len(),
        1
    );
    let sessions = store.list_interview_scorecards(session.id).unwrap();
    assert_eq!(sessions.len(), 1);
    // Full erasure lifecycle removes the session, its scorecards and the
    // transcript blob row.
    let candidate_id = service
        .store()
        .application(application_id)
        .unwrap()
        .candidate_id;
    let request = service
        .create_erasure_request(
            SubjectType::Candidate,
            &candidate_id.to_string(),
            "candidate exercised their right to erasure",
        )
        .unwrap();
    service.approve_erasure(request.id).unwrap();
    service.execute_erasure(request.id).unwrap();
    assert!(
        service
            .store()
            .list_interview_sessions(application_id)
            .unwrap()
            .is_empty()
    );
    assert!(
        service
            .store()
            .list_interview_scorecards(session.id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn replacing_a_transcript_retires_the_previous_document() {
    let (mut service, application_id, candidate_id) = service();
    to_interview(&mut service, application_id);
    let session = service
        .create_interview_session(application_id, None)
        .unwrap();
    service
        .save_interview_transcript(session.id, TRANSCRIPT, true)
        .unwrap();
    let first = service.interview_session_view(session.id).unwrap().session;
    let first_document_id = first.transcript_document_id.unwrap();

    let replacement = "Interviewer: Follow-up on the migration.\n\nCandidate: We rehearsed the rollback twice before launch and kept the old writer warm for a week.";
    let view = service
        .save_interview_transcript(session.id, replacement, true)
        .unwrap();
    let second_document_id = view.session.transcript_document_id.unwrap();
    assert_ne!(first_document_id, second_document_id);

    // The superseded transcript is gone from the vault and the candidate
    // record; the current one is the only interview transcript retained.
    assert!(service.store().document(first_document_id).is_err());
    assert!(service.store().document(second_document_id).is_ok());
    let candidate = service.candidate(candidate_id).unwrap();
    assert!(!candidate.document_ids.contains(&first_document_id));
    assert!(candidate.document_ids.contains(&second_document_id));
    assert_eq!(
        service.read_interview_transcript(session.id).unwrap(),
        replacement
    );
}
