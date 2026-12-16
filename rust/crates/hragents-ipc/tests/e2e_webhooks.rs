//! Portal-hosted provider webhooks: Twilio status + inbound STOP/START,
//! Meta WhatsApp status, and the signed psych-test provider push. All
//! endpoints fail closed on missing/invalid signatures; provider bodies
//! never set HR cutoffs or pass/fail verdicts.

use hragents_core::compliance::{ConsentPurpose, SubjectType};
use hragents_core::hiring::ConsentStatus;
use hragents_core::hiring_comms::{MessageChannel, MessageKind};
use hragents_core::ids::ApplicationId;
use hragents_core::messaging::{RedactedSecret, twilio_signature};
use hragents_ipc::portal::dispatch_webhook_request;
use hragents_ipc::{
    AppService, ImportCandidateInput, MessagingConfigInput, PsychProviderConfigInput, SetupInput,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};

const PW: &str = "correct horse battery staple";

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct Captured {
    path: String,
    body: String,
}

fn stub() -> &'static (Arc<Mutex<Vec<Captured>>>, String) {
    static STUB: OnceLock<(Arc<Mutex<Vec<Captured>>>, String)> = OnceLock::new();
    STUB.get_or_init(|| {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&captured);
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let path = request.url().to_owned();
                let mut raw = String::new();
                let _ = request.as_reader().read_to_string(&mut raw);
                sink.lock().unwrap().push(Captured {
                    path: path.clone(),
                    body: raw,
                });
                let response_body = if path.contains("Messages.json") {
                    json!({"sid": "SMhookstub0001"}).to_string()
                } else {
                    json!({"messages": [{"id": "wamid.stubhook0001"}]}).to_string()
                };
                let response = tiny_http::Response::from_string(response_body);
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
            company_name: "Hook Eval Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service
}

fn twilio_config() -> MessagingConfigInput {
    MessagingConfigInput {
        provider: "twilio".into(),
        enabled: true,
        twilio_account_sid: "ACtestfixtureaccount000000000001".into(),
        twilio_sms_from: "+628123456789".into(),
        twilio_whatsapp_from: "+628123456789".into(),
        twilio_status_callback_url: Some("https://hr.example.com/api/webhooks/twilio".into()),
        meta_phone_number_id: String::new(),
        twilio_auth_token: Some("twilio_secret_token".into()),
        meta_access_token: None,
        clear_twilio_token: false,
        clear_meta_token: false,
    }
}

fn candidate(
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

fn header(name: &str, value: &str) -> Vec<(String, String)> {
    vec![(name.to_ascii_lowercase(), value.to_owned())]
}

fn exclusions() -> (Arc<Mutex<Vec<Captured>>>, String) {
    let (captured, base) = stub();
    (Arc::clone(captured), base.clone())
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| {
            format!(
                "{}={}",
                key.replace(' ', "%20"),
                value
                    .replace('+', "%2B")
                    .replace(' ', "%20")
                    .replace(':', "%3A")
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

#[test]
fn twilio_status_and_inbound_stop_webhooks() {
    let _ = exclusions();
    let mut service = setup();
    service.reauth(PW).unwrap();
    service.save_messaging_config(twilio_config()).unwrap();
    let (candidate, application) = candidate(&mut service, "081234567890");
    let message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Interview,
            MessageChannel::Whatsapp,
            None,
            "Undangan wawancara lewat webhook test.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    let sent = service
        .send_candidate_message_messaging(message.id, "whatsapp")
        .unwrap();
    let sid = sent.provider_message_id.clone().unwrap();

    // Missing signature → 401.
    let body = form(&[("MessageSid", &sid), ("MessageStatus", "delivered")]);
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/twilio",
        &[],
        Some("application/x-www-form-urlencoded"),
        body.as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 401);

    // Valid signature (rebuilt over the exact canonical param set).
    let url = "https://hr.example.com/api/webhooks/twilio";
    let params = vec![
        ("MessageSid".to_owned(), sid.clone()),
        ("MessageStatus".to_owned(), "delivered".to_owned()),
    ];
    let secret = RedactedSecret::new("twilio_secret_token").unwrap();
    let sig = twilio_signature(&secret, url, &params);
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/twilio",
        &header("x-twilio-signature", &sig),
        Some("application/x-www-form-urlencoded"),
        body.as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 200);
    let payload: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(payload["matched"], true);
    assert_eq!(payload["status"], "delivered");

    // Inbound STOP via form params, signed over the URL + sorted params.
    let stop_params = vec![
        ("From".to_owned(), "whatsapp:+6281234567890".to_owned()),
        ("Body".to_owned(), "STOP".to_owned()),
    ];
    let stop_sig = twilio_signature(&secret, url, &stop_params);
    let stop_body = format!("From={}&Body=STOP", "whatsapp%3A%2B6281234567890");
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/twilio",
        &header("x-twilio-signature", &stop_sig),
        Some("application/x-www-form-urlencoded"),
        stop_body.as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 200, "{}", response.body);
    let payload: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(payload["opt_out"], true);
    assert!(
        service
            .store()
            .messaging_opted_out("whatsapp", "+6281234567890")
            .unwrap()
    );

    // Wrong content type is refused before any parsing.
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/twilio",
        &header("x-twilio-signature", &sig),
        Some("application/json"),
        body.as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 415);
}

#[test]
fn meta_status_webhook_routes_through_the_boundary() {
    let _ = exclusions();
    let mut service = setup();
    service.reauth(PW).unwrap();
    let mut config = twilio_config();
    config.provider = "meta".into();
    config.twilio_account_sid = String::new();
    config.twilio_sms_from = String::new();
    config.twilio_whatsapp_from = String::new();
    config.twilio_status_callback_url = None;
    config.twilio_auth_token = None;
    config.meta_phone_number_id = "123456789012345".into();
    config.meta_access_token = Some("meta_secret_token".into());
    service.save_messaging_config(config).unwrap();
    let (candidate, application) = candidate(&mut service, "081211112222");
    let message = service
        .draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Offer,
            MessageChannel::Whatsapp,
            None,
            "Tawaran kerja lewat Meta webhook test.",
        )
        .unwrap();
    service.reauth(PW).unwrap();
    let sent = service
        .send_candidate_message_messaging(message.id, "whatsapp")
        .unwrap();
    let provider_id = sent.provider_message_id.clone().unwrap();
    let payload = json!({
        "entry": [{"changes": [{"value": {"statuses": [
            {"id": provider_id, "status": "read", "timestamp": "1700000000"}
        ]}}]}]
    });
    let body = payload.to_string();
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/meta",
        &[],
        Some("application/json"),
        body.as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 200, "{}", response.body);
    let out = service.list_messaging_outbox(Some(5)).unwrap();
    assert_eq!(out[0].status.as_str(), "read");
}

#[test]
fn psych_provider_signed_push_derives_verdict_from_hr_cutoffs() {
    let _ = exclusions();
    let mut service = setup();
    service.reauth(PW).unwrap();
    service
        .save_psych_provider_config(PsychProviderConfigInput {
            provider_id: "psikotes-abc".into(),
            min_aptitude_bp: Some(6500),
            required_scale_minimums: [("Kecerdasan".to_owned(), 60.0)].into_iter().collect(),
            provider_secret: Some("psych_shared_secret".into()),
            clear_secret: false,
        })
        .unwrap();
    let (_candidate, application) = candidate(&mut service, "081200001111");
    let application_id: ApplicationId = application.id;

    let payload = json!({
        "provider_id": "psikotes-abc",
        "provider_result_id": "RES-2026-0001",
        "application_id": application_id.to_string(),
        "scales": {"Kecerdasan": 72.5, "Stabilitas": 55.0},
        "aptitude_bp": 7000,
        "provider_band": "Di atas rata-rata",
        "dominant_bucket": "D",
    });
    // Compute the expected signature via the canonical implementation.
    let input: hragents_ipc::PsychProviderResultInput = serde_json::from_value(json!({
        "provider_id": "psikotes-abc",
        "provider_result_id": "RES-2026-0001",
        "application_id": application_id.to_string(),
        "scales": {"Kecerdasan": 72.5, "Stabilitas": 55.0},
        "aptitude_bp": 7000,
        "provider_band": "Di atas rata-rata",
        "dominant_bucket": "D",
        "min_aptitude_bp": 6500,
        "required_scale_minimums": {"Kecerdasan": 60.0},
    }))
    .unwrap();
    let signature = AppService::psych_provider_signature_hex(&input, "psych_shared_secret");

    // Bad signature → 401.
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/psych-provider",
        &header("x-psych-signature", "00"),
        Some("application/json"),
        payload.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 401, "{}", response.body);

    // Missing signature header → 401.
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/psych-provider",
        &[],
        Some("application/json"),
        payload.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 401);

    // Signed correctly → 200; verdict derived from HR cutoffs, not the body.
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/psych-provider",
        &header("x-psych-signature", &signature),
        Some("application/json"),
        payload.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 200, "{}", response.body);
    let body: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["passed_standard"], true);
    let assessment_id: hragents_core::ids::AssessmentId =
        serde_json::from_value(body["assessment_id"].clone()).unwrap();
    let assessment = service.store().assessment(assessment_id).unwrap();
    assert_eq!(assessment.source, "psych_provider:psikotes-abc");
    assert_eq!(assessment.passed_standard, Some(true));

    // A provider "verdict" field is rejected outright.
    let smuggling = json!({
        "provider_id": "psikotes-abc",
        "provider_result_id": "RES-2026-0002",
        "application_id": application_id.to_string(),
        "scales": {},
        "aptitude_bp": 7000,
        "provider_band": "Lolos",
        "passed_standard": true,
    });
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/psych-provider",
        &header("x-psych-signature", &signature),
        Some("application/json"),
        smuggling.to_string().as_bytes(),
    )
    .unwrap();
    assert!(
        response.status == 422 || response.status == 409,
        "provider verdict must be refused: {} {}",
        response.status,
        response.body
    );

    // A body naming a different provider is refused.
    let wrong_provider = json!({
        "provider_id": "other-provider",
        "provider_result_id": "RES-2026-0003",
        "application_id": application_id.to_string(),
        "scales": {},
        "aptitude_bp": 7000,
        "provider_band": "Lolos",
    });
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/psych-provider",
        &header("x-psych-signature", &signature),
        Some("application/json"),
        wrong_provider.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(response.status, 422);

    // Withdrawn consent blocks the import.
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &_candidate.id.to_string(),
            "kandidat menarik persetujuan pemrosesan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    let third = json!({
        "provider_id": "psikotes-abc",
        "provider_result_id": "RES-2026-0004",
        "application_id": application_id.to_string(),
        "scales": {"Kecerdasan": 72.5},
        "aptitude_bp": 7000,
        "provider_band": "Lolos",
    });
    let third_input: hragents_ipc::PsychProviderResultInput = serde_json::from_value(json!({
        "provider_id": "psikotes-abc",
        "provider_result_id": "RES-2026-0004",
        "application_id": application_id.to_string(),
        "scales": {"Kecerdasan": 72.5},
        "aptitude_bp": 7000,
        "provider_band": "Lolos",
        "min_aptitude_bp": 6500,
        "required_scale_minimums": {"Kecerdasan": 60.0},
    }))
    .unwrap();
    let third_sig = AppService::psych_provider_signature_hex(&third_input, "psych_shared_secret");
    let response = dispatch_webhook_request(
        &mut service,
        "POST",
        "/api/webhooks/psych-provider",
        &header("x-psych-signature", &third_sig),
        Some("application/json"),
        third.to_string().as_bytes(),
    )
    .unwrap();
    assert!(
        response.status == 409 || response.status == 422,
        "{}",
        response.body
    );
    assert!(response.body.contains("CONSENT"), "{}", response.body);
}
