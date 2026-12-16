//! Attendance portal (geofence + slide punch flow backend), employee
//! complaints two-way thread + anonymity, and Resend email transport
//! against a local stub HTTP server.

use hragents_core::attendance::{
    AttendancePortalConfig, CheckinSource, GeofenceLocation, PortalPunch, PunchKind, PunchStatus,
};
use hragents_core::complaints::ComplaintCategory;
use hragents_core::email::{EmailOutboxEntry, EmailStatus};
use hragents_core::hiring::ConsentStatus;
use hragents_core::hiring_comms::{MessageChannel, MessageKind};
use hragents_core::ids::{EmailId, PunchId};
use hragents_core::time::{BusinessDate, UtcInstant};
use hragents_ipc::portal::{PortalRuntime, dispatch_portal};
use hragents_ipc::{
    AppService, ComplaintReplyInput, CreateEmployeeInput, EmailConfigInput, ImportCandidateInput,
    SetupInput,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const PW: &str = "correct horse battery staple";

fn setup() -> AppService {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Portal Eval Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service
}

fn add_employee(service: &mut AppService, no: &str, name: &str) -> hragents_core::people::Employee {
    service
        .create_employee(CreateEmployeeInput {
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
        })
        .unwrap()
}

fn office_config() -> AttendancePortalConfig {
    AttendancePortalConfig {
        enabled: true,
        port: 17_890,
        locations: vec![GeofenceLocation {
            id: "loc-monas".into(),
            name: "Kantor Pusat".into(),
            latitude: -6.175_392,
            longitude: 106.827_153,
            radius_m: 150,
        }],
    }
}

fn parse(value: &str) -> Value {
    serde_json::from_str(value).expect("json response")
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

fn punch_json(kind: &str, latitude: f64, longitude: f64) -> Vec<u8> {
    json!({"kind": kind, "latitude": latitude, "longitude": longitude, "accuracy_m": 12.0})
        .to_string()
        .into_bytes()
}

fn manual_punch(
    employee_id: hragents_core::ids::EmployeeId,
    kind: PunchKind,
    minute: i64,
) -> PortalPunch {
    let today = BusinessDate::today();
    PortalPunch {
        id: PunchId::new(),
        employee_id,
        work_date: today,
        kind,
        at: UtcInstant::now(),
        minute,
        latitude: -6.175_5,
        longitude: 106.827_2,
        accuracy_m: Some(5.0),
        distance_m: 20.0,
        location_id: "loc-monas".into(),
        location_name: "Kantor Pusat".into(),
        radius_m: 150,
        status: PunchStatus::Pending,
        review_note: None,
        reviewed_by: None,
        reviewed_at: None,
        created_at: UtcInstant::now(),
    }
}

#[test]
fn portal_geofence_login_punch_and_approval_flow() {
    let mut service = setup();
    let employee = add_employee(&mut service, "E-001", "Ayu Lestari");
    service
        .save_attendance_portal_config(office_config())
        .unwrap();
    let issued = service.set_employee_portal_pin(employee.id, None).unwrap();
    assert_eq!(issued.pin.len(), 6);
    assert!(issued.pin.chars().all(|c| c.is_ascii_digit()));

    let runtime = PortalRuntime::default();

    // Wrong PIN → generic login error (no hint which part failed).
    let wrong = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/login",
        None,
        json!({"employee_no": "E-001", "pin": "000000"})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(wrong.status, 422);
    assert_eq!(parse(&wrong.body)["code"], "E_PORTAL_LOGIN");

    // Correct login → token + employee payload.
    let login = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/login",
        None,
        json!({"employee_no": "E-001", "pin": issued.pin})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(login.status, 200, "{}", login.body);
    let login_json = parse(&login.body);
    let token = login_json["token"].as_str().unwrap().to_owned();
    assert_eq!(login_json["employee"]["full_name"], "Ayu Lestari");
    let auth = bearer(&token);

    // /api/me works with the bearer token; missing token fails closed.
    let me = dispatch_portal(
        Some(&mut service),
        &runtime,
        "GET",
        "/api/me",
        Some(&auth),
        b"",
    );
    assert_eq!(me.status, 200);
    assert_eq!(parse(&me.body)["employee"]["employee_no"], "E-001");
    let anonymous = dispatch_portal(Some(&mut service), &runtime, "GET", "/api/me", None, b"");
    assert_eq!(anonymous.status, 401);

    // Punch outside the 150 m radius is refused with distance in the message.
    let outside = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/punch",
        Some(&auth),
        &punch_json("in", -6.30, 106.827_153),
    );
    assert_eq!(outside.status, 422);
    assert_eq!(parse(&outside.body)["code"], "E_OUTSIDE_GEOFENCE");
    assert!(
        parse(&outside.body)["message"]
            .as_str()
            .unwrap()
            .contains("Kantor Pusat")
    );

    // Inside the geofence: check-in + check-out recorded pending.
    let punch_in = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/punch",
        Some(&auth),
        &punch_json("in", -6.175_5, 106.827_2),
    );
    assert_eq!(punch_in.status, 201, "{}", punch_in.body);
    let in_json = parse(&punch_in.body);
    let in_id: PunchId = in_json["punch"]["id"].as_str().unwrap().parse().unwrap();
    assert_eq!(in_json["punch"]["status"], "pending");
    assert_eq!(in_json["location_name"], "Kantor Pusat");
    assert_eq!(in_json["radius_m"], 150);
    // Second pending check-in is refused.
    let duplicate = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/punch",
        Some(&auth),
        &punch_json("in", -6.175_5, 106.827_2),
    );
    assert_eq!(duplicate.status, 409);
    assert_eq!(parse(&duplicate.body)["code"], "E_PORTAL_PUNCH_PENDING");

    let punch_out = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/punch",
        Some(&auth),
        &punch_json("out", -6.175_5, 106.827_2),
    );
    assert_eq!(punch_out.status, 201, "{}", punch_out.body);
    let out_id: PunchId = parse(&punch_out.body)["punch"]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // Employee history lists both pending punches.
    let attendance = dispatch_portal(
        Some(&mut service),
        &runtime,
        "GET",
        "/api/attendance?days=7",
        Some(&auth),
        b"",
    );
    assert_eq!(attendance.status, 200);
    let punches = parse(&attendance.body)["punches"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(punches.len(), 2);

    // HR inbox sees both with the employee name joined in.
    let pending = service
        .list_portal_punches(Some("pending".into()), None, None)
        .unwrap();
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].employee_name, "Ayu Lestari");
    assert_eq!(pending[0].employee_no, "E-001");

    // Both punches land in the same minute: approving Out first is fine,
    // but approving In afterwards must fail the ordering guard.
    let approved_out = service.approve_portal_punch(out_id, None).unwrap();
    assert_eq!(approved_out.status, PunchStatus::Approved);
    let ordering = service.approve_portal_punch(in_id, None).unwrap_err();
    assert_eq!(ordering.code(), "E_PUNCH_ORDER");
    // Rejecting needs a reason of 5+ chars and closes the pending punch.
    let short = service.reject_portal_punch(in_id, "ok").unwrap_err();
    assert_eq!(short.code(), "E_PUNCH_REASON");
    let rejected = service
        .reject_portal_punch(in_id, "check-in ganda di menit yang sama")
        .unwrap();
    assert_eq!(rejected.status, PunchStatus::Rejected);
    let again = service.approve_portal_punch(in_id, None).unwrap_err();
    assert_eq!(again.code(), "E_PUNCH_DECIDED");

    // Materialization: distinct-minute approved In + Out on a second
    // employee creates the day's check-in (source portal) used by payroll.
    let second = add_employee(&mut service, "E-002", "Budi Santoso");
    let today = BusinessDate::today();
    let in_punch = manual_punch(second.id, PunchKind::In, 480);
    let out_punch = manual_punch(second.id, PunchKind::Out, 1_020);
    service.store_mut().save_portal_punch(&in_punch).unwrap();
    service.store_mut().save_portal_punch(&out_punch).unwrap();
    service.approve_portal_punch(in_punch.id, None).unwrap();
    service.approve_portal_punch(out_punch.id, None).unwrap();
    let checkins = service
        .store()
        .list_checkins(&second.id, today, today)
        .unwrap();
    assert_eq!(checkins.len(), 1);
    assert_eq!(checkins[0].source, CheckinSource::Portal);
    assert_eq!(checkins[0].in_minute, 480);
    assert_eq!(checkins[0].out_minute, 1_020);

    // A pre-existing manual check-in is never overwritten by an approval.
    let third = add_employee(&mut service, "E-003", "Citra Dewi");
    service
        .record_checkin(third.id, today, 480, 1_020, CheckinSource::Manual, None)
        .unwrap();
    let third_in = manual_punch(third.id, PunchKind::In, 470);
    let third_out = manual_punch(third.id, PunchKind::Out, 1_000);
    service.store_mut().save_portal_punch(&third_in).unwrap();
    service.store_mut().save_portal_punch(&third_out).unwrap();
    service.approve_portal_punch(third_out.id, None).unwrap();
    let conflict = service.approve_portal_punch(third_in.id, None).unwrap_err();
    assert_eq!(conflict.code(), "E_CHECKIN_EXISTS");

    // Lockout after 5 wrong PINs, even with the right PIN afterwards.
    let pin3 = service.set_employee_portal_pin(third.id, None).unwrap().pin;
    for _ in 0..5 {
        let failure = dispatch_portal(
            Some(&mut service),
            &runtime,
            "POST",
            "/api/login",
            None,
            json!({"employee_no": "E-003", "pin": "999999"})
                .to_string()
                .as_bytes(),
        );
        assert_eq!(failure.status, 422);
    }
    let locked = dispatch_portal(
        Some(&mut service),
        &runtime,
        "POST",
        "/api/login",
        None,
        json!({"employee_no": "E-003", "pin": pin3})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(locked.status, 409);
    assert_eq!(parse(&locked.body)["code"], "E_PORTAL_LOCKED");
}

#[test]
fn portal_http_server_roundtrip() {
    let mut service = setup();
    let employee = add_employee(&mut service, "E-020", "Fajar Nugroho");
    service
        .save_attendance_portal_config(office_config())
        .unwrap();
    let pin = service
        .set_employee_portal_pin(employee.id, None)
        .unwrap()
        .pin;

    // Reserve a free port, then let the portal server bind it.
    let port = {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        probe.local_addr().unwrap().port()
    };
    let shared = Arc::new(Mutex::new(Some(service)));
    let runtime = Arc::new(PortalRuntime::default());
    let handle = hragents_ipc::portal::start_portal_server(
        Arc::clone(&shared),
        Arc::clone(&runtime),
        port,
        None,
    )
    .expect("portal server starts");
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    let base = format!("http://127.0.0.1:{port}");

    let health: Value = client
        .get(format!("{base}/api/health"))
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(health["ok"], true);

    let page = client.get(format!("{base}/")).send().unwrap();
    assert_eq!(page.status().as_u16(), 200);
    let html = page.text().unwrap();
    assert!(html.contains("Portal Karyawan"));

    let login: Value = client
        .post(format!("{base}/api/login"))
        .json(&json!({"employee_no": "E-020", "pin": pin}))
        .send()
        .unwrap()
        .json()
        .unwrap();
    let token = login["token"].as_str().unwrap().to_owned();
    let me = client
        .get(format!("{base}/api/me"))
        .bearer_auth(&token)
        .send()
        .unwrap();
    assert_eq!(me.status().as_u16(), 200);

    let punch = client
        .post(format!("{base}/api/punch"))
        .bearer_auth(&token)
        .json(&json!({"kind": "in", "latitude": -6.1755, "longitude": 106.8272}))
        .send()
        .unwrap();
    assert_eq!(punch.status().as_u16(), 201);
    let punch_json: Value = punch.json().unwrap();
    assert_eq!(punch_json["punch"]["status"], "pending");

    // Unauthenticated access is refused at the HTTP layer too.
    let anonymous = client.get(format!("{base}/api/attendance")).send().unwrap();
    assert_eq!(anonymous.status().as_u16(), 401);

    let attendance: Value = client
        .get(format!("{base}/api/attendance?days=7"))
        .bearer_auth(&token)
        .send()
        .unwrap()
        .json()
        .unwrap();
    assert_eq!(attendance["punches"].as_array().unwrap().len(), 1);

    drop(handle);
}

#[test]
fn complaints_two_way_thread_status_and_anonymity() {
    let mut service = setup();
    let employee = add_employee(&mut service, "E-010", "Dewi Kartika");
    let other = add_employee(&mut service, "E-011", "Eko Prasetyo");

    // Portal filing (non-anonymous).
    let complaint = service
        .portal_create_complaint(
            employee.id,
            ComplaintCategory::Attendance,
            "Lembur tidak tercatat",
            "Lembur tanggal 3 dan 4 Desember tidak muncul di rekap absensi.",
            false,
        )
        .unwrap();
    assert_eq!(complaint.status.as_str(), "open");

    // HR inbox shows the employee; detail starts with no thread messages.
    let listed = service.list_complaints(None).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].employee_name, "Dewi Kartika");
    assert_eq!(listed[0].employee_no.as_deref(), Some("E-010"));
    let detail = service.complaint_detail(complaint.id).unwrap();
    assert!(detail.messages.is_empty());

    // HR reply (no explicit status) moves open → in_review.
    let replied = service
        .reply_complaint(ComplaintReplyInput {
            complaint_id: complaint.id,
            body: Some("Kami cek ke atasan langsung; mohon konfirmasi tanggalnya.".into()),
            status: None,
        })
        .unwrap();
    assert_eq!(replied.complaint.status.as_str(), "in_review");
    assert_eq!(replied.messages.len(), 1);
    assert_eq!(replied.messages[0].author.as_str(), "hr");

    // Employee reads the reply and answers through the portal thread.
    let messages = service
        .portal_complaint_messages(employee.id, complaint.id)
        .unwrap();
    assert_eq!(messages.len(), 1);
    service
        .portal_add_complaint_message(employee.id, complaint.id, "Tanggal 3 dan 4 Desember.")
        .unwrap();
    // Another employee cannot read or write this complaint.
    let foreign = service
        .portal_complaint_messages(other.id, complaint.id)
        .unwrap_err();
    assert_eq!(foreign.code(), "E_NOT_FOUND");
    let foreign_write = service
        .portal_add_complaint_message(other.id, complaint.id, "bukan milik saya")
        .unwrap_err();
    assert_eq!(foreign_write.code(), "E_NOT_FOUND");

    // HR resolves; closed threads refuse further messages both sides.
    let resolved = service
        .reply_complaint(ComplaintReplyInput {
            complaint_id: complaint.id,
            body: Some("Sudah dikoreksi di rekap; terima kasih.".into()),
            status: Some("resolved".into()),
        })
        .unwrap();
    assert_eq!(resolved.complaint.status.as_str(), "resolved");
    let closed_reply = service
        .reply_complaint(ComplaintReplyInput {
            complaint_id: complaint.id,
            body: Some("tambahan".into()),
            status: None,
        })
        .unwrap_err();
    assert_eq!(closed_reply.code(), "E_COMPLAINT_CLOSED");
    let closed_portal = service
        .portal_add_complaint_message(employee.id, complaint.id, "tambahan")
        .unwrap_err();
    assert_eq!(closed_portal.code(), "E_COMPLAINT_CLOSED");
    // Unknown status value is refused.
    let complaint2 = service
        .portal_create_complaint(
            employee.id,
            ComplaintCategory::Payroll,
            "Slip gaji salah",
            "Potongan BPJS bulan ini terlihat berbeda dari biasanya.",
            false,
        )
        .unwrap();
    // Empty reply/status is refused on an open complaint.
    let empty = service
        .reply_complaint(ComplaintReplyInput {
            complaint_id: complaint2.id,
            body: None,
            status: None,
        })
        .unwrap_err();
    assert_eq!(empty.code(), "E_COMPLAINT_EMPTY");
    let bad_status = service
        .reply_complaint(ComplaintReplyInput {
            complaint_id: complaint2.id,
            body: None,
            status: Some("closed".into()),
        })
        .unwrap_err();
    assert_eq!(bad_status.code(), "E_COMPLAINT_STATUS");

    // Anonymous complaint: HR payload never names the employee, and the
    // audit trail for it carries no employee identifier.
    let anonymous = service
        .portal_create_complaint(
            employee.id,
            ComplaintCategory::Workplace,
            "Lingkungan kerja",
            "Ada masalah kerja sama tim yang perlu dibenahi manajemen.",
            true,
        )
        .unwrap();
    let masked = service.complaint_detail(anonymous.id).unwrap();
    assert!(masked.complaint.anonymous);
    assert_eq!(masked.complaint.employee_name, "Anonim");
    assert_eq!(masked.complaint.employee_no, None);
    let serialized = serde_json::to_string(&masked).unwrap();
    assert!(!serialized.contains(&employee.id.to_string()));
    let audit = service.audit_recent(200).unwrap();
    for entry in &audit {
        if entry.action.starts_with("complaint.") {
            let payload = serde_json::to_string(&entry.payload).unwrap();
            assert!(
                !payload.contains(&employee.id.to_string()),
                "audit payload leaked employee id: {payload}"
            );
        }
    }
    // Validation on portal filing.
    let bad_title = service
        .portal_create_complaint(
            employee.id,
            ComplaintCategory::Other,
            "ab",
            "Isi pengaduan yang cukup panjang untuk lolos validasi.",
            false,
        )
        .unwrap_err();
    assert_eq!(bad_title.code(), "E_COMPLAINT");
}

#[derive(Debug, Clone)]
struct StubRequest {
    path: String,
    auth: Option<String>,
    body: Value,
}

fn start_resend_stub() -> (Arc<Mutex<Vec<StubRequest>>>, String) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let counter = Arc::new(AtomicUsize::new(0));
    let captured = Arc::clone(&requests);
    std::thread::spawn(move || {
        for mut request in server.incoming_requests() {
            let path = request.url().to_owned();
            let auth = request
                .headers()
                .iter()
                .find(|header| {
                    header
                        .field
                        .as_str()
                        .as_str()
                        .eq_ignore_ascii_case("authorization")
                })
                .map(|header| header.value.as_str().to_owned());
            let mut raw = String::new();
            let _ = request.as_reader().read_to_string(&mut raw);
            let body = serde_json::from_str(&raw).unwrap_or(Value::Null);
            captured
                .lock()
                .unwrap()
                .push(StubRequest { path, auth, body });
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
    (requests, format!("http://127.0.0.1:{port}"))
}

#[test]
fn resend_config_delivery_automation_and_outbox() {
    let (captured, base_url) = start_resend_stub();
    // Setting the base URL globally is process-wide; no other test in
    // this binary enables email automation or the Resend key.
    unsafe {
        std::env::set_var("HRAGENTS_RESEND_BASE_URL", &base_url);
    }
    let mut service = setup();
    service.reauth(PW).unwrap();
    let view = service
        .save_email_config(EmailConfigInput {
            from_name: "HR Eval".into(),
            from_email: "hr@example.co.id".into(),
            reply_to: None,
            enabled: true,
            automation_enabled: true,
            api_key: Some("re_test_key".into()),
            clear_key: false,
        })
        .unwrap();
    assert!(view.configured);
    assert!(view.config.enabled);
    // The key is sealed/memory-only, never stored in settings.
    let stored =
        serde_json::to_string(&service.store().setting("email.resend.config").unwrap()).unwrap();
    assert!(!stored.contains("re_test_key"));
    let config_view = service.email_config().unwrap();
    assert!(config_view.configured);

    // Automation: importing a consented candidate with an email queues
    // and sends the application-received email.
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate, application) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Rama Saputra".into(),
            email: Some("rama@example.com".into()),
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    // Automated hooks only queue outbox rows; background/manual dispatch sends.
    let queued_before = service.list_email_outbox(Some(20)).unwrap();
    assert!(!queued_before.is_empty());
    assert!(
        queued_before
            .iter()
            .all(|entry| entry.status == EmailStatus::Queued)
    );
    assert!(service.dispatch_queued_emails(20).unwrap() >= 2);
    let outbox = service.list_email_outbox(Some(20)).unwrap();
    let received = outbox
        .iter()
        .find(|entry| entry.event == "application.received")
        .expect("application.received queued");
    assert_eq!(received.status, EmailStatus::Sent);
    assert_eq!(received.to_address, "rama@example.com");
    assert!(
        received
            .provider_id
            .as_deref()
            .is_some_and(|id| id.starts_with("email_stub_"))
    );
    // The imported candidate has no DCK fields, so the completeness
    // reminder is automated too and lists the missing data.
    let reminder = outbox
        .iter()
        .find(|entry| entry.event == "application.dck_incomplete")
        .expect("dck reminder queued");
    assert_eq!(reminder.status, EmailStatus::Sent);
    assert!(reminder.body.contains("Jurusan"));
    assert!(reminder.body.contains("CV"));
    {
        let requests = captured.lock().unwrap();
        let last = requests.last().unwrap();
        assert_eq!(last.path, "/emails");
        assert_eq!(last.auth.as_deref(), Some("Bearer re_test_key"));
        assert_eq!(last.body["to"][0], "rama@example.com");
        assert_eq!(last.body["from"], "HR Eval <hr@example.co.id>");
    }

    // Explicit send of a drafted candidate message marks it sent and
    // audits; a second send is refused.
    let message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Update,
            MessageChannel::Email,
            Some("Subjek pesan".into()),
            "Isi pesan untuk kandidat dari evaluasi.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    let sent = service.send_candidate_message_email(message.id).unwrap();
    assert_eq!(sent.status, EmailStatus::Sent);
    assert_eq!(sent.event, "candidate.message");
    let messages = service.list_messages(Some(application.id)).unwrap();
    let stored_message = messages.iter().find(|item| item.id == message.id).unwrap();
    assert_eq!(
        stored_message.status,
        hragents_core::hiring_comms::MessageStatus::Sent
    );
    let duplicate = service
        .send_candidate_message_email(message.id)
        .unwrap_err();
    assert_eq!(duplicate.code(), "E_MESSAGE_SENT");

    // Rejection automation: rejecting a consented candidate emails them.
    service.reauth(PW).unwrap();
    let rejected = service
        .reject_candidate(application.id, "kualifikasi belum sesuai kebutuhan tim")
        .unwrap();
    assert_eq!(rejected.stage.as_str(), "rejected");
    assert!(service.dispatch_queued_emails(20).unwrap() >= 1);
    let outbox = service.list_email_outbox(Some(20)).unwrap();
    assert!(
        outbox
            .iter()
            .any(|entry| entry.event == "candidate.rejected"
                && entry.to_address == "rama@example.com"
                && entry.status == EmailStatus::Sent)
    );

    // Test email validation + delivery.
    let bad = service.send_test_email("not-an-email").unwrap_err();
    assert_eq!(bad.code(), "E_EMAIL_TO");
    let ok = service.send_test_email("ops@example.com").unwrap();
    assert_eq!(ok.status, EmailStatus::Sent);

    // Retrying a failed outbox row delivers it.
    let failed_id = EmailId::new();
    service
        .store_mut()
        .save_email_outbox_entry(&EmailOutboxEntry {
            id: failed_id,
            message_id: None,
            event: "manual.retry".into(),
            to_address: "retry@example.com".into(),
            subject: "Retry".into(),
            body: "Retry body".into(),
            status: EmailStatus::Failed,
            provider: "resend".into(),
            provider_id: None,
            error: Some("simulated failure".into()),
            attempts: 1,
            created_at: UtcInstant::now(),
            sent_at: None,
        })
        .unwrap();
    let retried = service.retry_email_outbox(failed_id).unwrap();
    assert_eq!(retried.status, EmailStatus::Sent);
    assert_eq!(retried.attempts, 2);

    // Disabling email blocks explicit sends and automated hooks.
    service.reauth(PW).unwrap();
    let disabled = service
        .save_email_config(EmailConfigInput {
            from_name: "HR Eval".into(),
            from_email: "hr@example.co.id".into(),
            reply_to: None,
            enabled: false,
            automation_enabled: true,
            api_key: None,
            clear_key: false,
        })
        .unwrap();
    assert!(!disabled.config.enabled);
    assert!(disabled.configured, "saved key survives when not cleared");
    let blocked = service.send_test_email("ops@example.com").unwrap_err();
    assert_eq!(blocked.code(), "E_EMAIL_DISABLED");

    // Enabling with an invalid sender address fails validation.
    let invalid_config = service
        .save_email_config(EmailConfigInput {
            from_name: "HR".into(),
            from_email: "not-an-email".into(),
            reply_to: None,
            enabled: true,
            automation_enabled: false,
            api_key: None,
            clear_key: false,
        })
        .unwrap_err();
    assert_eq!(invalid_config.code(), "E_EMAIL_CONFIG");
    let _ = candidate.id;
}

#[test]
fn portal_punches_block_payroll_readiness_and_retroactive_materialization() {
    use hragents_core::money::Money;
    use hragents_core::payroll::{PayrollKind, PayrollLine, PayrollRun, PayrollTotals, RunStatus};

    let mut service = setup();
    let employee = add_employee(&mut service, "E-030", "Retro Test");
    service
        .save_attendance_portal_config(office_config())
        .unwrap();
    let today = BusinessDate::today();
    let in_punch = manual_punch(employee.id, PunchKind::In, 480);
    let out_punch = manual_punch(employee.id, PunchKind::Out, 1_020);
    service.store_mut().save_portal_punch(&in_punch).unwrap();
    service.store_mut().save_portal_punch(&out_punch).unwrap();

    // An already-approved monthly run covering this employee/period.
    let zero = Money::ZERO;
    let line = PayrollLine {
        employee_id: employee.id,
        employee_name: employee.full_name.clone(),
        base_salary: zero,
        allowances: zero,
        overtime_pay: zero,
        bonus: zero,
        additional_allowance: zero,
        gross: zero,
        bpjs_kesehatan_employee: zero,
        bpjs_jht_employee: zero,
        bpjs_jp_employee: zero,
        pph21: zero,
        other_deductions: zero,
        loan_deduction: zero,
        total_deductions: zero,
        net: zero,
        bpjs_kesehatan_employer: zero,
        bpjs_jht_employer: zero,
        bpjs_jp_employer: zero,
        bpjs_jkk_employer: zero,
        bpjs_jkm_employer: zero,
        employer_cost: zero,
        thr_months_bp: None,
        severance_pay: zero,
        leave_payout: zero,
        notes: Vec::new(),
    };
    let month_start = today.add_days(-(i64::from(today.day()) - 1));
    let mut run = PayrollRun::new(PayrollKind::Monthly, month_start, UtcInstant::now());
    run.status = RunStatus::Approved;
    run.totals = PayrollTotals::from_lines(std::slice::from_ref(&line)).unwrap();
    run.lines = vec![line];
    service.store_mut().save_payroll_run(&run).unwrap();

    // Readiness surfaces the pending punches as blocking.
    let readiness = service.payroll_readiness(run.id).unwrap();
    assert!(!readiness.ready, "{:?}", readiness.sentences);
    assert!(readiness.blocking >= 2, "{:?}", readiness.sentences);
    assert!(
        readiness
            .sentences
            .iter()
            .any(|sentence| sentence.contains("portal punch")),
        "{:?}",
        readiness.sentences
    );

    // Approving the lone In is harmless; approving the Out would
    // materialize a check-in under the approved run and must refuse.
    service.approve_portal_punch(in_punch.id, None).unwrap();
    let retroactive = service
        .approve_portal_punch(out_punch.id, None)
        .unwrap_err();
    assert_eq!(retroactive.code(), "E_PAYROLL_APPROVED");
}
