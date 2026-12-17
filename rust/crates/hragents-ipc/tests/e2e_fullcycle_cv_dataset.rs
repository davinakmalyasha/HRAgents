//! Full-cycle service evaluation over local real CV samples.
//!
//! The samples are real personal data and stay outside the repo
//! (gitignored). This harness never prints document text, names,
//! contact values, packet filenames, or zip entry names: candidates
//! are anonymized (`Candidate S01..` by sorted filename order, generic
//! `cv.pdf` upload filename), and output is one aggregate summary
//! plus the top candidate's anonymized index and packet entry count.
//!
//! Run locally with:
//! `cargo test -p hragents-ipc --test e2e_fullcycle_cv_dataset -- --ignored --nocapture`
//! Set `HRAGENTS_CVSAMPLES_DIR` (or legacy `HRAGENTS_CV_SAMPLES_DIR`)
//! to override the sample directory. Without samples the ignored test
//! passes trivially, so CI never depends on them.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use base64::Engine as _;
use hragents_core::Role;
use hragents_core::hiring::{
    ConsentStatus, Dimension, RecommendationBand, Rubric, parse_cv_profile,
};
use hragents_core::ids::CandidateId;
use hragents_ipc::{
    AppService, DocumentInput, ImportCandidateInput, JobRequisitionInput, SetupInput,
};

const PW: &str = "correct horse battery staple";
const PW2: &str = "second operator password";

fn sample_dir() -> Option<PathBuf> {
    for var in ["HRAGENTS_CVSAMPLES_DIR", "HRAGENTS_CV_SAMPLES_DIR"] {
        if let Ok(dir) = std::env::var(var) {
            let dir = PathBuf::from(dir);
            if dir.is_dir() {
                return Some(dir);
            }
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let candidates = [
        manifest.join("../../../cvsamples/cvsamples"),
        manifest.join("../../cvsamples/cvsamples"),
        PathBuf::from("../../../cvsamples/cvsamples"),
        PathBuf::from("../../cvsamples/cvsamples"),
        PathBuf::from("cvsamples/cvsamples"),
    ];
    candidates.into_iter().find(|dir| dir.is_dir())
}

fn rubric() -> Rubric {
    Rubric {
        id: "dataset-eval-v1".to_owned(),
        name: "dataset-eval-v1".to_owned(),
        dimensions: vec![
            Dimension {
                key: "skills".into(),
                label: "Skills".into(),
                weight_bp: 4_000,
            },
            Dimension {
                key: "experience".into(),
                label: "Experience".into(),
                weight_bp: 3_000,
            },
            Dimension {
                key: "education".into(),
                label: "Education".into(),
                weight_bp: 2_000,
            },
            Dimension {
                key: "communication".into(),
                label: "Communication".into(),
                weight_bp: 1_000,
            },
        ],
        merit_floor_bp: 6_000,
        sigma_limit_bp: 500,
    }
}

fn median_i64(mut values: Vec<i64>) -> i64 {
    if values.is_empty() {
        return 0;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2
    }
}

fn requisition() -> JobRequisitionInput {
    JobRequisitionInput {
        title: "Software Engineer".to_owned(),
        org_unit: "Teknologi".to_owned(),
        location: "Jakarta".to_owned(),
        employment_type: "full_time".to_owned(),
        openings: 2,
        description: Some("Software Engineer untuk tim Teknologi (dataset eval)".to_owned()),
        requisition_no: Some("FPPK-DATASET-EVAL".to_owned()),
        requested_by: Some("Eval Harness".to_owned()),
        justification: Some("Kebutuhan tim pada proyek berjalan".to_owned()),
        posting_channels: vec!["web_karir_test".to_owned()],
        fad_required_majors: vec![
            "Informatika".to_owned(),
            "Sistem Informasi".to_owned(),
            "Teknik Komputer".to_owned(),
            "Ilmu Komputer".to_owned(),
        ],
        fad_min_gpa_centi: Some(300),
        fad_min_experience_months: Some(12),
        fad_min_accreditation: Some("B".to_owned()),
        expires_on: None,
    }
}

/// Setup idioms copied from `e2e_career_workflow`: first-run admin,
/// second operator approves the FPPK (requester cannot self-approve
/// while another approver exists), requester saves the frozen rubric.
fn service_with_approved_job() -> (AppService, hragents_core::ids::JobId) {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Dataset Eval Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service.reauth(PW).unwrap();
    service
        .create_operator("dika", "dika", PW2, Role::HrOperator)
        .unwrap();
    let job = service.create_job_requisition(requisition()).unwrap();
    service.logout().ok();
    service.login("dika", PW2).unwrap();
    service.reauth(PW2).unwrap();
    let opened = service
        .decide_job_requisition(job.id, true, "FPPK disetujui, terbitkan")
        .unwrap();
    assert_eq!(format!("{:?}", opened.status), "Open");
    service.logout().ok();
    service.login("rina", PW).unwrap();
    service.save_job_rubric(job.id, rubric()).unwrap();
    (service, job.id)
}

#[test]
#[ignore = "needs local real CV samples (gitignored); run explicitly"]
fn fullcycle_cv_dataset_aggregate() {
    let Some(dir) = sample_dir() else {
        eprintln!("SKIPPED: no CV samples directory found (set HRAGENTS_CVSAMPLES_DIR)");
        return;
    };
    let mut paths: Vec<PathBuf> = match std::fs::read_dir(&dir) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("pdf"))
            })
            .collect(),
        Err(_) => {
            eprintln!("SKIPPED: cannot list samples directory");
            return;
        }
    };
    if paths.is_empty() {
        eprintln!("SKIPPED: samples directory has no PDFs");
        return;
    }
    // Anonymized indices follow filename order; names are never printed.
    paths.sort_by(|a, b| {
        a.file_name()
            .unwrap_or_default()
            .cmp(b.file_name().unwrap_or_default())
    });

    let (mut service, job_id) = service_with_approved_job();
    let eval_rubric = rubric();

    let mut attached_ok: usize = 0;
    let mut extracted_ok: usize = 0;
    let mut evaluation_computed: usize = 0;
    let mut fad_eligible: usize = 0;
    let mut fad_ineligible: usize = 0;
    let mut dck_complete: usize = 0;
    let mut dck_incomplete: usize = 0;
    let mut band_strong: usize = 0;
    let mut band_moderate: usize = 0;
    let mut band_weak: usize = 0;
    let mut email_found: usize = 0;
    let mut phone_found: usize = 0;
    let mut overall_bps: Vec<i64> = Vec::new();
    let mut hashes: HashSet<String> = HashSet::new();
    let mut top: Option<(usize, i64, CandidateId)> = None;

    // Silence panic messages: a panicking parser/service path must be
    // classified by count, never echo document-derived strings. The
    // hook is restored before assertions; candidates here are
    // anonymized regardless.
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));

    for (position, path) in paths.iter().enumerate() {
        let index = position + 1;
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        hashes.insert(hragents_core::audit::hex_sha256(&bytes));

        // Direct extraction token check (same extractor the service
        // uses). Only booleans survive; the profile/text are dropped.
        let direct = catch_unwind(AssertUnwindSafe(|| {
            hragents_agents::documents_text::extract_text("cv.pdf", &bytes)
        }));
        if let Ok(Ok(text)) = direct {
            extracted_ok += 1;
            let profile = parse_cv_profile(&text);
            if profile.email.is_some() {
                email_found += 1;
            }
            if profile.phone.is_some() {
                phone_found += 1;
            }
            drop(profile);
            drop(text);
        }

        // Candidate + application + document in one service import
        // (the workflow import path): anonymized name, generic
        // filename, consent granted. No structured FAD/DCK fields are
        // invented — the specified sequence has no autofill step, so
        // FAD/DCK below measure the record as imported.
        let imported = service.import_candidate(ImportCandidateInput {
            full_name: format!("Candidate S{index:02}"),
            email: None,
            phone: None,
            source: "dataset-eval".into(),
            headline: None,
            job_id,
            consent: ConsentStatus::Granted,
            document: Some(DocumentInput {
                filename: "cv.pdf".into(),
                mime_type: "application/pdf".into(),
                bytes: bytes.clone(),
                expires_on: None,
                tags: Vec::new(),
            }),
        });
        let (candidate, application) = match imported {
            Ok(pair) => pair,
            Err(_) => continue,
        };
        attached_ok += 1;
        let candidate_id = candidate.id;
        let Some(document_id) = candidate.document_ids.first().copied() else {
            continue;
        };

        let evaluated = catch_unwind(AssertUnwindSafe(|| {
            service.extract_and_evaluate(application.id, document_id, eval_rubric.clone())
        }));
        let mut evaluated_bp: Option<i64> = None;
        if let Ok(Ok(view)) = evaluated {
            evaluation_computed += 1;
            evaluated_bp = Some(view.evaluation.overall_bp);
            overall_bps.push(view.evaluation.overall_bp);
            if top.is_none_or(|(_, best, _)| view.evaluation.overall_bp > best) {
                top = Some((index, view.evaluation.overall_bp, candidate_id));
            }
            // Deterministic band via the service recommendation, which
            // internally applies core recommendation_band() to the
            // stored evaluation + FAD facts.
            if let Ok(rec) = service.recommendation(application.id) {
                match rec.band {
                    RecommendationBand::Recommend => band_strong += 1,
                    RecommendationBand::Consider => band_moderate += 1,
                    RecommendationBand::NotRecommend => band_weak += 1,
                }
            }
        }
        let _ = evaluated_bp;

        match service.fad_report(application.id) {
            Ok(report) if report.eligible => fad_eligible += 1,
            _ => fad_ineligible += 1,
        }
        match service.dck_report(application.id) {
            Ok(report) if report.complete => dck_complete += 1,
            _ => dck_incomplete += 1,
        }
    }

    std::panic::set_hook(previous_hook);

    eprintln!("=== fullcycle CV dataset aggregate ===");
    eprintln!("total_pdfs: {}", paths.len());
    eprintln!("attached_ok: {attached_ok}");
    eprintln!("extracted_ok: {extracted_ok}");
    eprintln!("evaluation_computed: {evaluation_computed}");
    eprintln!("fad_eligible: {fad_eligible}");
    eprintln!("fad_ineligible: {fad_ineligible}");
    eprintln!("dck_complete: {dck_complete}");
    eprintln!("dck_incomplete: {dck_incomplete}");
    eprintln!("band_strong_recommend: {band_strong}");
    eprintln!("band_moderate_consider: {band_moderate}");
    eprintln!("band_weak_not_recommend: {band_weak}");
    eprintln!(
        "overall_bp_min: {}",
        overall_bps.iter().min().copied().unwrap_or(0)
    );
    eprintln!("overall_bp_median: {}", median_i64(overall_bps.clone()));
    eprintln!(
        "overall_bp_max: {}",
        overall_bps.iter().max().copied().unwrap_or(0)
    );
    eprintln!("email_token_found: {email_found}");
    eprintln!("phone_token_found: {phone_found}");
    eprintln!("distinct_sha256: {}", hashes.len());
    eprintln!(
        "duplicate_bytes: {}",
        paths.len().saturating_sub(hashes.len())
    );

    assert!(paths.len() > 1, "expected the local sample set");
    assert!(attached_ok > 0, "no sample attached — see aggregate above");
    assert!(
        evaluation_computed > 0,
        "no sample evaluated — see aggregate above"
    );

    // Top-1 anonymously (index only): packet must open as a zip and
    // contain documents/* + manifest.json + fad-report.json. Only the
    // entry count is asserted/printed — no entry names, no contents.
    let Some((top_index, _top_bp, top_candidate)) = top else {
        panic!("no evaluated candidate to export");
    };
    let packet = service
        .export_candidate_packet(top_candidate)
        .expect("export_candidate_packet failed for top candidate");
    let zip_bytes = base64::engine::general_purpose::STANDARD
        .decode(packet.base64.as_bytes())
        .expect("packet base64 must decode");
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).expect("packet must open as zip");
    let mut has_documents = false;
    let mut has_manifest = false;
    let mut has_fad = false;
    for i in 0..archive.len() {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        if name.starts_with("documents/") {
            has_documents = true;
        } else if name.as_ref() == "manifest.json" {
            has_manifest = true;
        } else if name.as_ref() == "fad-report.json" {
            has_fad = true;
        }
    }
    let entry_count = archive.len();
    eprintln!(
        "top_candidate_index: S{top_index:02} packet_file_count={} zip_entries={entry_count} \
         has_documents={} has_manifest={} has_fad_report={}",
        packet.file_count, has_documents as u8, has_manifest as u8, has_fad as u8,
    );
    assert_eq!(packet.file_count, entry_count);
    assert!(entry_count >= 4, "packet must contain multiple entries");
    assert!(has_documents, "packet must contain documents/*");
    assert!(has_manifest, "packet must contain manifest.json");
    assert!(has_fad, "packet must contain fad-report.json");
}

/// Negative paths (synthetic, no dataset needed): a truncated/corrupt
/// PDF must fail with a coded error — never panic — and an empty file
/// must be rejected at import. Error messages are never printed.
#[test]
fn corrupt_and_empty_documents_are_coded_errors() {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Dataset Eval Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    let job = service
        .create_job("Software Engineer", "Teknologi")
        .unwrap();

    // Empty file: rejected by the import document path.
    let empty = service.import_candidate(ImportCandidateInput {
        full_name: "Candidate S99".into(),
        email: None,
        phone: None,
        source: "dataset-eval".into(),
        headline: None,
        job_id: job.id,
        consent: ConsentStatus::Granted,
        document: Some(DocumentInput {
            filename: "cv.pdf".into(),
            mime_type: "application/pdf".into(),
            bytes: Vec::new(),
            expires_on: None,
            tags: Vec::new(),
        }),
    });
    let empty_err = empty.expect_err("empty document must be rejected");
    assert!(!empty_err.code().is_empty(), "empty error must be coded");

    // Corrupt/truncated PDF bytes: attaches (non-empty), then the
    // extraction+evaluation service path must error coded, not panic.
    let corrupt = b"%PDF-1.4\n1 0 obj\n<<>>\nendobj\n%%EOF".to_vec();
    let (candidate, application) = service
        .import_candidate(ImportCandidateInput {
            full_name: "Candidate S98".into(),
            email: None,
            phone: None,
            source: "dataset-eval".into(),
            headline: None,
            job_id: job.id,
            consent: ConsentStatus::Granted,
            document: Some(DocumentInput {
                filename: "cv.pdf".into(),
                mime_type: "application/pdf".into(),
                bytes: corrupt,
                expires_on: None,
                tags: Vec::new(),
            }),
        })
        .unwrap();
    let document_id = candidate.document_ids[0];
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        service.extract_and_evaluate(application.id, document_id, rubric())
    }));
    let result = outcome.expect("corrupt PDF must not panic");
    let err = result.expect_err("corrupt PDF must error");
    assert!(!err.code().is_empty(), "corrupt error must be coded");
}
