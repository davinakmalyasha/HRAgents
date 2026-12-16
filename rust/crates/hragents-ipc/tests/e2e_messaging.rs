//! WhatsApp / SMS messaging gateway service: sealed provider config,
//! queued outbox delivery against a loopback provider stub, consent and
//! STOP/START opt-out gates, Twilio signed status webhooks and the
//! dispatch drain.

use hragents_core::compliance::{ConsentPurpose, SubjectType};
use hragents_core::hiring::ConsentStatus;
use hragents_core::hiring_comms::{MessageChannel, MessageKind};
use hragents_core::messaging::{MessagingOutboxEntry, RedactedSecret, twilio_signature};
use hragents_ipc::{AppService, ImportCandidateInput, MessagingConfigInput, SetupInput};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const PW: &str = "correct horse battery staple";

#[derive(Debug, Clone)]
struct Captured {
    path: String,
    auth: Option<String>,
    content_type: Option<String>,
    body: String,
}

fn stub() -> &'static (Arc<Mutex<Vec<Captured>>>, String) {
    static STUB: OnceLock<(Arc<Mutex<Vec<Captured>>>, String)> = OnceLock::new();
    STUB.get_or_init(|| {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&captured);
        let counter = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let path = request.url().to_owned();
                let header = |name: &str| {
                    request
                        .headers()
                        .iter()
                        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
                        .map(|h| h.value.as_str().to_owned())
                };
                let auth = header("authorization");
                let content_type = header("content-type");
                let mut raw = String::new();
                let _ = request.as_reader().read_to_string(&mut raw);
                sink.lock().unwrap().push(Captured {
                    path: path.clone(),
                    auth,
                    content_type,
                    body: raw,
                });
                let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
                let response_body = if path.contains("Messages.json") {
                    json!({"sid": format!("SMstub{n:04}")}).to_string()
                } else {
                    json!({"messages": [{"id": format!("wamid.stub{n:04}")}]}).to_string()
                };
                let response = tiny_http::Response::from_string(response_body).with_header(
                    tiny_http::Header::from_bytes("Content-Type", "application/json")
                        .expect("static header"),
                );
                let _ = request.respond(response);
            }
        });
        let base = format!("http://127.0.0.1:{port}");
        unsafe {
            std::env::set_var("HRAGENTS_MESSAGING_BASE_URL", &base);
        }
        (captured, base)
    })
}

fn setup() -> AppService {
    let _ = stub();
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Gateway Eval Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service
}

fn twilio_config(enabled: bool, token: Option<&str>) -> MessagingConfigInput {
    MessagingConfigInput {
        provider: "twilio".into(),
        enabled,
        twilio_account_sid: "ACtestfixtureaccount000000000001".into(),
        twilio_sms_from: "+628123456789".into(),
        twilio_whatsapp_from: "+628123456789".into(),
        twilio_status_callback_url: None,
        meta_phone_number_id: String::new(),
        twilio_auth_token: token.map(ToOwned::to_owned),
        meta_access_token: None,
        clear_twilio_token: false,
        clear_meta_token: false,
    }
}

fn meta_config(enabled: bool, token: Option<&str>) -> MessagingConfigInput {
    MessagingConfigInput {
        provider: "meta".into(),
        enabled,
        twilio_account_sid: String::new(),
        twilio_sms_from: String::new(),
        twilio_whatsapp_from: String::new(),
        twilio_status_callback_url: None,
        meta_phone_number_id: "123456789012345".into(),
        twilio_auth_token: None,
        meta_access_token: token.map(ToOwned::to_owned),
        clear_twilio_token: false,
        clear_meta_token: false,
    }
}

fn candidate_with_phone(
    service: &mut AppService,
    phone: &str,
) -> (
    hragents_core::hiring::Candidate,
    hragents_core::hiring::Application,
) {
    let job = service.create_job("Barista", "Operasional").unwrap();
    service
        .import_candidate(ImportCandidateInput {
            full_name: "Dewi Kartika".into(),
            email: Some("dewi@example.com".into()),
            phone: Some(phone.to_owned()),
            source: "Manual".into(),
            headline: None,
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap()
}

#[test]
fn config_requires_hr_seat_and_seals_tokens() {
    use hragents_core::Role;
    let mut service = setup();
    // Enabling without any token is refused (key precondition).
    service.reauth(PW).unwrap();
    let err = service
        .save_messaging_config(twilio_config(true, None))
        .unwrap_err();
    assert_eq!(err.code(), "E_MESSAGING_KEY");

    // Non-HR seats (payroll preparer) cannot save gateway config.
    service.reauth(PW).unwrap();
    service
        .create_operator(
            "prep",
            "prep",
            "preparer password 123",
            Role::PayrollPreparer,
        )
        .unwrap();
    service.logout().ok();
    service.login("prep", "preparer password 123").unwrap();
    service.reauth("preparer password 123").unwrap();
    assert_eq!(
        service
            .save_messaging_config(twilio_config(false, None))
            .unwrap_err()
            .code(),
        "E_FORBIDDEN"
    );
    service.logout().ok();
    service.login("rina", PW).unwrap();
    service.reauth(PW).unwrap();
    let view = service
        .save_messaging_config(twilio_config(true, Some("twilio_secret_token")))
        .unwrap();
    assert!(view.config.enabled);
    assert!(view.twilio_configured);
    assert!(!view.meta_configured);
    // The token never appears in settings JSON or serialized views.
    let stored =
        serde_json::to_string(&service.store().setting("messaging.config").unwrap()).unwrap();
    assert!(!stored.contains("twilio_secret_token"));
    let view_json = serde_json::to_string(&service.messaging_config().unwrap()).unwrap();
    assert!(!view_json.contains("twilio_secret_token"));

    // Unknown provider is refused.
    service.reauth(PW).unwrap();
    let mut bad = twilio_config(false, None);
    bad.provider = "carrier_pigeon".into();
    assert_eq!(
        service.save_messaging_config(bad).unwrap_err().code(),
        "E_MESSAGING_CONFIG"
    );
}

#[test]
fn twilio_whatsapp_send_marks_message_and_respects_consent_and_opt_out() {
    let (captured, _) = stub();
    let mut service = setup();
    service.reauth(PW).unwrap();
    service
        .save_messaging_config(twilio_config(true, Some("twilio_secret_token")))
        .unwrap();
    let (candidate, application) = candidate_with_phone(&mut service, "081234567890");

    let message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Interview,
            MessageChannel::Whatsapp,
            None,
            "Halo Dewi, wawancara Anda hari Senin pukul 10.00 WIB.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    let sent = service
        .send_candidate_message_messaging(message.id, "whatsapp")
        .unwrap();
    assert_eq!(sent.status.as_str(), "sent");
    assert_eq!(sent.recipient_msisdn, "+6281234567890");
    assert!(
        sent.provider_message_id
            .as_deref()
            .is_some_and(|id| id.starts_with("SMstub"))
    );
    let stored = service
        .store()
        .list_messages(None)
        .unwrap()
        .into_iter()
        .find(|m| m.id == message.id)
        .unwrap();
    assert_eq!(
        stored.status,
        hragents_core::hiring_comms::MessageStatus::Sent
    );

    {
        let requests = captured.lock().unwrap();
        let req = requests
            .iter()
            .rev()
            .find(|r| r.body.contains("wawancara"))
            .expect("twilio request captured");
        assert!(
            req.path
                .contains("ACtestfixtureaccount000000000001/Messages.json")
        );
        assert_eq!(
            req.auth.as_deref(),
            Some("Basic QUN0ZXN0Zml4dHVyZWFjY291bnQwMDAwMDAwMDAwMDE6dHdpbGlvX3NlY3JldF90b2tlbg==")
        );
        assert!(req.body.contains("To=whatsapp%3A%2B6281234567890"));
        assert!(req.body.contains("From=whatsapp%3A%2B628123456789"));
        assert_eq!(
            req.content_type.as_deref(),
            Some("application/x-www-form-urlencoded")
        );
    }

    // A second send of a Sent message is refused.
    service.reauth(PW).unwrap();
    assert_eq!(
        service
            .send_candidate_message_messaging(message.id, "whatsapp")
            .unwrap_err()
            .code(),
        "E_MESSAGE_SENT"
    );

    // Inbound STOP opts the channel out; a fresh message is blocked.
    let stopped = service
        .apply_inbound_messaging_keyword("whatsapp", "081234567890", "STOP")
        .unwrap();
    assert_eq!(stopped, Some(true));
    let blocked = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Update,
            MessageChannel::Whatsapp,
            None,
            "Pesan kedua yang seharusnya diblokir setelah STOP.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    let err = service
        .send_candidate_message_messaging(blocked.id, "whatsapp")
        .unwrap_err();
    assert_eq!(err.code(), "E_MESSAGING_OPTED_OUT");

    // START lifts the opt-out (channel-level only).
    assert_eq!(
        service
            .apply_inbound_messaging_keyword("whatsapp", "081234567890", "start")
            .unwrap(),
        Some(false)
    );

    // Draft before withdrawing consent; sending after withdrawal is blocked.
    let blocked2 = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Update,
            MessageChannel::Whatsapp,
            None,
            "Pesan yang seharusnya diblokir karena consent ditarik.",
        )
        .unwrap();
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.id.to_string(),
            "kandidat menarik persetujuan pemrosesan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    service.reauth(PW).unwrap();
    assert_eq!(
        service
            .send_candidate_message_messaging(blocked2.id, "whatsapp")
            .unwrap_err()
            .code(),
        "E_CONSENT_WITHDRAWN"
    );
}

#[test]
fn twilio_status_webhook_requires_signature_and_ignores_regressions() {
    let mut service = setup();
    service.reauth(PW).unwrap();
    service
        .save_messaging_config(twilio_config(true, Some("twilio_secret_token")))
        .unwrap();
    let (candidate, application) = candidate_with_phone(&mut service, "081299998888");
    let message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Update,
            MessageChannel::Whatsapp,
            None,
            "Pesan untuk menguji webhook status pengiriman.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    let sent = service
        .send_candidate_message_messaging(message.id, "whatsapp")
        .unwrap();
    let sid = sent.provider_message_id.clone().unwrap();
    let url = "https://hr.example.com/api/webhooks/twilio";
    let secret = RedactedSecret::new("twilio_secret_token").unwrap();

    let params = vec![
        ("MessageSid".to_owned(), sid.clone()),
        ("MessageStatus".to_owned(), "delivered".to_owned()),
    ];
    // Bad signature fails closed.
    assert_eq!(
        service
            .apply_twilio_webhook(url, &params, "AAAA")
            .unwrap_err()
            .code(),
        "E_WEBHOOK_SIGNATURE"
    );

    let signature = twilio_signature(&secret, url, &params);
    let updated = service
        .apply_twilio_webhook(url, &params, &signature)
        .unwrap()
        .expect("matched outbox row");
    assert_eq!(updated.status.as_str(), "delivered");

    // A stale queued callback must not regress the status.
    let stale = vec![
        ("MessageSid".to_owned(), sid.clone()),
        ("MessageStatus".to_owned(), "queued".to_owned()),
    ];
    let stale_sig = twilio_signature(&secret, url, &stale);
    let after_stale = service
        .apply_twilio_webhook(url, &stale, &stale_sig)
        .unwrap()
        .unwrap();
    assert_eq!(after_stale.status.as_str(), "delivered");

    // Unknown provider id is acknowledged as unmatched.
    let unknown = vec![
        ("MessageSid".to_owned(), "SMdoesnotexist".to_owned()),
        ("MessageStatus".to_owned(), "delivered".to_owned()),
    ];
    let unknown_sig = twilio_signature(&secret, url, &unknown);
    assert!(
        service
            .apply_twilio_webhook(url, &unknown, &unknown_sig)
            .unwrap()
            .is_none()
    );
}

#[test]
fn meta_whatsapp_send_uses_graph_payload_and_status_webhook() {
    let (captured, _) = stub();
    let mut service = setup();
    service.reauth(PW).unwrap();
    service
        .save_messaging_config(meta_config(true, Some("meta_secret_token")))
        .unwrap();
    let (candidate, application) = candidate_with_phone(&mut service, "081211112222");
    let message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Offer,
            MessageChannel::Whatsapp,
            None,
            "Halo, tawaran kerja Anda sudah dikirim melalui email.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    let sent = service
        .send_candidate_message_messaging(message.id, "whatsapp")
        .unwrap();
    let provider_id = sent.provider_message_id.clone().unwrap();
    assert!(provider_id.starts_with("wamid.stub"));
    {
        let requests = captured.lock().unwrap();
        let req = requests
            .iter()
            .rev()
            .find(|r| r.body.contains("tawaran kerja Anda"))
            .expect("meta request captured");
        assert!(req.path.contains("/123456789012345/") && req.path.ends_with("/messages"));
        assert_eq!(req.auth.as_deref(), Some("Bearer meta_secret_token"));
        let body: Value = serde_json::from_str(&req.body).unwrap();
        assert_eq!(body["messaging_product"], "whatsapp");
        assert_eq!(body["to"], "6281211112222");
        assert_eq!(body["type"], "text");
    }

    // Meta status webhook (sent → read).
    let payload = json!({
        "entry": [{"changes": [{"value": {"statuses": [
            {"id": provider_id, "status": "delivered", "timestamp": "1700000000"}
        ]}}]}]
    });
    let updated = service.apply_meta_webhook(&payload).unwrap();
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].status.as_str(), "delivered");

    // Sending SMS through the Meta provider is unsupported by construction.
    let sms_message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Update,
            MessageChannel::Note,
            None,
            "Pesan yang tidak akan terkirim lewat SMS Meta.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    assert_eq!(
        service
            .send_candidate_message_messaging(sms_message.id, "sms")
            .unwrap_err()
            .code(),
        "E_PROVIDER_UNSUPPORTED"
    );
}

#[test]
fn dispatch_drain_rechecks_consent_and_opt_out_before_sending() {
    let mut service = setup();
    service.reauth(PW).unwrap();
    service
        .save_messaging_config(twilio_config(true, Some("twilio_secret_token")))
        .unwrap();
    let (candidate, application) = candidate_with_phone(&mut service, "081277776666");
    let (withdrawn_candidate, withdrawn_application) =
        candidate_with_phone(&mut service, "081255554444");

    // Queue three automated rows directly: one deliverable, one opted-out,
    // one whose candidate consent was withdrawn after queueing.
    let now = hragents_core::time::UtcInstant::now();
    let mut ok_entry = MessagingOutboxEntry::new(
        "twilio",
        "whatsapp",
        "+6281277776666",
        "recruitment",
        "Pesan otomatis yang boleh terkirim.",
        "automation",
        now,
    );
    ok_entry.candidate_id = Some(candidate.id);
    ok_entry.application_id = Some(application.id);

    let mut opted = ok_entry.clone();
    opted.id = hragents_core::ids::MessagingId::new();
    opted.channel = "sms".into();
    opted.recipient_msisdn = "+6281299990000".into();
    opted.body = "Pesan SMS untuk nomor yang sudah opt-out.".into();

    let mut withdrawn = ok_entry.clone();
    withdrawn.id = hragents_core::ids::MessagingId::new();
    withdrawn.channel = "sms".into();
    withdrawn.recipient_msisdn = "+6281255554444".into();
    withdrawn.candidate_id = Some(withdrawn_candidate.id);
    withdrawn.application_id = Some(withdrawn_application.id);
    withdrawn.body = "Pesan SMS untuk kandidat yang menarik persetujuan.".into();

    service
        .store_mut()
        .save_messaging_outbox_entry(&ok_entry)
        .unwrap();
    service
        .store_mut()
        .save_messaging_outbox_entry(&opted)
        .unwrap();
    service
        .store_mut()
        .save_messaging_outbox_entry(&withdrawn)
        .unwrap();
    assert_eq!(
        service
            .apply_inbound_messaging_keyword("sms", "+6281299990000", "STOP")
            .unwrap(),
        Some(true)
    );
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &withdrawn_candidate.id.to_string(),
            "kandidat menarik persetujuan pemrosesan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();

    let delivered = service.dispatch_queued_messaging(10).unwrap();
    assert_eq!(delivered, 1, "only the consented, non-opted-out row sends");
    let outbox = service.list_messaging_outbox(Some(20)).unwrap();
    let ok_saved = outbox.iter().find(|e| e.id == ok_entry.id).unwrap();
    assert_eq!(ok_saved.status.as_str(), "sent");
    assert!(
        ok_saved
            .provider_message_id
            .as_deref()
            .is_some_and(|id| id.starts_with("SMstub"))
    );
    let opted_saved = outbox.iter().find(|e| e.id == opted.id).unwrap();
    assert_eq!(opted_saved.status.as_str(), "failed");
    assert_eq!(
        opted_saved.error_code.as_deref(),
        Some("E_MESSAGING_OPTED_OUT")
    );
    let withdrawn_saved = outbox.iter().find(|e| e.id == withdrawn.id).unwrap();
    assert_eq!(withdrawn_saved.status.as_str(), "failed");
    // Unlinked row: the block comes from the candidate-by-phone consent lookup.
    assert_eq!(
        withdrawn_saved.error_code.as_deref(),
        Some("E_CONSENT_REQUIRED")
    );
}
