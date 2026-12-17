//! W4 residual robustness regressions (audit items 1,2,3,7,9,10,11,12).
//! Synthetic example.com data + loopback provider stubs only.

use hragents_core::compliance::{ConsentPurpose, SubjectType};
use hragents_core::email::{EmailOutboxEntry, EmailStatus};
use hragents_core::hiring::ConsentStatus;
use hragents_core::hiring_comms::{MessageChannel, MessageKind};
use hragents_core::ids::{EmailId, MessageId};
use hragents_core::messaging::MessagingOutboxEntry;
use hragents_core::time::UtcInstant;
use hragents_ipc::portal::dispatch_webhook_request;
use hragents_ipc::{
    AppService, BatchFileMeta, EmailConfigInput, ImportCandidateInput, MessagingConfigInput,
    SetupInput,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const PW: &str = "correct horse battery staple";

// ---------------------------------------------------------------------------
// Loopback stubs (Resend + Twilio/Meta gateway), one per process.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ResendCaptured {
    auth: Option<String>,
    idempotency_key: Option<String>,
    body: Value,
}

struct ResendStub {
    captured: Arc<Mutex<Vec<ResendCaptured>>>,
    fail_next: Arc<AtomicUsize>,
}

fn resend_stub() -> &'static ResendStub {
    static STUB: OnceLock<ResendStub> = OnceLock::new();
    STUB.get_or_init(|| {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let fail_next = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&captured);
        let fails = Arc::clone(&fail_next);
        let counter = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let header = |name: &str| {
                    request
                        .headers()
                        .iter()
                        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
                        .map(|h| h.value.as_str().to_owned())
                };
                let auth = header("authorization");
                let idempotency_key = header("idempotency-key");
                let mut raw = String::new();
                let _ = request.as_reader().read_to_string(&mut raw);
                let body: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                sink.lock().unwrap().push(ResendCaptured {
                    auth,
                    idempotency_key,
                    body,
                });
                if fails.load(Ordering::SeqCst) > 0 {
                    fails.fetch_sub(1, Ordering::SeqCst);
                    let response =
                        tiny_http::Response::from_string("upstream boom").with_status_code(500);
                    let _ = request.respond(response);
                    continue;
                }
                let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
                let response = tiny_http::Response::from_string(
                    json!({"id": format!("email_stub_{n}")}).to_string(),
                )
                .with_header(
                    tiny_http::Header::from_bytes("Content-Type", "application/json")
                        .expect("static header"),
                );
                let _ = request.respond(response);
            }
        });
        unsafe {
            std::env::set_var(
                "HRAGENTS_RESEND_BASE_URL",
                format!("http://127.0.0.1:{port}"),
            );
        }
        ResendStub {
            captured,
            fail_next,
        }
    })
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct MsgCaptured {
    path: String,
    body: String,
}

fn messaging_stub() -> &'static Arc<Mutex<Vec<MsgCaptured>>> {
    static STUB: OnceLock<Arc<Mutex<Vec<MsgCaptured>>>> = OnceLock::new();
    STUB.get_or_init(|| {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&captured);
        let counter = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let path = request.url().to_owned();
                let mut raw = String::new();
                let _ = request.as_reader().read_to_string(&mut raw);
                sink.lock().unwrap().push(MsgCaptured {
                    path: path.clone(),
                    body: raw,
                });
                let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
                let response_body = if path.contains("Messages.json") {
                    json!({"sid": format!("SMw4stub{n:04}")}).to_string()
                } else {
                    json!({"messages": [{"id": format!("wamid.w4stub{n:04}")}]}).to_string()
                };
                let response = tiny_http::Response::from_string(response_body).with_header(
                    tiny_http::Header::from_bytes("Content-Type", "application/json")
                        .expect("static header"),
                );
                let _ = request.respond(response);
            }
        });
        unsafe {
            std::env::set_var(
                "HRAGENTS_MESSAGING_BASE_URL",
                format!("http://127.0.0.1:{port}"),
            );
        }
        captured
    })
}

fn setup() -> AppService {
    let _ = resend_stub();
    let _ = messaging_stub();
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "W4 Residual Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service
}

fn enable_email(service: &mut AppService) {
    service.reauth(PW).unwrap();
    service
        .save_email_config(EmailConfigInput {
            from_name: "HR W4".into(),
            from_email: "hr@example.co.id".into(),
            reply_to: None,
            enabled: true,
            automation_enabled: true,
            api_key: Some("re_w4_test_key".into()),
            clear_key: false,
        })
        .unwrap();
}

fn twilio_config() -> MessagingConfigInput {
    MessagingConfigInput {
        provider: "twilio".into(),
        enabled: true,
        twilio_account_sid: "ACtestfixtureaccount000000000001".into(),
        twilio_sms_from: "+628123456789".into(),
        twilio_whatsapp_from: "+628123456789".into(),
        twilio_status_callback_url: None,
        meta_phone_number_id: String::new(),
        twilio_auth_token: Some("twilio_secret_token".into()),
        meta_access_token: None,
        clear_twilio_token: false,
        clear_meta_token: false,
    }
}

fn candidate_with(
    service: &mut AppService,
    email: &str,
    phone: Option<&str>,
    consent: ConsentStatus,
) -> (
    hragents_core::hiring::Candidate,
    hragents_core::hiring::Application,
) {
    let job = service.create_job("Barista", "Operasional").unwrap();
    service
        .import_candidate(ImportCandidateInput {
            full_name: "W4 Candidate".into(),
            email: Some(email.to_owned()),
            phone: phone.map(ToOwned::to_owned),
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent,
            document: None,
        })
        .unwrap()
}

// ---------------------------------------------------------------------------
// Item 7: explicit email resend across entry shapes.
// ---------------------------------------------------------------------------

#[test]
fn item7_email_resend_reuses_row_and_stable_key() {
    let stub = resend_stub();
    let mut service = setup();
    enable_email(&mut service);
    let (candidate, application) = candidate_with(
        &mut service,
        "w4retry@example.com",
        None,
        ConsentStatus::Granted,
    );

    // S1: test-email entry, provider fails once, then recovers. The retry
    // must reuse the same outbox row (stable Idempotency-Key) and return
    // the saved entry instead of failing with E_EMAIL_SEND.
    stub.fail_next.store(1, Ordering::SeqCst);
    let first = service.send_test_email("ops-w4@example.com");
    assert_eq!(first.unwrap_err().code(), "E_EMAIL_SEND");
    let creates = service.list_email_outbox(Some(50)).unwrap();
    let s1 = creates
        .iter()
        .find(|e| e.event == "test" && e.to_address == "ops-w4@example.com")
        .expect("S1 entry");
    assert_eq!(s1.status, EmailStatus::Failed);
    let retried = service.retry_email_outbox(s1.id).unwrap();
    assert_eq!(retried.id, s1.id, "resend reuses the outbox row");
    assert_eq!(retried.status, EmailStatus::Sent);
    assert_eq!(retried.attempts, 2);
    {
        let captured = stub.captured.lock().unwrap();
        let req = captured
            .iter()
            .rev()
            .find(|r| {
                r.body
                    .get("to")
                    .and_then(Value::as_array)
                    .is_some_and(|to| {
                        to.first().and_then(Value::as_str) == Some("ops-w4@example.com")
                    })
            })
            .expect("S1 retry request captured");
        assert_eq!(
            req.idempotency_key.as_deref(),
            Some(s1.id.to_string().as_str()),
            "row id is the stable Idempotency-Key"
        );
        assert_eq!(req.auth.as_deref(), Some("Bearer re_w4_test_key"));
    }

    // S2: candidate-message entry linked to a draft message.
    let message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Update,
            MessageChannel::Email,
            Some("W4 retry subject".into()),
            "W4S2MARKER body for retry probe.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    stub.fail_next.store(1, Ordering::SeqCst);
    let first = service.send_candidate_message_email(message.id);
    assert_eq!(first.unwrap_err().code(), "E_EMAIL_SEND");
    let outbox = service.list_email_outbox(Some(50)).unwrap();
    let s2 = outbox
        .iter()
        .find(|e| e.message_id == Some(message.id))
        .expect("S2 entry");
    assert_eq!(s2.status, EmailStatus::Failed);
    let retried = service.retry_email_outbox(s2.id).unwrap();
    assert_eq!(retried.id, s2.id);
    assert_eq!(retried.status, EmailStatus::Sent);
    let messages = service.list_messages(Some(application.id)).unwrap();
    let stored_message = messages.iter().find(|m| m.id == message.id).unwrap();
    assert_eq!(
        stored_message.status,
        hragents_core::hiring_comms::MessageStatus::Sent
    );

    // S3: automated entry (application.received queued at import).
    stub.fail_next.store(4, Ordering::SeqCst);
    assert_eq!(service.dispatch_queued_emails(20).unwrap(), 0);
    stub.fail_next.store(0, Ordering::SeqCst);
    let outbox = service.list_email_outbox(Some(50)).unwrap();
    let s3 = outbox
        .iter()
        .find(|e| e.event == "application.received" && e.status == EmailStatus::Failed)
        .expect("S3 failed automated entry");
    let retried = service.retry_email_outbox(s3.id).unwrap();
    assert_eq!(retried.id, s3.id);
    assert_eq!(retried.status, EmailStatus::Sent);

    // S4: poison linked entry (message_id points nowhere).
    let poison_id = EmailId::new();
    service
        .store_mut()
        .save_email_outbox_entry(&EmailOutboxEntry {
            id: poison_id,
            message_id: Some(MessageId::new()),
            event: "candidate.message".into(),
            to_address: "w4retry@example.com".into(),
            subject: "Poison".into(),
            body: "W4S4MARKER poison body.".into(),
            status: EmailStatus::Failed,
            provider: "resend".into(),
            provider_id: None,
            error: Some("simulated failure".into()),
            attempts: 1,
            created_at: UtcInstant::now(),
            sent_at: None,
        })
        .unwrap();
    // Finalize tolerates a missing linked message, so validation must not
    // abort the resend before it starts either.
    let retried = service.retry_email_outbox(poison_id).unwrap();
    assert_eq!(retried.id, poison_id);
    assert_eq!(retried.status, EmailStatus::Sent);
    assert_eq!(retried.attempts, 2);

    // S5: queued manual entry (attempts=0, no dispatch yet).
    let queued_id = EmailId::new();
    service
        .store_mut()
        .save_email_outbox_entry(&EmailOutboxEntry {
            id: queued_id,
            message_id: None,
            event: "manual.retry".into(),
            to_address: "queued-w4@example.com".into(),
            subject: "Queued".into(),
            body: "Queued body".into(),
            status: EmailStatus::Queued,
            provider: "resend".into(),
            provider_id: None,
            error: None,
            attempts: 0,
            created_at: UtcInstant::now(),
            sent_at: None,
        })
        .unwrap();
    let retried = service.retry_email_outbox(queued_id).unwrap();
    assert_eq!(retried.id, queued_id);
    assert_eq!(retried.status, EmailStatus::Sent);
    assert_eq!(retried.attempts, 1);

    // Consent withdrawn after failure: the resend stays fail-closed.
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.id.to_string(),
            "kandidat menarik persetujuan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    let blocked_id = EmailId::new();
    service
        .store_mut()
        .save_email_outbox_entry(&EmailOutboxEntry {
            id: blocked_id,
            message_id: None,
            event: "application.received".into(),
            to_address: "w4retry@example.com".into(),
            subject: "Blocked".into(),
            body: "Blocked body".into(),
            status: EmailStatus::Failed,
            provider: "resend".into(),
            provider_id: None,
            error: Some("simulated failure".into()),
            attempts: 1,
            created_at: UtcInstant::now(),
            sent_at: None,
        })
        .unwrap();
    let error = service.retry_email_outbox(blocked_id).unwrap_err();
    assert_eq!(error.code(), "E_CONSENT_REQUIRED");
}

// ---------------------------------------------------------------------------
// Item 1: batch tail chunk deleted after staging.
// ---------------------------------------------------------------------------

#[test]
fn item1_batch_missing_tail_chunk_fails_item() {
    use base64::Engine;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    let mut service = AppService::open(&db).unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Batch Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let content = b"Jane Doe CV tail chunk content here";
    let batch_id = service
        .begin_import_batch(
            job.id,
            vec![BatchFileMeta {
                filename: "jane.txt".into(),
                mime_type: "text/plain".into(),
                size_bytes: content.len() as i64,
            }],
        )
        .unwrap();
    let split = 10;
    service
        .stage_import_batch_chunk(
            &batch_id,
            0,
            0,
            &base64::engine::general_purpose::STANDARD.encode(&content[..split]),
            false,
        )
        .unwrap();
    service
        .stage_import_batch_chunk(
            &batch_id,
            0,
            split as i64,
            &base64::engine::general_purpose::STANDARD.encode(&content[split..]),
            true,
        )
        .unwrap();
    // Delete the tail chunk after staging.
    let item_dir = dir
        .path()
        .join("import-staging")
        .join(&batch_id)
        .join("0000");
    let tail = item_dir.join(format!("{split:012}.chunk"));
    assert!(tail.is_file(), "tail chunk staged at {}", tail.display());
    std::fs::remove_file(&tail).unwrap();

    let outcome = service.commit_import_batch(&batch_id).unwrap();
    assert_eq!(
        outcome.imported, 0,
        "prefix must not be imported: {outcome:?}"
    );
    assert_eq!(outcome.failed, 1);
    let item = &outcome.items[0];
    assert_eq!(item.status, "failed");
    assert!(item.error_code.is_some(), "failed item carries a code");
    assert_eq!(service.store().list_candidates().unwrap().len(), 0);
}

// ---------------------------------------------------------------------------
// Items 2+3: legacy import.
// ---------------------------------------------------------------------------

fn payroll_line(run_id: &str, employee_id: &str, name: &str) -> Value {
    json!({
        "run_id": run_id,
        "employee_id": employee_id,
        "employee_name": name,
        "base_salary": "8000000.00",
        "allowances": "500000.00",
        "overtime_pay": "0.00",
        "bonus": "0.00",
        "gross": "8500000.00",
        "bpjs_kesehatan_employee": "80000.00",
        "bpjs_jht_employee": "160000.00",
        "bpjs_jp_employee": "0.00",
        "pph21": "0.00",
        "other_deductions": "0.00",
        "total_deductions": "240000.00",
        "net": "8260000.00",
        "bpjs_kesehatan_employer": "320000.00",
        "bpjs_jht_employer": "296000.00",
        "bpjs_jp_employer": "0.00",
        "bpjs_jkk_employer": "19200.00",
        "bpjs_jkm_employer": "24000.00",
        "employer_cost": "659200.00",
        "thr_months": 0,
        "notes": []
    })
}

fn legacy_export(
    approved_run: &str,
    draft_run: &str,
    employee_id: &str,
    extra_employee_row: Option<Value>,
    line_run_override: Option<&str>,
) -> Value {
    let mut employees = vec![json!({
        "id": employee_id,
        "employee_number": "E-001",
        "full_name": "Export One",
        "job_title": "Engineer",
        "org_unit_id": "11111111-1111-4111-8111-111111111111",
        "hire_date": "2024-02-01",
        "status": "active",
        "manager_id": null,
    })];
    if let Some(row) = extra_employee_row {
        employees.push(row);
    }
    let draft_line_run = line_run_override.unwrap_or(draft_run);
    json!({
        "manifest": {"format": "hragents-export/1"},
        "data": {
            "org_units": {"count": 1, "rows": [
                {"id": "11111111-1111-4111-8111-111111111111", "name": "Product"}]},
            "employees": {"count": employees.len(), "rows": employees},
            "payroll_runs": {"count": 2, "rows": [
                {"id": approved_run, "kind": "monthly", "period_year": 2025,
                 "period_month": 6, "status": "approved", "anomalies": []},
                {"id": draft_run, "kind": "monthly", "period_year": 2025,
                 "period_month": 7, "status": "draft", "anomalies": []},
            ]},
            "payroll_lines": {"count": 2, "rows": [
                payroll_line(approved_run, employee_id, "Export One"),
                payroll_line(draft_line_run, employee_id, "Export One"),
            ]},
        }
    })
}

#[test]
fn item2_lines_of_nonfinal_run_skip_with_report() {
    let approved = "b272612d-a31d-481c-9c2c-bd8b3180d0ba";
    let draft = "49eb9ec7-de5b-4312-818c-d4c63a61c7e5";
    let employee = "0fa20195-fc2a-43e2-ab61-ccea12eae6ba";
    let document = legacy_export(approved, draft, employee, None, None);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("export.json");
    std::fs::write(&file, serde_json::to_string(&document).unwrap()).unwrap();

    let mut probe = AppService::open_in_memory().unwrap();
    let outcome = hragents_ipc::import::dry_run(probe.store(), &file).unwrap();
    let payroll = outcome
        .tables
        .iter()
        .find(|t| t.table == "payroll_runs")
        .unwrap();
    assert!(
        payroll.errors.is_empty(),
        "lines of a non-final run are skipped, not errors: {:?}",
        payroll.errors
    );
    assert!(outcome.non_final_skipped >= 1, "skip is reported");

    let committed = hragents_ipc::import::commit(
        probe.store_mut(),
        &file,
        "w4-test",
        &hragents_core::audit::AuditActor::system("w4-test"),
    )
    .unwrap();
    assert!(
        committed.committed,
        "valid slices commit: {:?}",
        committed.tables
    );
    let runs = probe.store().list_payroll_runs().unwrap();
    assert_eq!(runs.len(), 1, "only the final run imports");
    assert_eq!(runs[0].id.to_string(), approved);

    // A run id absent from the export entirely stays a hard error.
    let dangling = legacy_export(
        approved,
        draft,
        employee,
        None,
        Some("00000000-0000-4000-8000-000000000099"),
    );
    let file2 = dir.path().join("dangling.json");
    std::fs::write(&file2, serde_json::to_string(&dangling).unwrap()).unwrap();
    let probe2 = AppService::open_in_memory().unwrap();
    let outcome2 = hragents_ipc::import::dry_run(probe2.store(), &file2).unwrap();
    let payroll2 = outcome2
        .tables
        .iter()
        .find(|t| t.table == "payroll_runs")
        .unwrap();
    assert!(
        payroll2.errors.iter().any(|e| e.contains("unknown run")),
        "truly dangling lines still error: {:?}",
        payroll2.errors
    );
}

#[test]
fn item3_oversized_import_file_fails_with_size_error_before_parse() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("huge.json");
    let handle = std::fs::File::create(&file).unwrap();
    handle.set_len(100 * 1024 * 1024 + 1).unwrap();
    drop(handle);
    let probe = AppService::open_in_memory().unwrap();
    let error = hragents_ipc::import::dry_run(probe.store(), &file).unwrap_err();
    assert_eq!(
        error.code(),
        "E_IMPORT_SIZE",
        "size cap fires before JSON parse: {error}"
    );
}

#[test]
fn item3_duplicate_employee_rows_reported_not_panic() {
    let approved = "b272612d-a31d-481c-9c2c-bd8b3180d0ba";
    let draft = "49eb9ec7-de5b-4312-818c-d4c63a61c7e5";
    let employee = "0fa20195-fc2a-43e2-ab61-ccea12eae6ba";
    // Same employee id, different employee_number: without prepare-side
    // dedupe the store PK conflict aborts the whole employees slice.
    let duplicate = json!({
        "id": employee,
        "employee_number": "E-999",
        "full_name": "Export One Clone",
        "job_title": "Engineer",
        "org_unit_id": "11111111-1111-4111-8111-111111111111",
        "hire_date": "2024-02-01",
        "status": "active",
        "manager_id": null,
    });
    let document = legacy_export(approved, draft, employee, Some(duplicate), None);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("dup.json");
    std::fs::write(&file, serde_json::to_string(&document).unwrap()).unwrap();

    let mut probe = AppService::open_in_memory().unwrap();
    let dry = hragents_ipc::import::dry_run(probe.store(), &file).unwrap();
    let employees = dry.tables.iter().find(|t| t.table == "employees").unwrap();
    assert_eq!(employees.skipped, 1, "duplicate reported as skipped");
    assert!(employees.errors.is_empty(), "{:?}", employees.errors);

    let committed = hragents_ipc::import::commit(
        probe.store_mut(),
        &file,
        "w4-test",
        &hragents_core::audit::AuditActor::system("w4-test"),
    )
    .unwrap();
    assert!(committed.committed);
    assert_eq!(probe.store().list_employees().unwrap().len(), 1);
    let employees = committed
        .tables
        .iter()
        .find(|t| t.table == "employees")
        .unwrap();
    assert_eq!(employees.inserted, 1);
    assert_eq!(employees.skipped, 1);
}

// ---------------------------------------------------------------------------
// Items 9+10: messaging claims + consent revalidation on the split path.
// ---------------------------------------------------------------------------

fn queue_messaging_row(
    service: &mut AppService,
    recipient: &str,
    body: &str,
    candidate_id: Option<hragents_core::ids::CandidateId>,
) -> MessagingOutboxEntry {
    let now = UtcInstant::now();
    let mut entry = MessagingOutboxEntry::new(
        "twilio",
        "whatsapp",
        recipient,
        "recruitment",
        body,
        "automation",
        now,
    );
    entry.candidate_id = candidate_id;
    service
        .store_mut()
        .save_messaging_outbox_entry(&entry)
        .unwrap();
    entry
}

#[test]
fn item9_prepare_claims_rows_until_applied_and_reclaims_stale() {
    let mut service = setup();
    service.reauth(PW).unwrap();
    service.save_messaging_config(twilio_config()).unwrap();
    let (candidate, _app) = candidate_with(
        &mut service,
        "w4claim@example.com",
        Some("081200009999"),
        ConsentStatus::Granted,
    );
    let entry = queue_messaging_row(
        &mut service,
        "+6281200009999",
        "W4CLAIMMARKER hello",
        Some(candidate.id),
    );

    let first = service.prepare_messaging_dispatch(10).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].entry.id, entry.id);
    let second = service.prepare_messaging_dispatch(10).unwrap();
    assert!(
        second.is_empty(),
        "a claimed row must not be re-prepared: {:?}",
        second.iter().map(|j| j.entry.id).collect::<Vec<_>>()
    );

    let sent = service
        .apply_messaging_dispatch(&first[0], Ok("SMw4manual1".into()))
        .unwrap();
    assert_eq!(sent.status.as_str(), "sent");
    assert_eq!(sent.attempts, 1);

    // Stale claim (crashed between prepare and apply) is reclaimed.
    let stale = queue_messaging_row(
        &mut service,
        "+6281200009999",
        "W4STALEMARKER hello",
        Some(candidate.id),
    );
    let claimed = service.prepare_messaging_dispatch(10).unwrap();
    assert_eq!(claimed.len(), 1);
    let mut stored = service.store().messaging_outbox_entry(stale.id).unwrap();
    stored.updated_at = UtcInstant::now().plus_seconds(-2 * 60 * 60);
    service
        .store_mut()
        .save_messaging_outbox_entry(&stored)
        .unwrap();
    let reclaimed = service.prepare_messaging_dispatch(10).unwrap();
    assert_eq!(reclaimed.len(), 1, "stale claim must be reclaimed");
    assert_eq!(reclaimed[0].entry.id, stale.id);
}

#[test]
fn item10_blocked_messaging_row_never_sends_via_prepare_apply_or_dispatch() {
    let captured = messaging_stub();
    let before = captured.lock().unwrap().len();
    let mut service = setup();
    service.reauth(PW).unwrap();
    service.save_messaging_config(twilio_config()).unwrap();
    // Candidate WITHOUT a phone on file: consent must be checked via the
    // row's candidate link, not only by phone-number lookup.
    let (candidate, _app) = candidate_with(
        &mut service,
        "w4blocked@example.com",
        None,
        ConsentStatus::Granted,
    );
    let entry = queue_messaging_row(
        &mut service,
        "+6281299988877",
        "W4BLOCKEDMARKER should never be sent",
        Some(candidate.id),
    );
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.id.to_string(),
            "kandidat menarik persetujuan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();

    // Prepare/apply path (desktop drain thread): row excluded or blocked.
    let jobs = service.prepare_messaging_dispatch(10).unwrap();
    for job in &jobs {
        let outcome = hragents_ipc::deliver_messaging_job(job);
        let _ = service.apply_messaging_dispatch(job, outcome);
    }
    let stored = service.store().messaging_outbox_entry(entry.id).unwrap();
    assert_ne!(
        stored.status.as_str(),
        "sent",
        "consent-blocked row must never end Sent"
    );

    // Synchronous dispatch drain: blocked rows fail closed with a code.
    let delivered = service.dispatch_queued_messaging(10).unwrap();
    assert_eq!(delivered, 0);
    let stored = service.store().messaging_outbox_entry(entry.id).unwrap();
    assert_eq!(stored.status.as_str(), "failed");
    assert_eq!(
        stored.error_code.as_deref(),
        Some("E_CONSENT_REQUIRED"),
        "blocked row carries the consent error code"
    );

    let requests = captured.lock().unwrap();
    assert!(
        !requests[before..]
            .iter()
            .any(|r| r.body.contains("W4BLOCKEDMARKER")),
        "provider must never receive the blocked body"
    );
}

#[test]
fn item10_apply_revalidates_consent_withdrawn_after_prepare() {
    let mut service = setup();
    service.reauth(PW).unwrap();
    service.save_messaging_config(twilio_config()).unwrap();
    let (candidate, _app) = candidate_with(
        &mut service,
        "w4race@example.com",
        Some("081200007777"),
        ConsentStatus::Granted,
    );
    let entry = queue_messaging_row(
        &mut service,
        "+6281200007777",
        "W4RACEMARKER race body",
        Some(candidate.id),
    );
    let jobs = service.prepare_messaging_dispatch(10).unwrap();
    assert_eq!(jobs.len(), 1);
    // Consent withdrawn between prepare and apply.
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.id.to_string(),
            "kandidat menarik persetujuan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    let applied = service
        .apply_messaging_dispatch(&jobs[0], Ok("SMw4race1".into()))
        .unwrap();
    assert_ne!(
        applied.status.as_str(),
        "sent",
        "apply must re-validate consent fail-closed"
    );
    assert_eq!(applied.status.as_str(), "failed");
    let _ = entry;
}

// ---------------------------------------------------------------------------
// Item 11: Meta webhook per-item tolerance.
// ---------------------------------------------------------------------------

#[test]
fn item11_meta_webhook_skips_bogus_status_and_applies_rest() {
    let mut service = setup();
    service.reauth(PW).unwrap();
    let mut config = twilio_config();
    config.provider = "meta".into();
    config.twilio_account_sid = String::new();
    config.twilio_sms_from = String::new();
    config.twilio_whatsapp_from = String::new();
    config.twilio_auth_token = None;
    config.meta_phone_number_id = "123456789012345".into();
    config.meta_access_token = Some("meta_secret_token".into());
    service.save_messaging_config(config).unwrap();
    let _captured = messaging_stub();
    let (candidate, application) = candidate_with(
        &mut service,
        "w4meta@example.com",
        Some("081211110000"),
        ConsentStatus::Granted,
    );
    let message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Offer,
            MessageChannel::Whatsapp,
            None,
            "W4META body for webhook tolerance.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    let sent = service
        .send_candidate_message_messaging(message.id, "whatsapp")
        .unwrap();
    let provider_id = sent.provider_message_id.clone().unwrap();

    let payload = json!({
        "entry": [{"changes": [{"value": {"statuses": [
            {"id": provider_id, "status": "bogus_status", "timestamp": "1700000000"},
            {"id": provider_id, "status": "delivered", "timestamp": "1700000001"}
        ]}}]}]
    });
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/meta",
        &[],
        Some("application/json"),
        payload.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 200, "{}", response.body);
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["updated"], 1, "valid item applied: {body}");
    assert_eq!(body["skipped"], 1, "bogus item reported skipped: {body}");
    let out = service.list_messaging_outbox(Some(5)).unwrap();
    assert_eq!(out[0].status.as_str(), "delivered");

    // Top-level shape stays strict: no entry array is an error, not a skip.
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/meta",
        &[],
        Some("application/json"),
        b"{}",
    )
    .unwrap();
    assert_ne!(response.status, 200);
}

// ---------------------------------------------------------------------------
// Item 12: scheduler catch-up (cheap sweeps on start, backup deferred).
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn item12_cheap_sweeps_run_on_start_backup_deferred() {
    use hragents_ipc::scheduler::{JobBackend, Scheduler, SchedulerConfig, shutdown_trigger};
    use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
    use std::time::Duration;

    #[derive(Default)]
    struct CountingBackend {
        retention: AtomicUsize,
        offers: AtomicUsize,
        reminders: AtomicUsize,
        outbox: AtomicUsize,
        backups: AtomicUsize,
        verifies: AtomicUsize,
    }
    impl JobBackend for CountingBackend {
        fn run_retention_sweep(&mut self) -> Result<usize, String> {
            self.retention.fetch_add(1, AtomicOrdering::SeqCst);
            Ok(0)
        }
        fn run_offer_sweep(&mut self) -> Result<usize, String> {
            self.offers.fetch_add(1, AtomicOrdering::SeqCst);
            Ok(0)
        }
        fn run_backup(&mut self) -> Result<u64, String> {
            self.backups.fetch_add(1, AtomicOrdering::SeqCst);
            Ok(0)
        }
        fn verify_audit(&self) -> Result<usize, String> {
            self.verifies.fetch_add(1, AtomicOrdering::SeqCst);
            Ok(0)
        }
        fn run_reminders(&mut self) -> Result<usize, String> {
            self.reminders.fetch_add(1, AtomicOrdering::SeqCst);
            Ok(0)
        }
        fn run_outbox(&mut self) -> Result<usize, String> {
            self.outbox.fetch_add(1, AtomicOrdering::SeqCst);
            Ok(0)
        }
    }

    let backend = Arc::new(tokio::sync::Mutex::new(CountingBackend::default()));
    let counts = Arc::clone(&backend);
    let config = SchedulerConfig {
        retention_interval_secs: 3600,
        offer_sweep_interval_secs: 3600,
        backup_interval_secs: 3600,
        reminder_interval_secs: 3600,
        outbox_interval_secs: 3600,
        backup_dir: Some(std::env::temp_dir()),
    };
    let (shutdown_tx, shutdown_rx) = shutdown_trigger();
    let _scheduler = Scheduler::spawn(backend, config, shutdown_rx);

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        {
            let guard = counts.lock().await;
            if guard.retention.load(AtomicOrdering::SeqCst) >= 1
                && guard.offers.load(AtomicOrdering::SeqCst) >= 1
                && guard.reminders.load(AtomicOrdering::SeqCst) >= 1
                && guard.outbox.load(AtomicOrdering::SeqCst) >= 1
            {
                break;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "cheap sweeps must catch up on start (retention/offers/reminders/outbox pending)"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    let guard = counts.lock().await;
    assert_eq!(
        guard.backups.load(AtomicOrdering::SeqCst),
        0,
        "backup stays deferred past startup"
    );
    drop(guard);
    shutdown_tx.send(true).unwrap();
}
