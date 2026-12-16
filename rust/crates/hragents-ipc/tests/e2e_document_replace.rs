//! Document replace e2e: negative refusals first (short reason,
//! unknown id, identical bytes, wrong role, offer-letter and
//! locked-transcript references, double replace), then the atomic
//! happy path with lineage, blob retention, active-list exclusion,
//! and the named-operator audit entry.

use hragents_core::Role;
use hragents_core::hiring::{ConsentStatus, Dimension, Rubric};
use hragents_core::ids::DocumentId;
use hragents_core::interview::{ScorecardRating, TranscriptEvidence};
use hragents_core::people::{DocumentOwnerType, DocumentStatus};
use hragents_core::time::{BusinessDate, UtcInstant};
use hragents_ipc::document_replace::DocumentReplaceInput;
use hragents_ipc::{AppService, ImportCandidateInput, SetupInput};

const PW: &str = "correct horse battery staple";
const OLD_BYTES: &[u8] = b"old-ktp-scan-bytes";
const NEW_BYTES: &[u8] = b"corrected-ktp-scan-bytes";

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

fn seed_candidate(
    service: &mut AppService,
) -> (
    hragents_core::ids::CandidateId,
    hragents_core::ids::ApplicationId,
) {
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate, application) = service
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
    (candidate.id, application.id)
}

fn upload_old(
    service: &mut AppService,
    candidate_id: hragents_core::ids::CandidateId,
) -> hragents_core::people::Document {
    service
        .upload_document_with_expiry(
            DocumentOwnerType::Candidate,
            &candidate_id.to_string(),
            "ktp-old.pdf",
            "application/pdf",
            OLD_BYTES.to_vec(),
            Some(BusinessDate::parse("2028-01-01").unwrap()),
        )
        .unwrap()
}

fn replace_input(bytes: &[u8]) -> DocumentReplaceInput {
    DocumentReplaceInput {
        filename: "ktp-corrected.pdf".into(),
        mime_type: "application/pdf".into(),
        bytes: bytes.to_vec(),
        expires_on: None,
        tags: vec!["ktp".into(), "corrected".into()],
    }
}

fn active_ids(
    service: &AppService,
    candidate_id: hragents_core::ids::CandidateId,
) -> Vec<DocumentId> {
    service
        .list_documents(DocumentOwnerType::Candidate, &candidate_id.to_string())
        .unwrap()
        .into_iter()
        .map(|document| document.id)
        .collect()
}

#[test]
fn short_reason_unknown_id_and_identical_bytes_are_refused() {
    let mut service = service();
    let (candidate_id, _application_id) = seed_candidate(&mut service);
    let old = upload_old(&mut service, candidate_id);

    // Short reason: refused, old document stays active.
    let err = service
        .replace_document(old.id, replace_input(NEW_BYTES), "bad")
        .unwrap_err();
    assert_eq!(err.code(), "E_DOCUMENT_REPLACE_REASON");
    assert!(active_ids(&service, candidate_id).contains(&old.id));

    // Empty replacement bytes mirror the upload gate.
    let err = service
        .replace_document(old.id, replace_input(b""), "wrong file uploaded")
        .unwrap_err();
    assert_eq!(err.code(), "E_DOCUMENT_EMPTY");

    // Identical bytes are a no-op replace and are refused.
    let err = service
        .replace_document(old.id, replace_input(OLD_BYTES), "wrong file uploaded")
        .unwrap_err();
    assert_eq!(err.code(), "E_DOCUMENT_REPLACE_IDENTICAL");
    assert!(active_ids(&service, candidate_id).contains(&old.id));

    // Unknown old id is a clean store NotFound, not a panic.
    let err = service
        .replace_document(
            DocumentId::new(),
            replace_input(NEW_BYTES),
            "wrong file uploaded",
        )
        .unwrap_err();
    assert_eq!(err.code(), "E_STORE");
    let _ = candidate_id;
}

#[test]
fn wrong_role_operator_is_refused() {
    let mut service = service();
    let (candidate_id, _application_id) = seed_candidate(&mut service);
    let old = upload_old(&mut service, candidate_id);

    service.reauth(PW).unwrap();
    service
        .create_operator(
            "auditor",
            "auditor",
            "second operator password",
            Role::ReadOnlyAuditor,
        )
        .unwrap();
    service.logout().ok();
    service
        .login("auditor", "second operator password")
        .unwrap();

    let err = service
        .replace_document(old.id, replace_input(NEW_BYTES), "wrong file uploaded")
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");
    assert!(active_ids(&service, candidate_id).contains(&old.id));
    assert!(
        !service
            .document_lineage(old.id)
            .unwrap()
            .replaced_by_document_id
            .is_some()
    );
}

#[test]
fn replace_records_lineage_retains_old_blob_and_leaves_active_lists() {
    let mut service = service();
    let (candidate_id, _application_id) = seed_candidate(&mut service);
    let old = upload_old(&mut service, candidate_id);

    // Seed the denormalized candidate list so the swap is observable.
    let mut candidate = service.candidate(candidate_id).unwrap();
    candidate.document_ids.push(old.id);
    service.store_mut().save_candidate(&candidate).unwrap();

    let new = service
        .replace_document(old.id, replace_input(NEW_BYTES), "wrong file uploaded")
        .unwrap();

    // New row: explicit metadata only (no inherited 2028 expiry),
    // pending like a fresh upload, same owner, recorded hash.
    assert_ne!(new.id, old.id);
    assert_eq!(new.owner_type, DocumentOwnerType::Candidate);
    assert_eq!(new.owner_id, candidate_id.to_string());
    assert_eq!(new.filename, "ktp-corrected.pdf");
    assert_eq!(new.expires_on, None);
    assert_eq!(new.tags, vec!["ktp".to_owned(), "corrected".to_owned()]);
    assert_eq!(new.status, DocumentStatus::Pending);
    assert_eq!(new.sha256, hragents_core::audit::hex_sha256(NEW_BYTES));
    assert_eq!(new.size_bytes, NEW_BYTES.len() as i64);

    // Lineage both ways; old row and blob retained for audit.
    let new_lineage = service.document_lineage(new.id).unwrap();
    assert_eq!(new_lineage.replaces_document_id, Some(old.id));
    assert_eq!(new_lineage.replaced_by_document_id, None);
    let old_lineage = service.document_lineage(old.id).unwrap();
    assert_eq!(old_lineage.replaced_by_document_id, Some(new.id));
    assert_eq!(service.store().document(old.id).unwrap().id, old.id);
    let (_, old_bytes) = service.read_document(old.id).unwrap();
    assert_eq!(old_bytes, OLD_BYTES, "old blob must be retained untouched");
    let (_, new_bytes) = service.read_document(new.id).unwrap();
    assert_eq!(new_bytes, NEW_BYTES);

    // Active lists/search exclude the retired document by default;
    // the explicit include-replaced variants surface it again.
    assert_eq!(active_ids(&service, candidate_id), vec![new.id]);
    let all = service
        .list_documents_including_replaced(DocumentOwnerType::Candidate, &candidate_id.to_string())
        .unwrap();
    assert_eq!(all.len(), 2);
    let hits = service.search_all_documents("ktp", 10).unwrap();
    assert!(hits.iter().any(|hit| hit.id == new.id));
    assert!(
        hits.iter().all(|hit| hit.id != old.id),
        "replaced doc must leave vault search"
    );
    let hits_all = service
        .search_documents_including_replaced("ktp", 10, None, None, None)
        .unwrap();
    assert!(hits_all.iter().any(|hit| hit.id == old.id));

    // Candidate document list swaps old -> new in place.
    let candidate = service.candidate(candidate_id).unwrap();
    assert_eq!(candidate.document_ids, vec![new.id]);

    // Named-operator audit under the new document id.
    let audit = service.audit_recent(30).unwrap();
    let entry = audit
        .iter()
        .find(|entry| entry.action == "document.replaced")
        .expect("document.replaced audit entry");
    assert_eq!(entry.subject_id, new.id.to_string());
    assert_eq!(entry.payload["old_document_id"], old.id.to_string());
    assert_eq!(entry.payload["reason"], "wrong file uploaded");

    // Replacing the already-replaced document again is refused.
    let err = service
        .replace_document(
            old.id,
            replace_input(b"third-version-bytes"),
            "wrong file uploaded",
        )
        .unwrap_err();
    assert_eq!(err.code(), "E_DOCUMENT_ALREADY_REPLACED");
    assert_eq!(active_ids(&service, candidate_id), vec![new.id]);
}

#[test]
fn offer_letter_document_cannot_be_replaced() {
    let mut service = service();
    let (candidate_id, application_id) = seed_candidate(&mut service);
    let old = upload_old(&mut service, candidate_id);

    let mut offer = hragents_core::hiring_comms::Offer::draft(
        application_id,
        "Backend Engineer",
        None,
        None,
        None,
        None,
        UtcInstant::now(),
    )
    .unwrap();
    offer.letter_document_id = Some(old.id);
    service.store_mut().save_offer(&offer).unwrap();

    let err = service
        .replace_document(old.id, replace_input(NEW_BYTES), "wrong file uploaded")
        .unwrap_err();
    assert_eq!(err.code(), "E_DOCUMENT_IN_USE");
    assert!(active_ids(&service, candidate_id).contains(&old.id));
    assert!(
        service
            .document_lineage(old.id)
            .unwrap()
            .replaced_by_document_id
            .is_none()
    );
}

const TRANSCRIPT: &str = "Interviewer: Tell me about your migration work.\n\nCandidate: I shipped the payment migration with zero downtime for 40k users.\n\nCandidate: I also wrote the runbook so on-call could roll back in minutes.";

#[test]
fn transcript_locked_by_submitted_scorecard_cannot_be_replaced() {
    let mut service = service();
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
    let (candidate, application) = service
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

    let session = service
        .create_interview_session(application.id, None)
        .unwrap();
    let view = service
        .save_interview_transcript(session.id, TRANSCRIPT, true)
        .unwrap();
    let transcript_id = view.session.transcript_document_id.unwrap();

    // A submitted scorecard locks the transcript under the interview
    // transcript rule; generic document replace must refuse it too.
    let ratings: Vec<ScorecardRating> = ["skills", "impact"]
        .into_iter()
        .map(|dimension| ScorecardRating {
            dimension_key: dimension.into(),
            rating: 4,
            rationale: "answered with concrete, specific evidence".into(),
            evidence: vec![TranscriptEvidence {
                dimension_key: dimension.into(),
                span_index: 0,
                quote: "I shipped the payment migration with zero downtime for 40k users.".into(),
                ai_extracted: false,
            }],
        })
        .collect();
    service
        .save_interview_scorecard(session.id, ratings, true)
        .unwrap();

    let err = service
        .replace_document(
            transcript_id,
            replace_input(NEW_BYTES),
            "wrong file uploaded",
        )
        .unwrap_err();
    assert_eq!(err.code(), "E_DOCUMENT_IN_USE");
    assert!(service.store().document(transcript_id).is_ok());
    assert!(
        service
            .document_lineage(transcript_id)
            .unwrap()
            .replaced_by_document_id
            .is_none()
    );
    let _ = candidate.id;
}
