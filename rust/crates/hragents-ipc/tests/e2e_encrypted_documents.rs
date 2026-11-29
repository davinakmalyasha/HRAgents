#![cfg(feature = "sqlcipher")]

//! Packaged-path evidence: the desktop always opens an encrypted database and
//! derives a document key, so uploaded files are ciphertext on disk. Extraction
//! must decrypt before it parses. The keyless in-memory tests cannot see this.

use base64::Engine;
use hragents_core::hiring::{ConsentStatus, Dimension, Rubric};
use hragents_core::people::DocumentOwnerType;
use hragents_ipc::{AppService, BatchFileInput, ImportCandidateInput, SetupInput};

const PASSWORD: &str = "correct horse battery staple";

fn rubric() -> Rubric {
    Rubric {
        id: "backend-v1".into(),
        name: "Backend".into(),
        dimensions: vec![
            Dimension {
                key: "skills".into(),
                label: "Technical skills".into(),
                weight_bp: 6_000,
            },
            Dimension {
                key: "impact".into(),
                label: "Impact and ownership".into(),
                weight_bp: 4_000,
            },
        ],
        merit_floor_bp: 6_000,
        sigma_limit_bp: 500,
    }
}

#[test]
fn batch_intake_grants_consent_and_scores_from_the_stored_cv() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    let key = hragents_store::keyvault::generate_key().unwrap();
    let mut service = AppService::open_encrypted(&db, &key).unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PASSWORD.into(),
        })
        .unwrap();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    service.save_job_rubric(job.id, rubric()).unwrap();
    let body = "Dimas Pratama — dimas@example.com\n\
                Built a Rust ingestion pipeline handling 2M events per day. \
                Reduced p99 latency from 900ms to 180ms across checkout.";
    let outcome = service
        .import_candidates_batch(
            job.id,
            vec![BatchFileInput {
                filename: "dimas-cv.txt".into(),
                mime_type: "text/plain".into(),
                base64: base64::engine::general_purpose::STANDARD.encode(body.as_bytes()),
                tags: Vec::new(),
            }],
        )
        .unwrap();
    assert_eq!(outcome.imported, 1);
    assert_eq!(service.grant_batch_consent(&outcome.batch_id).unwrap(), 1);
    let scored = service.score_import_batch(&outcome.batch_id).unwrap();
    assert_eq!(scored.scored, 1);
    assert_eq!(scored.skipped_no_consent, 0);
    assert_eq!(scored.failed, 0);
    let candidate_id = outcome.items[0].candidate_id.clone().unwrap();
    assert_eq!(
        service
            .candidate(candidate_id.parse().unwrap())
            .unwrap()
            .email
            .as_deref(),
        Some("dimas@example.com")
    );
    let application_id = outcome.items[0].application_id.clone().unwrap();
    let evaluation = service
        .evaluation_for(application_id.parse().unwrap())
        .unwrap()
        .expect("batch item was scored");
    assert!(evaluation.overall_bp > 0);
    assert!(
        evaluation
            .evidence
            .iter()
            .any(|evidence| evidence.quote.contains("Rust"))
    );
}

#[test]
fn encrypted_pdf_cv_is_decrypted_parsed_and_scored() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    let key = hragents_store::keyvault::generate_key().unwrap();
    let mut service = AppService::open_encrypted(&db, &key).unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PASSWORD.into(),
        })
        .unwrap();
    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate, application) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Dimas Pratama".into(),
            email: Some("dimas@example.com".into()),
            phone: None,
            source: "LinkedIn".into(),
            headline: Some("Backend engineer".into()),
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap();
    let bytes = include_bytes!("../../hragents-agents/tests/fixtures/cv_sample.pdf");
    let document = service
        .upload_document(
            DocumentOwnerType::Candidate,
            &candidate.id.to_string(),
            "dimas-cv.pdf",
            "application/pdf",
            bytes.to_vec(),
        )
        .unwrap();
    let view = service
        .extract_and_evaluate(application.id, document.id, rubric())
        .unwrap();
    assert!(view.evaluation.overall_bp > 0);
    assert!(
        view.evaluation
            .evidence
            .iter()
            .any(|evidence| evidence.quote.contains("Rust")),
        "PDF evidence must come from the decrypted file: {:?}",
        view.evaluation.evidence
    );
}

#[test]
fn encrypted_uploaded_cv_is_decrypted_extracted_and_scored() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("hragents.db");
    let key = hragents_store::keyvault::generate_key().unwrap();
    let mut service = AppService::open_encrypted(&db, &key).unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Labs".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PASSWORD.into(),
        })
        .unwrap();

    let job = service.create_job("Backend Engineer", "Product").unwrap();
    let (candidate, application) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Dimas Pratama".into(),
            email: Some("dimas@example.com".into()),
            phone: None,
            source: "LinkedIn".into(),
            headline: Some("Backend engineer".into()),
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap();

    let body = "Built a Rust ingestion pipeline handling 2M events per day. \
                Reduced p99 latency from 900ms to 180ms across checkout.";
    let document = service
        .upload_document(
            DocumentOwnerType::Candidate,
            &candidate.id.to_string(),
            "dimas-cv.txt",
            "text/plain",
            body.as_bytes().to_vec(),
        )
        .unwrap();

    // The file on disk is encrypted; a raw read must not resemble the CV.
    let stored = std::fs::read(
        dir.path()
            .join("documents")
            .join(format!("{}.txt", document.id)),
    )
    .unwrap();
    assert_ne!(stored, body.as_bytes(), "upload must be encrypted at rest");
    assert!(
        hragents_store::document_crypto::is_encrypted(&stored),
        "the stored document should be a sealed envelope"
    );
    let (_, read_back) = service.read_document(document.id).unwrap();
    assert_eq!(read_back, body.as_bytes(), "preview decrypts the document");
    assert_eq!(
        service.verify_document(document.id).unwrap().status,
        hragents_core::people::DocumentStatus::Verified
    );

    let view = service
        .extract_and_evaluate(application.id, document.id, rubric())
        .unwrap();

    assert_eq!(view.candidate_name, "Dimas Pratama");
    assert!(view.evaluation.overall_bp > 0);
    assert!(
        view.evaluation
            .evidence
            .iter()
            .any(|evidence| evidence.quote.contains("Rust")),
        "evidence must come from the decrypted CV: {:?}",
        view.evaluation.evidence
    );
    assert!(
        view.evaluation
            .evidence
            .iter()
            .all(|evidence| evidence.source_document_id == document.id),
        "every quote must point at the uploaded document"
    );
}
