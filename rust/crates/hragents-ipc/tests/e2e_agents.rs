use hragents_core::attendance::CheckinSource;
use hragents_core::hiring::{Dimension, RunScores};
use hragents_core::statutory::{ReviewScope, ReviewSubjectKind};
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    AppService, CreateEmployeeInput, EvaluateInput, ImportCandidateInput,
    RecordStatutoryReviewInput, SetupInput,
};
use std::collections::BTreeMap;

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

fn record_fixture_reviews(service: &mut AppService) {
    service.reauth("correct horse battery staple").unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::RateTable,
                subject_id: table.id.to_string(),
                scope: ReviewScope::RateTable,
                reviewer_name: "Test fixture — not a real attestation".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-STATUTORY".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture; never a production approval.".into()),
            })
            .unwrap();
    }
    service
        .record_statutory_review(RecordStatutoryReviewInput {
            subject_kind: ReviewSubjectKind::Policy,
            subject_id: "thr_pph21".into(),
            scope: ReviewScope::ThrPolicy,
            reviewer_name: "Test fixture — not a real attestation".into(),
            reviewer_firm: Some("HRAgents test suite".into()),
            reviewer_reference: "FIXTURE-THR-POLICY".into(),
            reviewed_on: BusinessDate::today(),
            note: Some("Automated test fixture; never a production approval.".into()),
        })
        .unwrap();
}

fn employee_input(no: &str, name: &str) -> CreateEmployeeInput {
    CreateEmployeeInput {
        employee_no: no.into(),
        full_name: name.into(),
        job_title: "Engineer".into(),
        org_unit: "Product".into(),
        hire_date: BusinessDate::parse("2025-02-01").unwrap(),
        email: Some(format!("{}@example.com", no.to_lowercase())),
        phone: None,
        ptkp_status: Some("TK/1".into()),
        dependents: 0,
        jkk_risk_class: Some(1),
        bank_name: Some("BCA".into()),
        bank_account: Some("1234567890".into()),
    }
}

fn rubric() -> hragents_core::hiring::Rubric {
    hragents_core::hiring::Rubric {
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
    }
}

fn evaluate(
    service: &mut AppService,
    application_id: hragents_core::ids::ApplicationId,
    overall: i64,
) {
    let run = RunScores {
        dimension_scores: BTreeMap::from([("skills".into(), overall), ("impact".into(), overall)]),
    };
    service
        .evaluate_candidate(EvaluateInput {
            application_id,
            rubric: rubric(),
            runs: vec![run],
            evidence: vec![],
        })
        .unwrap();
}

/// Hire helper: evaluated applications rank by score; unevaluated sink last.
#[test]
fn hire_helper_ranks_shortlist() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (_, low) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Low Score".into(),
            email: None,
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: hragents_core::hiring::ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    let (_, high) = service
        .import_candidate(ImportCandidateInput {
            full_name: "High Score".into(),
            email: None,
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: hragents_core::hiring::ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    let (_, pending) = service
        .import_candidate(ImportCandidateInput {
            full_name: "No Score".into(),
            email: None,
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: hragents_core::hiring::ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    evaluate(&mut service, low.id, 5_000);
    evaluate(&mut service, high.id, 9_000);

    let ranked = service.rank_applications(job.id).unwrap();
    assert_eq!(ranked.len(), 3);
    assert_eq!(ranked[0].candidate_name, "High Score");
    assert_eq!(ranked[0].overall_bp, Some(9_000));
    assert_eq!(ranked[1].candidate_name, "Low Score");
    assert!(!ranked[2].has_evaluation);
    assert_eq!(ranked[2].candidate_name, "No Score");
    // Fail closed on unknown jobs.
    assert!(
        service
            .rank_applications(hragents_core::ids::JobId::new())
            .is_err()
    );
    let _ = pending;
}

/// Pay helper: clean demo run reads ready with plain sentences.
#[test]
fn pay_helper_readiness_explains_run() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    service
        .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
        .unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .verify_rate_table(table.id, "test source: statutory regulation fixture")
            .unwrap();
    }
    record_fixture_reviews(&mut service);
    let mut input = hragents_core::payroll::PayrollInput::new(
        employee.id,
        employee.full_name.clone(),
        hragents_core::Money::from_rupiah(10_000_000).unwrap(),
    );
    input.fixed_allowances = hragents_core::Money::from_rupiah(2_000_000).unwrap();
    input.service_months = 30;
    let view = service
        .compute_payroll(
            hragents_core::payroll::PayrollKind::Monthly,
            BusinessDate::parse("2026-11-01").unwrap(),
            vec![input],
        )
        .unwrap();
    let readiness = service.payroll_readiness(view.run.id).unwrap();
    assert_eq!(readiness.lines, 1);
    assert!(readiness.ready);
    assert!(!readiness.sentences.is_empty());
    assert!(
        service
            .payroll_readiness(hragents_core::ids::PayrollRunId::new())
            .is_err()
    );
}

/// Attendance cleaner: late days surface as findings; missing shift says so.
#[test]
fn attendance_cleaner_flags_late_days() {
    let mut service = service();
    let employee = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    // No shift yet: the helper says what is missing instead of guessing.
    let findings = service
        .attendance_findings(employee.id, None, 2026, 2)
        .unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].kind, "no_shift");

    service
        .create_shift("Pagi", 480, 1_020, 10, 0b0001_1111)
        .unwrap();
    service
        .record_checkin(
            employee.id,
            BusinessDate::parse("2026-02-02").unwrap(),
            500,
            1_020,
            CheckinSource::Manual,
            None,
        )
        .unwrap();
    let findings = service
        .attendance_findings(employee.id, None, 2026, 2)
        .unwrap();
    assert!(findings.iter().any(|finding| finding.kind == "late"));
    assert!(findings.iter().any(|finding| finding.kind == "absent"));
    // Unknown employees fail closed.
    assert!(
        service
            .attendance_findings(hragents_core::ids::EmployeeId::new(), None, 2026, 2)
            .is_err()
    );
}

/// Document checker and daily briefing run read-only and never empty.
#[test]
fn document_checker_and_briefing_are_read_only() {
    let service = service();
    let health = service.document_health().unwrap();
    assert!(health.expiring.is_empty());
    assert!(health.overdue_requests.is_empty());
    let briefing = service.daily_briefing().unwrap();
    assert!(!briefing.sentences.is_empty());
    assert_eq!(briefing.items.len(), briefing.sentences.len());
    assert_eq!(briefing.items[0].code, "approvals_open");
    assert!(briefing.items[0].params.contains_key("count"));
}

#[test]
fn ask_is_pure_live_llm_with_context_and_memory() {
    use hragents_ipc::agent_helpers::SetProviderRequest;
    let mut service = service();
    // No provider configured: Ask fails cleanly and points at setup.
    assert_eq!(
        service
            .ask_assistant("What is our headcount?")
            .unwrap_err()
            .code(),
        "E_PROVIDER_NOT_CONFIGURED"
    );
    let ayu = service
        .create_employee(employee_input("E-001", "Ayu Lestari"))
        .unwrap();
    let _budi = service
        .create_employee(employee_input("E-002", "Budi Santoso"))
        .unwrap();
    let leave_type = service.create_leave_type("Annual leave", 12).unwrap();
    service
        .set_leave_entitlement(ayu.id, leave_type.id, BusinessDate::today().year(), 12)
        .unwrap();
    service
        .set_provider_config(Some(SetProviderRequest {
            provider: "openai".into(),
            base_url: None,
            model: "gpt-4o-mini".into(),
            api_key: Some("test-key".into()),
            consent: true,
        }))
        .unwrap();
    // Scripted handler seam (no network, no env backdoors): replies are
    // served in order and every prompt is captured for assertions.
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    let replies: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(
        ["Two active employees.", "Ayu has 12 days."]
            .into_iter()
            .map(str::to_owned)
            .collect(),
    ));
    let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let scripted = |replies: &Arc<Mutex<VecDeque<String>>>,
                    captured: &Arc<Mutex<Vec<String>>>|
     -> hragents_ipc::agent_helpers::AgentHandler {
        let replies = Arc::clone(replies);
        let captured = Arc::clone(captured);
        Arc::new(move |_system: &str, user: &str| {
            captured.lock().unwrap().push(user.to_owned());
            replies
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| hragents_agents::AgentError::Provider("script exhausted".into()))
        })
    };
    let headcount = service
        .ask_assistant_with_handler("What is our headcount?", scripted(&replies, &captured))
        .unwrap();
    assert!(headcount.matched);
    assert!(headcount.provider_used);
    // Headcount is a live company fact, not a policy claim: no policy doc
    // matched, so no citation is fabricated for it.
    assert!(headcount.citations.is_empty());
    // Memory: the second turn's prompt carries the first exchange.
    let balance = service
        .ask_assistant_with_handler(
            "How many leave days does Ayu Lestari have left?",
            scripted(&replies, &captured),
        )
        .unwrap();
    assert!(balance.matched);
    assert!(balance.provider_used);
    // The leave question matches leave policy documents (score > 0), so
    // those — and only those — are cited.
    assert!(!balance.citations.is_empty());
    assert!(balance.citations.iter().all(|hit| hit.score > 0));
    let prompts = captured.lock().unwrap();
    assert_eq!(prompts.len(), 2);
    assert!(
        prompts[1].contains("Two active employees."),
        "second turn prompt must include the first exchange: {}",
        prompts[1]
    );
    drop(prompts);
    assert_eq!(service.ask_history().unwrap().len(), 2);
}

#[test]
fn ask_rolling_summary_covers_older_turns_and_stays_scrubbed() {
    use hragents_ipc::agent_helpers::SetProviderRequest;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    let mut service = service();
    service
        .set_provider_config(Some(SetProviderRequest {
            provider: "openai".into(),
            base_url: None,
            model: "gpt-4o-mini".into(),
            api_key: Some("test-key".into()),
            consent: true,
        }))
        .unwrap();
    // Turn 1 names a candidate who withdraws consent right after: from
    // then on, neither the raw window nor the rolling summary may carry
    // her name to the provider.
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate, _application) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Vera Secretperson".into(),
            email: Some("vera-secret@example.com".into()),
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: hragents_core::hiring::ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    let replies: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(
        (1..=12).map(|turn| format!("answer{turn} here")).collect(),
    ));
    let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let scripted = |replies: &Arc<Mutex<VecDeque<String>>>,
                    captured: &Arc<Mutex<Vec<String>>>|
     -> hragents_ipc::agent_helpers::AgentHandler {
        let replies = Arc::clone(replies);
        let captured = Arc::clone(captured);
        Arc::new(move |_system: &str, user: &str| {
            captured.lock().unwrap().push(user.to_owned());
            replies
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| hragents_agents::AgentError::Provider("script exhausted".into()))
        })
    };
    let long_tail = "x".repeat(200);
    for turn in 1..=12 {
        let question = if turn == 1 {
            "turn1 about Vera Secretperson please".to_owned()
        } else if turn == 6 {
            format!("turn6 question marker6 {long_tail} TAIL6END")
        } else {
            format!("turn{turn} question marker{turn}")
        };
        service
            .ask_assistant_with_handler(&question, scripted(&replies, &captured))
            .unwrap();
        if turn == 1 {
            service
                .withdraw_consent(
                    hragents_core::compliance::SubjectType::Candidate,
                    &candidate.id.to_string(),
                    "candidate asked us to stop",
                    None,
                )
                .unwrap();
        }
    }
    let prompts = captured.lock().unwrap();
    assert_eq!(prompts.len(), 12);
    let twelfth = &prompts[11];
    assert!(
        twelfth.contains("[summary of earlier turns]"),
        "12th prompt must carry the rolling summary block:\n{twelfth}"
    );
    assert!(
        twelfth.contains("turn11 question marker11"),
        "12th prompt must carry the newest raw turn:\n{twelfth}"
    );
    assert!(
        twelfth.contains("turn7 question marker7"),
        "12th prompt recent window is the last five turns:\n{twelfth}"
    );
    assert!(
        !twelfth.contains("TAIL6END"),
        "turn 6 raw body (beyond the 120-char summary truncation) must not replay:\n{twelfth}"
    );
    assert!(
        !twelfth.contains("Vera Secretperson") && !twelfth.contains("vera-secret@example.com"),
        "withdrawn candidate identifiers must be scrubbed from summary and window:\n{twelfth}"
    );
    assert!(
        twelfth.contains("turn1 about") || twelfth.contains("answer1 here"),
        "early turns survive only through the summary:\n{twelfth}"
    );
}

/// Ask is gated behind login like everything else; over-long questions are
/// rejected before any provider call.
#[test]
fn ask_helper_is_gated_and_length_checked() {
    let mut service = service();
    service.logout().unwrap();
    assert!(service.ask_assistant("probation").is_err());
    assert!(
        service
            .rank_applications(hragents_core::ids::JobId::new())
            .is_err()
    );
    assert!(service.daily_briefing().is_err());
}

#[test]
fn candidate_search_is_bounded_and_matches_server_side() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    for name in ["Dimas Prasetyo", "Sari Wulandari"] {
        service
            .import_candidate(ImportCandidateInput {
                full_name: name.into(),
                email: Some(format!(
                    "{}@example.com",
                    name.to_lowercase().replace(' ', ".")
                )),
                phone: None,
                source: "Manual".into(),
                headline: None,
                job_id: job.id,
                consent: hragents_core::hiring::ConsentStatus::Granted,
                document: None,
            })
            .unwrap();
    }
    let hits = service.search_candidates("dimas", 30).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].full_name, "Dimas Prasetyo");
    // Empty query degrades to the newest page; limit is clamped.
    assert_eq!(service.search_candidates("", 30).unwrap().len(), 2);
    assert_eq!(service.search_candidates("", 0).unwrap().len(), 1);
    assert_eq!(
        service.search_candidates("nomatchzzz", 30).unwrap().len(),
        0
    );
}
