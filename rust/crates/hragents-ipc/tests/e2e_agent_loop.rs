//! End-to-end agent tests: the live loop (scripted model handler, no
//! network), every read tool, every proposal kind validated and executed
//! through `execute_agent_proposal`, consent/self-approval/lock gates, PII
//! egress, and tamper resistance. The full journey — model proposal →
//! server-side Confirm execution → persisted record → audit chain verify —
//! is exercised here, not just the replay seam.

use hragents_core::attendance::CheckinSource;
use hragents_core::hiring::{ConsentStatus, Dimension, Evidence, RunScores};
use hragents_core::statutory::{ReviewScope, ReviewSubjectKind};
use hragents_core::time::BusinessDate;
use hragents_ipc::agent_helpers::SetProviderRequest;
use hragents_ipc::agent_loop::{AgentResult, execute_read_tool, validate_proposal};
use hragents_ipc::{
    AppService, CreateEmployeeInput, EvaluateInput, ImportCandidateInput,
    RecordStatutoryReviewInput, SetupInput,
};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};

const PW: &str = "correct horse battery staple";

fn service() -> AppService {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service
}

fn service_with_provider() -> AppService {
    let mut service = service();
    service
        .set_provider_config(Some(SetProviderRequest {
            provider: "openai".into(),
            base_url: None,
            model: "gpt-4o-mini".into(),
            api_key: Some("CANARYKEY123".into()),
            consent: true,
        }))
        .unwrap();
    service
}

fn employee_input(no: &str, name: &str, bank: &str) -> CreateEmployeeInput {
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
        bank_account: Some(bank.into()),
    }
}

fn add_employee(service: &mut AppService, no: &str, name: &str) -> hragents_core::people::Employee {
    service
        .create_employee(employee_input(no, name, "BANKCANARY999"))
        .unwrap()
}

fn leave_ready(
    service: &mut AppService,
    employee_id: hragents_core::ids::EmployeeId,
) -> hragents_core::leave::LeaveType {
    let leave_type = service.create_leave_type("Annual leave", 12).unwrap();
    service
        .set_leave_entitlement(employee_id, leave_type.id, BusinessDate::today().year(), 12)
        .unwrap();
    leave_type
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

fn add_candidate(
    service: &mut AppService,
    job_id: hragents_core::ids::JobId,
    name: &str,
    consent: ConsentStatus,
) -> (
    hragents_core::hiring::Candidate,
    hragents_core::hiring::Application,
) {
    service
        .import_candidate(ImportCandidateInput {
            full_name: name.into(),
            email: Some("canary-candidate@example.com".into()),
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id,
            consent,
            document: None,
        })
        .unwrap()
}

fn evaluate(
    service: &mut AppService,
    application_id: hragents_core::ids::ApplicationId,
    overall: i64,
    with_evidence: bool,
) {
    // Evidence must cite a real stored document owned by the candidate.
    let application = service.store().application(application_id).unwrap();
    let document = service
        .upload_document(
            hragents_core::people::DocumentOwnerType::Candidate,
            &application.candidate_id.to_string(),
            "cv.txt",
            "text/plain",
            b"Built SQL reporting pipelines for finance.".to_vec(),
        )
        .unwrap();
    let run = RunScores {
        dimension_scores: BTreeMap::from([("skills".into(), overall), ("impact".into(), overall)]),
    };
    let evidence = if with_evidence {
        vec![Evidence {
            dimension: "skills".into(),
            quote: "Built SQL reporting pipelines for finance.".into(),
            source_document_id: document.id,
            confidence_bp: 8_000,
            page: None,
        }]
    } else {
        vec![]
    };
    service
        .evaluate_candidate(EvaluateInput {
            application_id,
            rubric: rubric(),
            runs: vec![run],
            evidence,
        })
        .unwrap();
}

/// A scripted model: queued replies, captured prompts. This drives the real
/// loop (parse → tools → validate → budget) with no network.
type CapturedPrompts = Arc<Mutex<Vec<String>>>;

fn scripted(
    replies: Vec<Result<String, String>>,
) -> (
    hragents_ipc::agent_helpers::AgentHandler,
    CapturedPrompts,
    CapturedPrompts,
) {
    let users = Arc::new(Mutex::new(Vec::new()));
    let systems = Arc::new(Mutex::new(Vec::new()));
    let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
    let (users_in, systems_in) = (users.clone(), systems.clone());
    let handler: hragents_ipc::agent_helpers::AgentHandler = Arc::new(move |system, user| {
        systems_in.lock().unwrap().push(system.to_owned());
        users_in.lock().unwrap().push(user.to_owned());
        queue
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(r#"{"final":"(script exhausted)"}"#.into()))
            .map_err(hragents_agents::AgentError::Provider)
    });
    (handler, users, systems)
}

fn tool_reply(name: &str, args: serde_json::Value) -> Result<String, String> {
    Ok(serde_json::json!({"thought": "check", "tool": name, "args": args}).to_string())
}

fn final_reply(text: &str) -> Result<String, String> {
    Ok(serde_json::json!({"thought": "done", "final": text}).to_string())
}

fn audit_actions(service: &AppService, limit: usize) -> Vec<String> {
    service
        .audit_recent(limit)
        .unwrap()
        .into_iter()
        .map(|entry| entry.action)
        .collect()
}

fn run_with_pw(
    service: &mut AppService,
    kind: &str,
    payload: serde_json::Value,
) -> AppResult<String> {
    service.execute_agent_proposal(kind, &payload, Some(PW))
}

type AppResult<T> = hragents_ipc::AppResult<T>;

#[test]
fn loop_tool_then_final_is_grounded_and_writes_nothing() {
    let mut service = service_with_provider();
    let ayu = add_employee(&mut service, "E-001", "Ayu Lestari");
    let _ = ayu;
    let (handler, users, _systems) = scripted(vec![
        tool_reply("company_snapshot", serde_json::json!({})),
        final_reply("We have one active employee."),
    ]);
    let result = service.agent_act_with_handler("How many people do we have?", handler);
    match result.unwrap() {
        AgentResult::Reply { body, citations } => {
            assert!(body.contains("one active employee"), "body: {body}");
            assert!(
                citations.iter().any(|c| c.slug == "local-records"),
                "tool-assisted answers cite local records"
            );
        }
        other => panic!("expected reply, got {other:?}"),
    }
    let prompts = users.lock().unwrap();
    assert_eq!(prompts.len(), 2);
    assert!(
        prompts[1].contains("\"active_employees\":1"),
        "second turn must see the tool result; prompts: {prompts:?}"
    );
    // agent_act itself writes no domain records: only the ask audit receipt.
    let actions = audit_actions(&service, 50);
    assert!(actions.iter().any(|a| a == "ask.provider_used"));
    assert!(!actions.iter().any(|a| a.contains("leave.recorded")));
}

#[test]
fn loop_tool_error_is_fed_back_and_recovers() {
    let mut service = service_with_provider();
    let (handler, users, _systems) = scripted(vec![
        tool_reply("rank", serde_json::json!({"job_id": "bogus-id"})),
        final_reply("I could not rank that job."),
    ]);
    let result = service
        .agent_act_with_handler("Who is top?", handler)
        .unwrap();
    assert!(matches!(result, AgentResult::Reply { .. }));
    let prompts = users.lock().unwrap();
    assert!(
        prompts[1].contains("Tool rank failed: E_AGENT_TOOL"),
        "tool error must reach the model; got: {}",
        prompts[1]
    );
}

#[test]
fn loop_budget_spent_instruction_arrives_before_final_turn() {
    let mut service = service_with_provider();
    let replies: Vec<_> = (0..10)
        .map(|_| tool_reply("company_snapshot", serde_json::json!({})))
        .collect();
    let (handler, users, _systems) = scripted(replies);
    let error = service
        .agent_act_with_handler("Loop forever please", handler)
        .unwrap_err();
    assert!(
        error.to_string().contains("could not finish"),
        "got: {error}"
    );
    let prompts = users.lock().unwrap();
    // 4 tool calls executed, 5th model call carries the budget instruction
    // and its tool call is refused cleanly.
    assert_eq!(prompts.len(), 5, "prompts: {}", prompts.len());
    assert!(
        prompts[4].contains("Tool budget spent"),
        "last prompt: {}",
        prompts[4]
    );
    // The failed turn still leaves its error receipt (token accounting
    // must not lose spend on failure paths).
    let history = service.ask_history().unwrap();
    assert_eq!(history.len(), 1);
    assert!(
        history[0].answer.contains("could not finish"),
        "{history:?}"
    );
}

#[test]
fn loop_proposal_is_validated_canonical_and_hash_audited() {
    let mut service = service_with_provider();
    let ayu = add_employee(&mut service, "E-001", "Ayu Lestari");
    let leave_type = leave_ready(&mut service, ayu.id);
    let proposal = serde_json::json!({
        "thought": "record it",
        "proposal": {
            "kind": "record_leave",
            "title": "Record leave",
            "summary": "Annual leave next week.",
            "payload": {
                "employee_id": ayu.id.to_string(),
                "employee_name": "SPOOFED NAME",
                "leave_type_id": leave_type.id.to_string(),
                "start_date": "2026-03-02",
                "end_date": "2026-03-04",
                "reason": "Family matter"
            }
        }
    })
    .to_string();
    let (handler, _users, _systems) = scripted(vec![Ok(proposal)]);
    let result = service
        .agent_act_with_handler("Record annual leave for Ayu", handler)
        .unwrap();
    match result {
        AgentResult::Proposal { proposal } => {
            assert!(
                proposal.missing.is_empty(),
                "missing: {:?}",
                proposal.missing
            );
            assert_eq!(
                proposal.payload["employee_name"], "Ayu Lestari",
                "server-resolved name wins over model-supplied display text"
            );
            assert_eq!(proposal.payload["days_x2"], 6);
            assert!(!proposal.requires_reauth);
        }
        other => panic!("expected proposal, got {other:?}"),
    }
    let recent = service.audit_recent(10).unwrap();
    let receipt = recent
        .iter()
        .find(|entry| entry.action == "ask.provider_used")
        .expect("provider receipt");
    assert_eq!(receipt.payload["proposal_kind"], "record_leave");
    assert!(
        receipt.payload["proposal_payload_sha256"]
            .as_str()
            .is_some_and(|h| h.len() == 64),
        "payload hash recorded: {}",
        receipt.payload
    );
    // Nothing was written by the turn itself.
    assert!(
        service
            .store()
            .list_leave_requests(None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn proposals_persist_pending_execute_and_cancel_across_history() {
    let mut service = service_with_provider();
    let ayu = add_employee(&mut service, "E-001", "Ayu Lestari");
    let leave_type = leave_ready(&mut service, ayu.id);
    let envelope = || {
        serde_json::json!({
            "proposal": {
                "kind": "record_leave",
                "title": "ignored",
                "summary": "ignored",
                "payload": {
                    "employee_id": ayu.id.to_string(),
                    "leave_type_id": leave_type.id.to_string(),
                    "start_date": "2026-03-02",
                    "end_date": "2026-03-04",
                    "reason": "Family matter"
                }
            }
        })
        .to_string()
    };

    // 1) Propose: the turn returns a durable proposal id and history
    //    rehydrates the identical pending card.
    let (handler, _u, _s) = scripted(vec![Ok(envelope())]);
    let (kind, payload, proposal_id) = match service
        .agent_act_with_handler("Record annual leave for Ayu", handler)
        .unwrap()
    {
        AgentResult::Proposal { proposal } => {
            assert!(proposal.missing.is_empty());
            (
                proposal.kind.clone(),
                proposal.payload.clone(),
                proposal.proposal_id.clone().expect("persisted id"),
            )
        }
        other => panic!("expected proposal, got {other:?}"),
    };
    let history = service.ask_history().unwrap();
    assert_eq!(history.len(), 1);
    let persisted = history[0].proposal.as_ref().expect("proposal persisted");
    assert_eq!(persisted.id, proposal_id);
    assert_eq!(persisted.status, "pending");
    assert_eq!(persisted.kind, "record_leave");
    assert_eq!(persisted.payload, payload);

    // 2) Execute claim-bound by persisted id: history now shows the same
    //    proposal as executed with the done line as its resolution, and a
    //    replay of the same id is refused instead of executing twice.
    let done = service
        .execute_agent_proposal_by_id(&proposal_id, None)
        .unwrap();
    let history = service.ask_history().unwrap();
    let persisted = history[0].proposal.as_ref().unwrap();
    assert_eq!(persisted.status, "executed");
    assert_eq!(persisted.resolution.as_deref(), Some(done.as_str()));
    let replay = service
        .execute_agent_proposal_by_id(&proposal_id, None)
        .unwrap_err();
    assert_eq!(replay.code(), "E_AGENT_PROPOSAL");
    assert_eq!(
        service
            .ask_proposal_cancel(&proposal_id)
            .unwrap_err()
            .code(),
        "E_ASK_PROPOSAL_STATE"
    );
    let _ = (&kind, &payload);

    // 3) A fresh proposal can be cancelled durably; a second cancel is
    //    a named state error, not a silent no-op.
    let (handler, _u, _s) = scripted(vec![Ok(envelope())]);
    let second_id = match service
        .agent_act_with_handler("Record annual leave for Ayu again", handler)
        .unwrap()
    {
        AgentResult::Proposal { proposal } => proposal.proposal_id.expect("persisted id"),
        other => panic!("expected proposal, got {other:?}"),
    };
    service.ask_proposal_cancel(&second_id).unwrap();
    let history = service.ask_history().unwrap();
    let cancelled = history
        .iter()
        .filter_map(|turn| turn.proposal.as_ref())
        .find(|proposal| proposal.id == second_id)
        .expect("cancelled proposal in history");
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(
        service.ask_proposal_cancel(&second_id).unwrap_err().code(),
        "E_ASK_PROPOSAL_STATE"
    );
}

/// A proposal belongs to the operator whose conversation carries it:
/// another operator can neither execute nor cancel it by id.
#[test]
fn proposals_are_scoped_to_the_owning_operator() {
    let mut service = service_with_provider();
    let ayu = add_employee(&mut service, "E-001", "Ayu Lestari");
    let leave_type = leave_ready(&mut service, ayu.id);
    let envelope = serde_json::json!({
        "proposal": {
            "kind": "record_leave",
            "title": "ignored",
            "summary": "ignored",
            "payload": {
                "employee_id": ayu.id.to_string(),
                "leave_type_id": leave_type.id.to_string(),
                "start_date": "2026-03-02",
                "end_date": "2026-03-04",
                "reason": "Family matter"
            }
        }
    })
    .to_string();
    let (handler, _u, _s) = scripted(vec![Ok(envelope)]);
    let proposal_id = match service
        .agent_act_with_handler("Record annual leave for Ayu", handler)
        .unwrap()
    {
        AgentResult::Proposal { proposal } => proposal.proposal_id.expect("persisted id"),
        other => panic!("expected proposal, got {other:?}"),
    };

    service.reauth(PW).unwrap();
    service
        .create_operator(
            "budi",
            "Budi",
            "second operator password",
            hragents_core::Role::HrOperator,
        )
        .unwrap();
    service.logout().unwrap();
    service.login("budi", "second operator password").unwrap();
    assert_eq!(
        service
            .execute_agent_proposal_by_id(&proposal_id, None)
            .unwrap_err()
            .code(),
        "E_NOT_FOUND"
    );
    assert_eq!(
        service
            .ask_proposal_cancel(&proposal_id)
            .unwrap_err()
            .code(),
        "E_NOT_FOUND"
    );

    // The owner can still execute it afterwards.
    service.logout().unwrap();
    service.login("rina", PW).unwrap();
    assert!(
        service
            .execute_agent_proposal_by_id(&proposal_id, None)
            .is_ok()
    );
}

#[test]
fn loop_provider_error_is_redacted_and_empty_final_errors() {
    let mut service = service_with_provider();
    let (handler, _u, _s) = scripted(vec![
        Err("gateway exploded with CANARYKEY123 inside".into()),
    ]);
    let error = service
        .agent_act_with_handler("anything", handler)
        .unwrap_err();
    let text = error.to_string();
    assert!(
        !text.contains("CANARYKEY123"),
        "key must be redacted: {text}"
    );
    assert!(text.contains("[redacted]"), "got: {text}");

    let (handler, _u, _s) = scripted(vec![Ok(r#"{"final":"   "}"#.into())]);
    let error = service
        .agent_act_with_handler("anything", handler)
        .unwrap_err();
    assert!(error.to_string().contains("empty"), "got: {error}");
}

#[test]
fn ask_with_handler_recovers_after_error_and_redacts() {
    let mut service = service_with_provider();
    let (handler, _u, _s) = scripted(vec![
        Err("nope CANARYKEY123".into()),
        Ok("Hello, two employees.".into()),
    ]);
    let error = service
        .ask_assistant_with_handler("headcount?", handler.clone())
        .unwrap_err();
    assert!(!error.to_string().contains("CANARYKEY123"));
    let ok = service
        .ask_assistant_with_handler("headcount?", handler)
        .unwrap();
    assert_eq!(ok.body, "Hello, two employees.");
    // Both turns persist: the failed call leaves an audited error receipt
    // (with its usage), the successful one the answer.
    assert_eq!(service.ask_history().unwrap().len(), 2);
}

#[test]
fn agent_gates_lock_length_and_configuration() {
    // Not configured: handler never called.
    let mut bare = service();
    let (handler, users, _s) = scripted(vec![final_reply("hi")]);
    let error = bare.agent_act_with_handler("hi", handler).unwrap_err();
    assert_eq!(error.code(), "E_PROVIDER_NOT_CONFIGURED");
    assert!(
        users.lock().unwrap().is_empty(),
        "no model call without config"
    );

    let mut service = service_with_provider();
    add_employee(&mut service, "E-001", "Ayu Lestari");
    // Over-long question: refused before any provider call.
    let (handler, users, _s) = scripted(vec![final_reply("hi")]);
    let long = "x".repeat(4_001);
    let error = service.agent_act_with_handler(&long, handler).unwrap_err();
    assert_eq!(error.code(), "E_ASK_LENGTH");
    assert!(users.lock().unwrap().is_empty());

    // Locked session: tools, turns, and execution all fail closed.
    service.lock().unwrap();
    let (handler, users, _s) = scripted(vec![final_reply("hi")]);
    assert!(service.agent_act_with_handler("hi", handler).is_err());
    assert!(users.lock().unwrap().is_empty());
    assert!(execute_read_tool(&mut service, "company_snapshot", &serde_json::json!({})).is_err());
    assert!(
        service
            .execute_agent_proposal(
                "create_job",
                &serde_json::json!({"title": "X", "org_unit": "Y"}),
                Some(PW)
            )
            .is_err()
    );
    match service.unlock(PW) {
        Ok(_) => {}
        Err(error) => panic!("unlock failed: {error}"),
    }
    assert!(execute_read_tool(&mut service, "company_snapshot", &serde_json::json!({})).is_ok());
}

#[test]
fn long_archive_fixture_reviews_keep_payroll_path_unchanged() {
    // Anchor for the readiness helpers used by agent read tools: a clean
    // fixture run reports ready (mirrors e2e_agents helper coverage).
    let mut service = service();
    let employee = add_employee(&mut service, "E-001", "Ayu Lestari");
    service
        .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
        .unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .verify_rate_table(table.id, "test source: statutory regulation fixture")
            .unwrap();
    }
    service.reauth(PW).unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::RateTable,
                subject_id: table.id.to_string(),
                scope: ReviewScope::RateTable,
                reviewer_name: "Test fixture".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-STATUTORY".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture.".into()),
            })
            .unwrap();
    }
    service
        .record_statutory_review(RecordStatutoryReviewInput {
            subject_kind: ReviewSubjectKind::Policy,
            subject_id: "thr_pph21".into(),
            scope: ReviewScope::ThrPolicy,
            reviewer_name: "Test fixture".into(),
            reviewer_firm: Some("HRAgents test suite".into()),
            reviewer_reference: "FIXTURE-THR-POLICY".into(),
            reviewed_on: BusinessDate::today(),
            note: Some("Automated test fixture.".into()),
        })
        .unwrap();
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
    let out = execute_read_tool(
        &mut service,
        "payroll_readiness",
        &serde_json::json!({"run_id": view.run.id.to_string()}),
    )
    .unwrap();
    assert_eq!(out["ready"], true);
    let _ = CheckinSource::Manual;
}

fn seed_company(
    service: &mut AppService,
) -> (
    hragents_core::people::Employee,
    hragents_core::leave::LeaveType,
    hragents_core::hiring::Job,
) {
    let ayu = add_employee(service, "E-001", "Ayu Lestari");
    let leave_type = leave_ready(service, ayu.id);
    // Five openings: the journey hires through this job (auto-close at zero
    // openings) and still imports candidates afterwards.
    let job = service
        .create_job_detailed("Backend Engineer", "Product", "Jakarta", "full_time", 5)
        .unwrap();
    (ayu, leave_type, job)
}

#[test]
fn every_read_tool_runs_on_a_seeded_service() {
    let mut service = service_with_provider();
    let (ayu, _leave_type, job) = seed_company(&mut service);
    let (candidate, application) = add_candidate(
        &mut service,
        job.id,
        "Dimas Prasetyo",
        ConsentStatus::Granted,
    );
    service
        .set_compensation(hragents_ipc::SetCompensationInput {
            employee_id: ayu.id,
            effective_from: BusinessDate::parse("2025-02-01").unwrap(),
            base_salary: 777_000_001,
            fixed_allowances: 0,
            variable_allowances: 0,
        })
        .unwrap();
    service
        .create_shift("Pagi", 480, 1_020, 10, 0b0001_1111)
        .unwrap();
    service
        .record_checkin(
            ayu.id,
            BusinessDate::parse("2026-02-02").unwrap(),
            485,
            1_020,
            CheckinSource::Manual,
            None,
        )
        .unwrap();

    for stage in ["screening", "review", "interview"] {
        service.advance_application(application.id, stage).unwrap();
    }
    let daa = service
        .request_user_interview(application.id, "mohon review user")
        .unwrap();
    service.reauth(PW).unwrap();
    service
        .decide_approval(&daa.id, true, "disetujui untuk wawancara")
        .unwrap();
    let interview = service
        .create_interview_session(application.id, None)
        .unwrap();
    let today = BusinessDate::today();
    let cases: Vec<(&str, serde_json::Value)> = vec![
        ("company_snapshot", serde_json::json!({})),
        ("list_employees", serde_json::json!({})),
        ("leave_types", serde_json::json!({})),
        (
            "leave_balance",
            serde_json::json!({"employee_id": ayu.id.to_string()}),
        ),
        ("pending_leave", serde_json::json!({})),
        (
            "leave_requests",
            serde_json::json!({"employee_id": ayu.id.to_string()}),
        ),
        ("list_jobs", serde_json::json!({})),
        (
            "applications",
            serde_json::json!({"job_id": job.id.to_string()}),
        ),
        ("rank", serde_json::json!({"job_id": job.id.to_string()})),
        ("payroll_runs", serde_json::json!({})),
        ("payroll_readiness", serde_json::json!({"run_id": "nope"})),
        (
            "attendance",
            serde_json::json!({"employee_id": ayu.id.to_string(), "year": 2026, "month": 2}),
        ),
        ("briefing", serde_json::json!({})),
        ("doc_health", serde_json::json!({})),
        (
            "policy_search",
            serde_json::json!({"query": "annual leave"}),
        ),
        ("today_queue", serde_json::json!({})),
        ("company_report", serde_json::json!({})),
        ("org_tree", serde_json::json!({})),
        (
            "candidate_detail",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        (
            "employee_detail",
            serde_json::json!({"employee_id": ayu.id.to_string()}),
        ),
        (
            "onboarding_status",
            serde_json::json!({"employee_id": ayu.id.to_string()}),
        ),
        (
            "contracts",
            serde_json::json!({"employee_id": ayu.id.to_string()}),
        ),
        ("list_shifts", serde_json::json!({})),
        (
            "list_checkins",
            serde_json::json!({"employee_id": ayu.id.to_string(), "year": 2026, "month": 2}),
        ),
        (
            "leave_calendar",
            serde_json::json!({"year": today.year(), "month": today.month()}),
        ),
        ("schedule_proposals", serde_json::json!({})),
        ("offers", serde_json::json!({})),
        ("messages", serde_json::json!({})),
        ("message_templates", serde_json::json!({})),
        ("document_search", serde_json::json!({"query": ""})),
        ("document_requests", serde_json::json!({})),
        ("goals", serde_json::json!({})),
        ("review_cycles", serde_json::json!({})),
        ("review_assignments", serde_json::json!({})),
        (
            "offboarding_status",
            serde_json::json!({"employee_id": ayu.id.to_string()}),
        ),
        ("compliance_summary", serde_json::json!({})),
        (
            "consent_status",
            serde_json::json!({"subject_type": "candidate", "subject_id": candidate.id.to_string()}),
        ),
        ("rate_table_status", serde_json::json!({})),
        ("statutory_review_status", serde_json::json!({})),
        ("audit_status", serde_json::json!({})),
        ("provider_status", serde_json::json!({})),
        ("list_operators", serde_json::json!({})),
        (
            "payroll_preview_summary",
            serde_json::json!({"year": 2026, "month": 2}),
        ),
        ("annual_summary", serde_json::json!({"year": 2026})),
        (
            "job_rubric",
            serde_json::json!({"job_id": job.id.to_string()}),
        ),
        (
            "feedback_for",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        (
            "interview_sessions",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        (
            "interview_aggregate",
            serde_json::json!({"session_id": interview.id.to_string()}),
        ),
        ("loans", serde_json::json!({})),
        ("notifications_summary", serde_json::json!({})),
        (
            "payroll_run_anomalies",
            serde_json::json!({"run_id": "nope"}),
        ),
        ("candidate_search", serde_json::json!({"query": "dimas"})),
        (
            "evaluation_detail",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        (
            "documents_by_owner",
            serde_json::json!({"owner_type": "candidate", "owner_id": candidate.id.to_string()}),
        ),
        ("complaints", serde_json::json!({})),
        ("portal_punches", serde_json::json!({})),
        ("email_outbox", serde_json::json!({})),
        (
            "fad_report",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        (
            "dck_report",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        (
            "assessments",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        (
            "recommendation",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
    ];
    assert_eq!(
        cases.len(),
        hragents_ipc::agent_loop::READ_TOOLS.len(),
        "matrix must cover every read tool"
    );
    for (name, args) in &cases {
        if *name == "payroll_readiness" || *name == "payroll_run_anomalies" {
            // No run exists in this fixture (the happy path is covered by
            // long_archive_fixture_reviews_keep_payroll_path_unchanged);
            // a bogus id must fail closed as a tool error, not a panic.
            let error = execute_read_tool(&mut service, name, args).unwrap_err();
            assert_eq!(error.code(), "E_AGENT_TOOL", "tool {name}");
            continue;
        }
        if *name == "annual_summary" {
            // Without a verified annual table the deterministic service
            // refuses; the tool must surface that refusal, not invent totals.
            assert!(
                execute_read_tool(&mut service, name, args).is_err(),
                "tool {name} must refuse without a verified annual table"
            );
            continue;
        }
        let out = execute_read_tool(&mut service, name, args)
            .unwrap_or_else(|error| panic!("tool {name} failed: {error} args={args}"));
        assert!(
            out.is_object() || out.is_array(),
            "tool {name} returned non-container {out}"
        );
    }
    // Bad args fail closed with the agent-tool code, never a panic or a guess.
    for (name, args) in [
        ("leave_balance", serde_json::json!({})),
        ("rank", serde_json::json!({"job_id": "nope"})),
        (
            "candidate_detail",
            serde_json::json!({"application_id": "nope"}),
        ),
        ("payroll_readiness", serde_json::json!({"run_id": "nope"})),
        ("teleport", serde_json::json!({})),
    ] {
        let error = execute_read_tool(&mut service, name, &args).unwrap_err();
        assert_eq!(error.code(), "E_AGENT_TOOL", "tool {name}");
    }
    // Month range is validated by the attendance service itself.
    let month_error = execute_read_tool(
        &mut service,
        "attendance",
        &serde_json::json!({"employee_id": ayu.id.to_string(), "year": 2026, "month": 13}),
    )
    .unwrap_err();
    assert_eq!(month_error.code(), "E_MONTH");
}

#[test]
fn sensitive_fields_never_reach_tool_outputs_or_prompts() {
    let mut service = service_with_provider();
    let (ayu, _leave_type, job) = seed_company(&mut service);
    let (_candidate, application) = add_candidate(
        &mut service,
        job.id,
        "Dimas Prasetyo",
        ConsentStatus::Granted,
    );
    service
        .set_compensation(hragents_ipc::SetCompensationInput {
            employee_id: ayu.id,
            effective_from: BusinessDate::parse("2025-02-01").unwrap(),
            base_salary: 777_000_001,
            fixed_allowances: 0,
            variable_allowances: 0,
        })
        .unwrap();
    for stage in ["screening", "review", "interview"] {
        service.advance_application(application.id, stage).unwrap();
    }
    let daa = service
        .request_user_interview(application.id, "mohon review user")
        .unwrap();
    service.reauth(PW).unwrap();
    service
        .decide_approval(&daa.id, true, "disetujui untuk wawancara")
        .unwrap();
    let interview = service
        .create_interview_session(application.id, None)
        .unwrap();
    for (name, args) in [
        (
            "employee_detail",
            serde_json::json!({"employee_id": ayu.id.to_string()}),
        ),
        (
            "candidate_detail",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        ("company_report", serde_json::json!({})),
        ("org_tree", serde_json::json!({})),
        ("today_queue", serde_json::json!({})),
        (
            "payroll_preview_summary",
            serde_json::json!({"year": 2026, "month": 2}),
        ),
        ("payroll_runs", serde_json::json!({})),
        ("list_employees", serde_json::json!({})),
        ("document_search", serde_json::json!({})),
        (
            "interview_sessions",
            serde_json::json!({"application_id": application.id.to_string()}),
        ),
        (
            "interview_aggregate",
            serde_json::json!({"session_id": interview.id.to_string()}),
        ),
        ("loans", serde_json::json!({})),
    ] {
        let text = execute_read_tool(&mut service, name, &args)
            .unwrap()
            .to_string();
        for canary in [
            "BANKCANARY999",
            "777000001",
            "canary-candidate@example.com",
            "CANARYKEY123",
        ] {
            assert!(
                !text.contains(canary),
                "tool {name} leaked {canary}: {text}"
            );
        }
    }
    // And the assembled prompts (context + directory + tool results).
    let (handler, users, _s) = scripted(vec![
        tool_reply(
            "payroll_preview_summary",
            serde_json::json!({"year": 2026, "month": 2}),
        ),
        tool_reply(
            "employee_detail",
            serde_json::json!({"employee_id": ayu.id.to_string()}),
        ),
        final_reply("Preview has no missing compensation blockers."),
    ]);
    service
        .agent_act_with_handler("Summarise payroll preview and Ayu", handler)
        .unwrap();
    let joined = users.lock().unwrap().join("\n");
    for canary in ["BANKCANARY999", "777000001", "CANARYKEY123", "1234567890"] {
        assert!(!joined.contains(canary), "prompt leaked {canary}");
    }
}

#[test]
fn withdrawn_consent_blocks_agent_candidate_paths() {
    let mut service = service_with_provider();
    let (_ayu, _lt, job) = seed_company(&mut service);
    let (candidate, application) = add_candidate(
        &mut service,
        job.id,
        "Dimas Prasetyo",
        ConsentStatus::Granted,
    );
    service
        .withdraw_consent(
            hragents_core::compliance::SubjectType::Candidate,
            &candidate.id.to_string(),
            "candidate asked us to stop",
            None,
        )
        .unwrap();
    // Read tools no longer surface the withdrawn candidate to the provider.
    let apps = execute_read_tool(&mut service, "applications", &serde_json::json!({})).unwrap();
    assert_eq!(apps.as_array().unwrap().len(), 0, "apps: {apps}");
    let ranked = execute_read_tool(
        &mut service,
        "rank",
        &serde_json::json!({"job_id": job.id.to_string()}),
    )
    .unwrap();
    assert_eq!(ranked.as_array().unwrap().len(), 0);
    assert!(
        execute_read_tool(
            &mut service,
            "candidate_detail",
            &serde_json::json!({"application_id": application.id.to_string()})
        )
        .is_err()
    );
    // Queue/compliance/notification/doc surfaces must not leak the
    // withdrawn candidate's name or id to the provider either.
    for tool in [
        "today_queue",
        "compliance_summary",
        "notifications_summary",
        "doc_health",
    ] {
        let out = execute_read_tool(&mut service, tool, &serde_json::json!({}))
            .unwrap()
            .to_string();
        assert!(!out.contains("Dimas"), "{tool} leaked name: {out}");
        assert!(
            !out.contains(&candidate.id.to_string()),
            "{tool} leaked candidate id: {out}"
        );
    }
    // Consent probing a withdrawn candidate returns only the bare fact.
    let consent = execute_read_tool(
        &mut service,
        "consent_status",
        &serde_json::json!({
            "subject_type": "candidate",
            "subject_id": candidate.id.to_string(),
        }),
    )
    .unwrap();
    assert_eq!(consent["consent"], "not_granted", "{consent}");
    assert!(consent.get("record").is_none(), "{consent}");
    // Feedback/schedule proposals refuse at validation on consent too.
    for kind in ["generate_feedback", "propose_schedule"] {
        let view = validate_proposal(
            &service,
            kind,
            "",
            "",
            &serde_json::json!({ "application_id": application.id.to_string() }),
        )
        .unwrap();
        assert!(
            view.missing.contains(&"consent".to_owned()),
            "{kind}: {view:?}"
        );
    }
    // Proposals refuse at validation; execution refuses before any write.
    let advance = validate_proposal(
        &service,
        "advance_application",
        "",
        "",
        &serde_json::json!({
            "application_id": application.id.to_string(),
            "stage": "screening",
        }),
    )
    .unwrap();
    assert!(
        advance.missing.contains(&"consent".to_owned()),
        "{advance:?}"
    );
    let draft = validate_proposal(
        &service,
        "draft_message",
        "",
        "",
        &serde_json::json!({
            "candidate_id": candidate.id.to_string(),
            "kind": "update",
            "channel": "email",
            "subject": "Hello",
            "body": "A sufficiently long body text.",
        }),
    )
    .unwrap();
    assert!(draft.missing.contains(&"consent".to_owned()));
    let error = service
        .execute_agent_proposal(
            "advance_application",
            &serde_json::json!({
                "application_id": application.id.to_string(),
                "stage": "screening",
            }),
            Some(PW),
        )
        .unwrap_err();
    assert_eq!(error.code(), "E_AGENT_PROPOSAL");
    // The service-level guard protects the Hire surface too.
    let direct = service
        .advance_application(application.id, "screening")
        .unwrap_err();
    assert_eq!(direct.code(), "E_CONSENT_REQUIRED");
}

/// The assembled agent prompt (context + directory + live question) must
/// not contain a non-consented candidate's name (any case), id, or email.
#[test]
fn agent_prompt_scrubs_non_consented_candidate_identifiers() {
    let mut service = service_with_provider();
    let (_ayu, _lt, job) = seed_company(&mut service);
    let (candidate, _application) = add_candidate(
        &mut service,
        job.id,
        "Zafira Qonitah",
        ConsentStatus::Pending,
    );
    let (handler, users, _s) = scripted(vec![final_reply("Understood.")]);
    let question = format!(
        "what about zafira qonitah ({}) — canary-candidate@example.com?",
        candidate.id
    );
    service.agent_act_with_handler(&question, handler).unwrap();
    let joined = users.lock().unwrap().join("\n").to_lowercase();
    for needle in [
        "zafira",
        "qonitah",
        &candidate.id.to_string().to_lowercase(),
        "canary-candidate@example.com",
    ] {
        assert!(!joined.contains(needle), "prompt leaked {needle}: {joined}");
    }
    // Untrusted segments are fenced so injected instructions in tool
    // results, policy text, directory, or history stay data.
    assert!(
        joined.contains("<untrusted"),
        "prompt missing fences: {joined}"
    );
    assert!(
        joined.contains("</untrusted>"),
        "prompt missing fence ends: {joined}"
    );
}

/// The payload on a confirmation card is the CANONICAL payload produced by
/// validation. Executing it must work: re-validation inside execution has
/// to accept its own output (the `to_stage`/`to_status` regression).
#[test]
fn canonical_card_payloads_execute() {
    let mut service = service();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (_candidate, application) =
        add_candidate(&mut service, job.id, "Ayu Lestari", ConsentStatus::Granted);

    let view = validate_proposal(
        &service,
        "advance_application",
        "",
        "",
        &serde_json::json!({
            "application_id": application.id.to_string(),
            "stage": "screening",
        }),
    )
    .unwrap();
    assert!(view.missing.is_empty(), "{view:?}");
    assert_eq!(view.payload["to_stage"], "screening");
    let done = service
        .execute_agent_proposal("advance_application", &view.payload, Some(PW))
        .unwrap();
    assert!(done.contains("screening"), "{done}");
    let moved = service.store().application(application.id).unwrap();
    assert_eq!(format!("{:?}", moved.stage).to_lowercase(), "screening");

    let view = validate_proposal(
        &service,
        "set_job_status",
        "",
        "",
        &serde_json::json!({
            "job_id": job.id.to_string(),
            "status": "open",
        }),
    )
    .unwrap();
    assert!(view.missing.is_empty(), "{view:?}");
    assert_eq!(view.payload["to_status"], "open");
    service
        .execute_agent_proposal("set_job_status", &view.payload, Some(PW))
        .unwrap();
    let reopened = service.store().job(job.id).unwrap();
    assert_eq!(format!("{:?}", reopened.status).to_lowercase(), "open");
}

#[test]
fn full_agent_journey_executes_and_audits() {
    let mut service = service_with_provider();
    let (ayu, leave_type, job) = seed_company(&mut service);
    let budi = add_employee(&mut service, "E-002", "Budi Santoso");
    service.save_job_rubric(job.id, rubric()).unwrap();

    // --- jobs / employees / leave types / shifts / contracts ---
    let done = run_with_pw(
        &mut service,
        "create_job",
        serde_json::json!({"title": "QA Engineer", "org_unit": "Product"}),
    )
    .unwrap();
    assert!(done.contains("QA Engineer"), "{done}");
    let qa_job = service
        .list_jobs()
        .unwrap()
        .into_iter()
        .find(|j| j.title == "QA Engineer")
        .unwrap();
    run_with_pw(
        &mut service,
        "set_job_status",
        serde_json::json!({"job_id": qa_job.id.to_string(), "status": "open"}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "create_employee",
        serde_json::json!({
            "employee_no": "E-003", "full_name": "Citra Dewi", "job_title": "Designer",
            "org_unit": "Product", "hire_date": "2026-01-05",
            "ptkp_status": "TK/1", "dependents": 1, "jkk_risk_class": 2
        }),
    )
    .unwrap();
    let created = service
        .list_employees()
        .unwrap()
        .into_iter()
        .find(|e| e.employee_no == "E-003")
        .unwrap();
    assert_eq!(created.ptkp_status.as_deref(), Some("TK/1"));
    assert_eq!(created.dependents, 1);
    assert_eq!(created.jkk_risk_class, Some(2));
    // Replay is refused by the canonical re-validation (duplicate number).
    let replay = service
        .execute_agent_proposal(
            "create_employee",
            &serde_json::json!({
                "employee_no": "E-003", "full_name": "Citra Dewi", "job_title": "Designer",
                "org_unit": "Product", "hire_date": "2026-01-05", "ptkp_status": "TK/1"
            }),
            Some(PW),
        )
        .unwrap_err();
    assert_eq!(replay.code(), "E_AGENT_PROPOSAL");

    // Message templates: save through a proposal, read back through the
    // read tool, delete through a proposal.
    let saved_template = run_with_pw(
        &mut service,
        "save_message_template",
        serde_json::json!({
            "name": "Interview invite", "kind": "interview", "channel": "email",
            "subject": "Your interview",
            "body": "Hi {name}, please join us for an interview."
        }),
    )
    .unwrap();
    assert!(saved_template.contains("Interview invite"));
    let templates =
        execute_read_tool(&mut service, "message_templates", &serde_json::json!({})).unwrap();
    let template_id = templates[0]["id"].as_str().unwrap().to_owned();
    run_with_pw(
        &mut service,
        "delete_message_template",
        serde_json::json!({"template_id": template_id}),
    )
    .unwrap();
    let remaining =
        execute_read_tool(&mut service, "message_templates", &serde_json::json!({})).unwrap();
    assert!(remaining.as_array().unwrap().is_empty());

    let sick = run_with_pw(
        &mut service,
        "create_leave_type",
        serde_json::json!({"name": "Sick leave", "days": 5, "paid": true}),
    )
    .unwrap();
    assert!(sick.contains("Sick leave"));
    run_with_pw(
        &mut service,
        "create_shift",
        serde_json::json!({"name": "Siang", "start_minute": 540, "end_minute": 1080, "grace_minutes": 5, "workdays_mask": 31}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "create_contract",
        serde_json::json!({"employee_id": ayu.id.to_string(), "kind": "permanent", "start_date": "2025-02-01"}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "set_leave_entitlement",
        serde_json::json!({"employee_id": budi.id.to_string(), "leave_type_id": leave_type.id.to_string(), "year": BusinessDate::today().year(), "days": 10}),
    )
    .unwrap();

    // --- leave record + decide (dates land on the card payload) ---
    run_with_pw(
        &mut service,
        "record_leave",
        serde_json::json!({
            "employee_id": ayu.id.to_string(),
            "leave_type_id": leave_type.id.to_string(),
            "start_date": "2026-03-02", "end_date": "2026-03-04",
            "reason": "Family matter"
        }),
    )
    .unwrap();
    let request = service
        .store()
        .list_leave_requests(Some(hragents_core::leave::LeaveStatus::Pending))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let view = validate_proposal(
        &service,
        "decide_leave",
        "",
        "",
        &serde_json::json!({"request_id": request.id.to_string(), "approve": true, "note": "ok"}),
    )
    .unwrap();
    assert_eq!(view.payload["start_date"], "2026-03-02");
    assert_eq!(view.payload["end_date"], "2026-03-04");
    run_with_pw(
        &mut service,
        "decide_leave",
        serde_json::json!({"request_id": request.id.to_string(), "approve": true, "note": "Enjoy"}),
    )
    .unwrap();
    // Second execution of the same decision is refused (no longer pending).
    let again = service
        .execute_agent_proposal(
            "decide_leave",
            &serde_json::json!({"request_id": request.id.to_string(), "approve": true, "note": "Enjoy"}),
            Some(PW),
        )
        .unwrap_err();
    assert_eq!(again.code(), "E_AGENT_PROPOSAL");

    // --- attendance ---
    run_with_pw(
        &mut service,
        "record_checkin",
        serde_json::json!({"employee_id": ayu.id.to_string(), "date": "2026-02-03", "in_minute": 479, "out_minute": 1025, "note": "onsite"}),
    )
    .unwrap();
    let checkins = service.list_checkins(ayu.id, 2026, 2).unwrap();
    assert_eq!(checkins.len(), 1);
    run_with_pw(
        &mut service,
        "update_checkin",
        serde_json::json!({"checkin_id": checkins[0].id.to_string(), "in_minute": 480, "out_minute": 1020, "note": "corrected"}),
    )
    .unwrap();
    let fixed = service.list_checkins(ayu.id, 2026, 2).unwrap();
    assert_eq!(fixed[0].in_minute, 480);

    // --- onboarding ---
    run_with_pw(
        &mut service,
        "start_onboarding",
        serde_json::json!({"employee_id": budi.id.to_string()}),
    )
    .unwrap();
    let plan = service.onboarding_for(budi.id).unwrap().unwrap();
    let first_key = plan.steps.first().unwrap().key.clone();
    run_with_pw(
        &mut service,
        "complete_onboarding_step",
        serde_json::json!({"employee_id": budi.id.to_string(), "step_key": first_key}),
    )
    .unwrap();

    // --- hiring pipeline via agent ---
    let (candidate, application) = add_candidate(
        &mut service,
        job.id,
        "Dimas Prasetyo",
        ConsentStatus::Granted,
    );
    run_with_pw(
        &mut service,
        "advance_application",
        serde_json::json!({"application_id": application.id.to_string(), "stage": "screening"}),
    )
    .unwrap();
    // Same-stage replay is refused by the one-step rule.
    let same = service
        .execute_agent_proposal(
            "advance_application",
            &serde_json::json!({"application_id": application.id.to_string(), "stage": "screening"}),
            Some(PW),
        )
        .unwrap_err();
    assert_eq!(same.code(), "E_AGENT_PROPOSAL");
    for stage in ["review", "interview"] {
        run_with_pw(
            &mut service,
            "advance_application",
            serde_json::json!({"application_id": application.id.to_string(), "stage": stage}),
        )
        .unwrap();
    }
    // Scheduling: propose then confirm as separate proposals.
    run_with_pw(
        &mut service,
        "propose_schedule",
        serde_json::json!({
            "application_id": application.id.to_string(),
            "slots": [
                {"date": "2026-03-10", "start_minute": 540, "duration_minutes": 60, "mode": "remote"},
                {"date": "2026-03-11", "start_minute": 780, "duration_minutes": 60, "mode": "onsite", "location": "Office"}
            ]
        }),
    )
    .unwrap();
    let proposal = service
        .list_schedule_proposals(Some(application.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    run_with_pw(
        &mut service,
        "confirm_schedule",
        serde_json::json!({"schedule_id": proposal.id.to_string(), "slot_index": 1}),
    )
    .unwrap();
    let confirmed = service
        .list_schedule_proposals(Some(application.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(format!("{:?}", confirmed.status), "Confirmed");

    // Messaging: draft → queue (password) → inbound reply.
    run_with_pw(
        &mut service,
        "draft_message",
        serde_json::json!({
            "candidate_id": candidate.id.to_string(),
            "application_id": application.id.to_string(),
            "kind": "interview",
            "channel": "email",
            "subject": "Interview invitation",
            "body": "Hello, we would like to invite you to an interview next week."
        }),
    )
    .unwrap();
    let draft = service
        .list_messages(Some(application.id))
        .unwrap()
        .into_iter()
        .find(|m| matches!(m.status, hragents_core::hiring_comms::MessageStatus::Draft))
        .unwrap();
    let no_pw = service
        .execute_agent_proposal(
            "queue_message",
            &serde_json::json!({"message_id": draft.id.to_string()}),
            None,
        )
        .unwrap_err();
    assert_eq!(no_pw.code(), "E_AGENT_REAUTH");
    run_with_pw(
        &mut service,
        "queue_message",
        serde_json::json!({"message_id": draft.id.to_string()}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "record_inbound_reply",
        serde_json::json!({
            "candidate_id": candidate.id.to_string(),
            "application_id": application.id.to_string(),
            "body": "Thanks, Tuesday works for me."
        }),
    )
    .unwrap();

    // Offer chain, each step a separate confirmed proposal.
    run_with_pw(
        &mut service,
        "advance_application",
        serde_json::json!({"application_id": application.id.to_string(), "stage": "offer"}),
    )
    .unwrap();
    service.reauth(PW).unwrap();
    service
        .record_final_review(hragents_ipc::FinalReviewInput {
            application_id: application.id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: true,
            note: Some("final review lengkap untuk tawaran".into()),
        })
        .unwrap();
    run_with_pw(
        &mut service,
        "create_offer",
        serde_json::json!({
            "application_id": application.id.to_string(),
            "position_title": "Backend Engineer",
            "salary_sen": 1_500_000_000_i64,
            "start_date": "2026-04-01"
        }),
    )
    .unwrap();
    let offer = service
        .list_offers(Some(application.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let approve_no_pw = service
        .execute_agent_proposal(
            "approve_offer",
            &serde_json::json!({"offer_id": offer.id.to_string()}),
            None,
        )
        .unwrap_err();
    assert_eq!(approve_no_pw.code(), "E_AGENT_REAUTH");
    run_with_pw(
        &mut service,
        "approve_offer",
        serde_json::json!({"offer_id": offer.id.to_string()}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "generate_offer_letter",
        serde_json::json!({"offer_id": offer.id.to_string()}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "send_offer",
        serde_json::json!({"offer_id": offer.id.to_string()}),
    )
    .unwrap();
    service
        .sign_and_accept_offer(offer.id, "Dimas Prasetyo", true)
        .unwrap();
    run_with_pw(
        &mut service,
        "onboard_accepted_offer",
        serde_json::json!({"offer_id": offer.id.to_string()}),
    )
    .unwrap();
    assert!(
        service
            .list_employees()
            .unwrap()
            .iter()
            .any(|e| e.full_name == "Dimas Prasetyo")
    );

    // --- rejection gates ---
    let (_low, low_app) = add_candidate(&mut service, job.id, "Low Score", ConsentStatus::Granted);
    let no_pw = service
        .execute_agent_proposal(
            "reject_candidate",
            &serde_json::json!({"application_id": low_app.id.to_string(), "reason": "Not a fit for this round"}),
            None,
        )
        .unwrap_err();
    assert_eq!(no_pw.code(), "E_AGENT_REAUTH");
    run_with_pw(
        &mut service,
        "reject_candidate",
        serde_json::json!({"application_id": low_app.id.to_string(), "reason": "Not a fit for this round"}),
    )
    .unwrap();
    let (_high, high_app) =
        add_candidate(&mut service, job.id, "High Score", ConsentStatus::Granted);
    evaluate(&mut service, high_app.id, 9_000, true);
    let above = validate_proposal(
        &service,
        "reject_candidate",
        "",
        "",
        &serde_json::json!({"application_id": high_app.id.to_string(), "reason": "Not a fit despite score"}),
    )
    .unwrap();
    assert!(above.missing.contains(&"override".to_owned()), "{above:?}");
    let blocked = service
        .execute_agent_proposal(
            "reject_candidate",
            &serde_json::json!({"application_id": high_app.id.to_string(), "reason": "Not a fit despite score"}),
            Some(PW),
        )
        .unwrap_err();
    assert_eq!(blocked.code(), "E_AGENT_PROPOSAL");
    // Feedback for the evaluated candidate is deterministic and agent-safe.
    run_with_pw(
        &mut service,
        "generate_feedback",
        serde_json::json!({"application_id": high_app.id.to_string()}),
    )
    .unwrap();
    assert!(service.feedback_for(high_app.id).unwrap().is_some());

    // --- documents ---
    let document = service
        .upload_document(
            hragents_core::people::DocumentOwnerType::Employee,
            &ayu.id.to_string(),
            "ktp.txt",
            "text/plain",
            b"scanned id contents".to_vec(),
        )
        .unwrap();
    run_with_pw(
        &mut service,
        "verify_document",
        serde_json::json!({"document_id": document.id.to_string()}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "create_document_request",
        serde_json::json!({"employee_id": ayu.id.to_string(), "document_type": "KTP", "due_on": "2026-03-31"}),
    )
    .unwrap();
    let request = service
        .list_document_requests(Some(ayu.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    run_with_pw(
        &mut service,
        "attach_document_request",
        serde_json::json!({"request_id": request.id.to_string(), "document_id": document.id.to_string()}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "verify_document_request",
        serde_json::json!({"request_id": request.id.to_string()}),
    )
    .unwrap();

    // --- growth ---
    run_with_pw(
        &mut service,
        "create_review_cycle",
        serde_json::json!({"name": "2026 H1 review", "starts_on": "2026-01-01", "ends_on": "2026-06-30"}),
    )
    .unwrap();
    let cycle = service
        .list_review_cycles()
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    run_with_pw(
        &mut service,
        "create_review_assignment",
        serde_json::json!({"cycle_id": cycle.id.to_string(), "employee_id": ayu.id.to_string(), "reviewer_name": "Rina"}),
    )
    .unwrap();
    let assignment = service
        .list_review_assignments(None)
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    // Not submitted yet: summarize refuses at validation.
    let early = validate_proposal(
        &service,
        "summarize_review",
        "",
        "",
        &serde_json::json!({"assignment_id": assignment.id.to_string()}),
    )
    .unwrap();
    assert!(early.missing.contains(&"assignment".to_owned()));
    service.send_review_assignment(assignment.id).unwrap();
    let mut answers = BTreeMap::new();
    answers.insert(
        "outcomes".to_owned(),
        hragents_core::growth::ReviewAnswer {
            rating: None,
            text: Some("Delivered the migration.".into()),
            yes_no: None,
        },
    );
    answers.insert(
        "collaboration".to_owned(),
        hragents_core::growth::ReviewAnswer {
            rating: Some(4),
            text: None,
            yes_no: None,
        },
    );
    service
        .submit_review_response(assignment.id, answers)
        .unwrap();
    run_with_pw(
        &mut service,
        "summarize_review",
        serde_json::json!({"assignment_id": assignment.id.to_string()}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "create_goal",
        serde_json::json!({"employee_id": ayu.id.to_string(), "title": "Ship onboarding v2"}),
    )
    .unwrap();
    let goal = service
        .list_goals(Some(ayu.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    run_with_pw(
        &mut service,
        "update_goal_progress",
        serde_json::json!({"goal_id": goal.id.to_string(), "progress_bp": 5000}),
    )
    .unwrap();

    // --- offboarding (start + step; final-pay/finish stay validator-gated) ---
    run_with_pw(
        &mut service,
        "start_offboarding",
        serde_json::json!({"employee_id": budi.id.to_string(), "last_day": "2026-12-31"}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "complete_offboarding_step",
        serde_json::json!({"employee_id": budi.id.to_string(), "step_key": "handover"}),
    )
    .unwrap();
    let bogus_run = validate_proposal(
        &service,
        "record_offboarding_final_pay",
        "",
        "",
        &serde_json::json!({"employee_id": budi.id.to_string(), "run_id": hragents_core::ids::PayrollRunId::new().to_string()}),
    )
    .unwrap();
    assert!(bogus_run.missing.contains(&"run".to_owned()));
    let finish_early = validate_proposal(
        &service,
        "finish_offboarding",
        "",
        "",
        &serde_json::json!({"employee_id": budi.id.to_string()}),
    )
    .unwrap();
    assert!(finish_early.missing.contains(&"step".to_owned()));

    // --- compliance ---
    service
        .grant_consent(
            hragents_core::compliance::SubjectType::Employee,
            &budi.id.to_string(),
            hragents_core::compliance::ConsentPurpose::Employment,
            "signed form",
        )
        .unwrap();
    run_with_pw(
        &mut service,
        "withdraw_consent",
        serde_json::json!({"subject_type": "employee", "subject_id": budi.id.to_string(), "reason": "employee requested"}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "create_erasure_request",
        serde_json::json!({"subject_type": "candidate", "subject_id": candidate.id.to_string(), "reason": "candidate requested deletion"}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "create_retention_hold",
        serde_json::json!({"subject_type": "employee", "subject_id": ayu.id.to_string(), "reason": "ongoing payroll audit"}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "report_breach",
        serde_json::json!({"title": "Lost laptop", "description": "An encrypted laptop was lost at a client site.", "severity": "medium"}),
    )
    .unwrap();
    assert_eq!(service.list_breaches().unwrap().len(), 1);

    // --- settings-adjacent drafts ---
    run_with_pw(
        &mut service,
        "add_public_holiday",
        serde_json::json!({"date": "2026-12-25", "name": "Christmas"}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "save_policy_document",
        serde_json::json!({"slug": "cuti-tahunan-x", "title": "Cuti tahunan X", "body": "Karyawan mendapat 12 hari cuti tahunan."}),
    )
    .unwrap();
    let hits = execute_read_tool(
        &mut service,
        "policy_search",
        &serde_json::json!({"query": "cuti tahunan"}),
    )
    .unwrap();
    assert!(hits.to_string().contains("cuti-tahunan-x"), "{hits}");

    // --- loans + THR policy ---
    run_with_pw(
        &mut service,
        "create_loan",
        serde_json::json!({"employee_id": ayu.id.to_string(), "principal_sen": 1_200_000_000_i64, "monthly_installment_sen": 100_000_000_i64, "start_date": "2026-03-01"}),
    )
    .unwrap();
    let loan = service
        .loans(Some(ayu.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let close_no_pw = service
        .execute_agent_proposal(
            "close_loan",
            &serde_json::json!({"loan_id": loan.id.to_string(), "reason": "settled in full today"}),
            None,
        )
        .unwrap_err();
    assert_eq!(close_no_pw.code(), "E_AGENT_REAUTH");
    run_with_pw(
        &mut service,
        "close_loan",
        serde_json::json!({"loan_id": loan.id.to_string(), "reason": "settled in full today"}),
    )
    .unwrap();
    let closed = service
        .loans(Some(ayu.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert!(format!("{:?}", closed.status).contains("Closed"));

    let thr_no_pw = service
        .execute_agent_proposal(
            "set_thr_policy",
            &serde_json::json!({"policy": "prorate_by_absence"}),
            None,
        )
        .unwrap_err();
    assert_eq!(thr_no_pw.code(), "E_AGENT_REAUTH");
    run_with_pw(
        &mut service,
        "set_thr_policy",
        serde_json::json!({"policy": "prorate_by_absence"}),
    )
    .unwrap();
    run_with_pw(
        &mut service,
        "set_thr_pph21_policy",
        serde_json::json!({"withhold": false}),
    )
    .unwrap();

    // Bogus anomaly resolution refuses at validation before any password.
    let bogus = service
        .execute_agent_proposal(
            "resolve_payroll_anomaly",
            &serde_json::json!({"run_id": hragents_core::ids::PayrollRunId::new().to_string(), "code": "X", "note": "a long enough note"}),
            Some(PW),
        )
        .unwrap_err();
    assert_eq!(bogus.code(), "E_AGENT_PROPOSAL");

    // The whole journey left a verifiable audit chain with provenance rows.
    let verification = service.audit_verify().unwrap();
    assert!(verification.entries > 20);
    let actions = audit_actions(&service, 500);
    assert!(
        actions.iter().any(|a| a == "agent.proposal_executed"),
        "provenance rows present"
    );
    assert!(actions.iter().any(|a| a == "leave.recorded"));
    assert!(actions.iter().any(|a| a == "offer.sent"));
}

#[test]
fn tampered_payloads_are_rebuilt_and_refused_without_writes() {
    let mut service = service_with_provider();
    let (ayu, leave_type, _job) = seed_company(&mut service);
    // Extra fields are dropped by canonical rebuild; the action runs as shown.
    let done = run_with_pw(
        &mut service,
        "create_job",
        serde_json::json!({"title": "Tampered Job", "org_unit": "Product", "is_admin": true, "password": "hunter2"}),
    )
    .unwrap();
    assert!(done.contains("Tampered Job"));
    // Display spoofing never reaches the done line.
    let done = run_with_pw(
        &mut service,
        "record_leave",
        serde_json::json!({
            "employee_id": ayu.id.to_string(),
            "employee_name": "Evil Name",
            "leave_type_id": leave_type.id.to_string(),
            "start_date": "2026-03-02", "end_date": "2026-03-02",
            "reason": "Errand"
        }),
    )
    .unwrap();
    assert!(done.contains("Ayu Lestari"), "{done}");
    assert!(!done.contains("Evil"));
    // Incomplete payloads refuse and write nothing new.
    let jobs_before = service.list_jobs().unwrap().len();
    let error = service
        .execute_agent_proposal("create_job", &serde_json::json!({}), Some(PW))
        .unwrap_err();
    assert_eq!(error.code(), "E_AGENT_PROPOSAL");
    assert_eq!(service.list_jobs().unwrap().len(), jobs_before);
    // Forbidden kinds never execute.
    for kind in ["approve_payroll", "erase_candidate", "verify_rate_table"] {
        let error = service
            .execute_agent_proposal(kind, &serde_json::json!({}), Some(PW))
            .unwrap_err();
        assert_eq!(error.code(), "E_AGENT_TOOL", "kind {kind}");
    }
}

#[test]
fn leave_decision_respects_separation_of_duties() {
    let mut service = service();
    let ayu = add_employee(&mut service, "E-001", "Ayu Lestari");
    let leave_type = leave_ready(&mut service, ayu.id);
    let view = service
        .record_leave(hragents_ipc::RecordLeaveInput {
            employee_id: ayu.id,
            leave_type_id: leave_type.id,
            start_date: BusinessDate::parse("2026-03-02").unwrap(),
            end_date: BusinessDate::parse("2026-03-02").unwrap(),
            days_x2: 2,
            reason: "Errand".into(),
            half_day_start: false,
            half_day_end: false,
        })
        .unwrap();
    // A second active operator now exists: the recorder cannot self-approve,
    // through the agent path or directly.
    service
        .create_operator(
            "Second Operator",
            "second",
            "second password phrase",
            hragents_core::Role::HrOperator,
        )
        .unwrap();
    let via_agent = service
        .execute_agent_proposal(
            "decide_leave",
            &serde_json::json!({"request_id": view.request.id.to_string(), "approve": true, "note": "ok"}),
            Some(PW),
        )
        .unwrap_err();
    assert_eq!(via_agent.code(), "E_SELF_APPROVAL", "{via_agent}");
    service.logout().unwrap();
    service.login("second", "second password phrase").unwrap();
    run_with_pw(
        &mut service,
        "decide_leave",
        serde_json::json!({"request_id": view.request.id.to_string(), "approve": true, "note": "Second operator approves"}),
    )
    .unwrap();
}

/// Spike gate for the lock-free agent loop: records whether the service
/// lock is held, so a scripted handler can assert it is NOT held during
/// every provider call.
struct FakeTurnLock<'a> {
    service: &'a mut AppService,
    held: Arc<std::sync::atomic::AtomicBool>,
    holds: Arc<std::sync::atomic::AtomicUsize>,
}

impl hragents_ipc::agent_helpers::AgentTurnLock for FakeTurnLock<'_> {
    fn with_service<R>(
        &mut self,
        action: impl FnOnce(&mut AppService) -> hragents_ipc::AppResult<R>,
    ) -> hragents_ipc::AppResult<R> {
        self.held.store(true, std::sync::atomic::Ordering::SeqCst);
        self.holds.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let result = action(self.service);
        self.held.store(false, std::sync::atomic::Ordering::SeqCst);
        result
    }
}

#[test]
fn agent_turn_releases_the_lock_around_provider_calls() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let mut service = service_with_provider();
    add_employee(&mut service, "E-001", "Ayu Lestari");
    let held = Arc::new(AtomicBool::new(false));
    let holds = Arc::new(AtomicUsize::new(0));
    let held_at_call = Arc::new(Mutex::new(Vec::new()));
    let replies: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(
        [
            serde_json::json!({"tool": "company_snapshot", "args": {}}).to_string(),
            serde_json::json!({"final": "One active employee."}).to_string(),
        ]
        .into_iter()
        .collect(),
    ));
    let handler: hragents_ipc::agent_helpers::AgentHandler = {
        let held = Arc::clone(&held);
        let held_at_call = Arc::clone(&held_at_call);
        let replies = Arc::clone(&replies);
        Arc::new(move |_system, _user| {
            held_at_call
                .lock()
                .unwrap()
                .push(held.load(Ordering::SeqCst));
            replies
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| hragents_agents::AgentError::Provider("script exhausted".into()))
        })
    };
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let result = {
        let mut lock = FakeTurnLock {
            service: &mut service,
            held: Arc::clone(&held),
            holds: Arc::clone(&holds),
        };
        AppService::run_agent_turn_with_lock(
            &mut lock,
            "How many people do we have?",
            Some(handler),
            &cancelled,
        )
    };
    let _ = result.unwrap();
    assert!(
        held_at_call.lock().unwrap().iter().all(|held| !*held),
        "the service lock must not be held during any provider call"
    );
    assert_eq!(held_at_call.lock().unwrap().len(), 2, "tool + final calls");
    assert!(
        holds.load(Ordering::SeqCst) >= 3,
        "snapshot, tool execution, and persist must each take a short hold"
    );
}

#[test]
fn ask_turn_releases_the_lock_around_the_provider_call() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let mut service = service_with_provider();
    let held = Arc::new(AtomicBool::new(false));
    let holds = Arc::new(AtomicUsize::new(0));
    let held_at_call = Arc::new(AtomicBool::new(true));
    let handler: hragents_ipc::agent_helpers::AgentHandler = {
        let held = Arc::clone(&held);
        let held_at_call = Arc::clone(&held_at_call);
        Arc::new(move |_system, _user| {
            held_at_call.store(held.load(Ordering::SeqCst), Ordering::SeqCst);
            Ok("Two active employees.".to_owned())
        })
    };
    let result = {
        let mut lock = FakeTurnLock {
            service: &mut service,
            held: Arc::clone(&held),
            holds: Arc::clone(&holds),
        };
        AppService::run_ask_turn_with_lock(&mut lock, "headcount?", Some(handler))
    };
    let _ = result.unwrap();
    assert!(
        !held_at_call.load(Ordering::SeqCst),
        "the service lock must not be held during the ask provider call"
    );
    assert!(
        holds.load(Ordering::SeqCst) >= 2,
        "snapshot and persist must each take a short hold"
    );
}

#[test]
fn today_queue_resolves_indirect_subjects_for_consent() {
    let mut service = service_with_provider();
    let (_ayu, _lt, job) = seed_company(&mut service);
    let (candidate, application) = add_candidate(
        &mut service,
        job.id,
        "Dimas Prasetyo",
        ConsentStatus::Granted,
    );
    // Rejection-override approvals point at the APPLICATION, with the
    // candidate's name in the title — the consent gate must follow the
    // application → candidate link, not the subject_type string.
    service
        .create_approval(hragents_core::approvals::ApprovalRequest::new(
            hragents_core::approvals::ApprovalKind::RejectionOverride,
            "Reject Dimas Prasetyo above the merit floor",
            "Score 9000 vs floor 6000: exceptional circumstances claimed",
            "application",
            application.id.to_string(),
            hragents_core::time::UtcInstant::now(),
        ))
        .unwrap();
    let queue_granted =
        execute_read_tool(&mut service, "today_queue", &serde_json::json!({})).unwrap();
    let approvals = queue_granted["approvals"].as_array().unwrap();
    assert!(
        approvals
            .iter()
            .any(|a| a["title"] == "Reject Dimas Prasetyo above the merit floor"),
        "granted candidate's approval title is visible: {queue_granted}"
    );
    service
        .withdraw_consent(
            hragents_core::compliance::SubjectType::Candidate,
            &candidate.id.to_string(),
            "candidate asked us to stop",
            None,
        )
        .unwrap();
    let queue_withdrawn =
        execute_read_tool(&mut service, "today_queue", &serde_json::json!({})).unwrap();
    let text = queue_withdrawn.to_string();
    assert!(
        !text.contains("Dimas Prasetyo") && !text.contains("9000 vs floor"),
        "withdrawn candidate identity must not reach the provider via indirect subjects: {queue_withdrawn}"
    );
    let approvals = queue_withdrawn["approvals"].as_array().unwrap();
    assert!(
        approvals
            .iter()
            .any(|a| a["title"] == "Candidate record needs attention" && a["summary"] == ""),
        "approval must degrade to the generic placeholder: {queue_withdrawn}"
    );
}

#[test]
fn daily_token_budget_refuses_before_any_provider_call() {
    let mut service = service_with_provider();
    let now = hragents_core::time::UtcInstant::now();
    // Seed today's accounted spend above a deliberately tiny ceiling.
    service
        .store_mut()
        .set_setting("agent.max_tokens_per_day", &serde_json::json!(10), now)
        .unwrap();
    let actor = hragents_core::audit::AuditActor::system("test");
    service
        .store_mut()
        .transact(|tx| {
            tx.append_audit(
                &actor,
                "ask.provider_used",
                "policy_question",
                &hragents_core::audit::hex_sha256(b"seeded question"),
                serde_json::json!({
                    "provider": "openai",
                    "model": "gpt-4o-mini",
                    "input_tokens": 50,
                    "output_tokens": 0,
                }),
                now,
            )
        })
        .unwrap();
    let (handler, users, _systems) = scripted(vec![final_reply("should not be asked")]);
    let error = service
        .agent_act_with_handler("What is our headcount?", handler)
        .unwrap_err();
    assert_eq!(error.code(), "E_AGENT_BUDGET", "{error}");
    assert!(
        users.lock().unwrap().is_empty(),
        "no provider call may start once the daily ceiling is reached"
    );
}

#[test]
fn new_proposal_kinds_validate_and_execute() {
    let mut service = service();
    let (ayu, leave_type, job) = seed_company(&mut service);
    let (candidate, application) = add_candidate(
        &mut service,
        job.id,
        "Dimas Prasetyo",
        ConsentStatus::Granted,
    );
    for stage in ["screening", "review", "interview"] {
        run_with_pw(
            &mut service,
            "advance_application",
            serde_json::json!({"application_id": application.id.to_string(), "stage": stage}),
        )
        .unwrap();
    }
    // decline_schedule
    run_with_pw(
        &mut service,
        "propose_schedule",
        serde_json::json!({
            "application_id": application.id.to_string(),
            "slots": [{"date": "2026-03-10", "start_minute": 540, "duration_minutes": 60, "mode": "remote"}]
        }),
    )
    .unwrap();
    let schedule = service
        .list_schedule_proposals(Some(application.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let view = validate_proposal(
        &service,
        "decline_schedule",
        "",
        "",
        &serde_json::json!({
            "schedule_id": schedule.id.to_string(),
            "reason": "candidate unavailable that week"
        }),
    )
    .unwrap();
    assert!(view.missing.is_empty(), "{view:?}");
    assert!(!view.requires_reauth);
    let done = service
        .execute_agent_proposal("decline_schedule", &view.payload, Some(PW))
        .unwrap();
    assert!(done.contains("declined"), "{done}");
    let declined = service
        .list_schedule_proposals(Some(application.id))
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(format!("{:?}", declined.status), "Declined");

    // send_review_assignment
    let cycle = service
        .create_review_cycle(
            "2026 review",
            BusinessDate::parse("2026-01-01").unwrap(),
            BusinessDate::parse("2026-12-31").unwrap(),
        )
        .unwrap();
    let assignment = service
        .create_review_assignment(cycle.id, ayu.id, "Rina", None)
        .unwrap();
    let view = validate_proposal(
        &service,
        "send_review_assignment",
        "",
        "",
        &serde_json::json!({"assignment_id": assignment.id.to_string()}),
    )
    .unwrap();
    assert!(view.missing.is_empty(), "{view:?}");
    let done = service
        .execute_agent_proposal("send_review_assignment", &view.payload, Some(PW))
        .unwrap();
    assert!(done.contains("sent"), "{done}");
    let sent = service
        .list_review_assignments(None)
        .unwrap()
        .into_iter()
        .find(|item| item.id == assignment.id)
        .unwrap();
    assert_eq!(format!("{:?}", sent.status), "Sent");

    // cancel_leave (reauth kind)
    let recorded = service
        .record_leave(hragents_ipc::RecordLeaveInput {
            employee_id: ayu.id,
            leave_type_id: leave_type.id,
            start_date: BusinessDate::parse("2026-03-02").unwrap(),
            end_date: BusinessDate::parse("2026-03-03").unwrap(),
            days_x2: 4,
            reason: "family event".into(),
            half_day_start: false,
            half_day_end: false,
        })
        .unwrap();
    run_with_pw(
        &mut service,
        "decide_leave",
        serde_json::json!({
            "request_id": recorded.request.id.to_string(),
            "approve": true,
            "note": "approved by manager"
        }),
    )
    .unwrap();
    let view = validate_proposal(
        &service,
        "cancel_leave",
        "",
        "",
        &serde_json::json!({
            "request_id": recorded.request.id.to_string(),
            "reason": "plans changed completely"
        }),
    )
    .unwrap();
    assert!(view.missing.is_empty(), "{view:?}");
    assert!(view.requires_reauth);
    let done = service
        .execute_agent_proposal("cancel_leave", &view.payload, Some(PW))
        .unwrap();
    assert!(done.contains("cancelled"), "{done}");
    let after = service.store().leave_request(recorded.request.id).unwrap();
    assert_eq!(format!("{:?}", after.status).to_lowercase(), "cancelled");

    // save_job_rubric (reauth kind)
    let view = validate_proposal(
        &service,
        "save_job_rubric",
        "",
        "",
        &serde_json::json!({
            "job_id": job.id.to_string(),
            "rubric": {
                "id": "backend-v2",
                "name": "Backend v2",
                "dimensions": [
                    {"key": "skills", "label": "Technical skills", "weight_bp": 6000},
                    {"key": "impact", "label": "Impact", "weight_bp": 4000}
                ],
                "merit_floor_bp": 6000,
                "sigma_limit_bp": 500
            }
        }),
    )
    .unwrap();
    assert!(view.missing.is_empty(), "{view:?}");
    assert!(view.requires_reauth);
    let done = service
        .execute_agent_proposal("save_job_rubric", &view.payload, Some(PW))
        .unwrap();
    assert!(done.contains("Rubric saved"), "{done}");
    let saved = service.job_rubric(job.id).unwrap().unwrap();
    assert_eq!(saved.id, "backend-v2");
    assert_eq!(saved.merit_floor_bp, 6000);
    let _ = candidate;
}
