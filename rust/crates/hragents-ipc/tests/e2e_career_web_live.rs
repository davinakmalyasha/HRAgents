//! Live career-web -> HRAgents import: the REAL export produced by
//! `tools/career-web/live-export.mjs` (boots server.mjs, registers,
//! applies with seed CV-01, submits psikotes) must import into the real
//! AppService and yield a candidate with saved CV + passing psikotes +
//! downloadable candidate packet. Ignored by default (CI-safe); without
//! HRAGENTS_CAREER_EXPORT it skip-passes with a note.

use base64::Engine as _;
use hragents_core::Role;
use hragents_core::hiring::AssessmentKind;
use hragents_ipc::{AppService, JobRequisitionInput, SetupInput};
use std::io::Read as _;

const PW: &str = "correct horse battery staple";
const PW2: &str = "second operator password";
const SEED_CV_01: &str = include_str!("../../../../tools/career-web/seed/cvs/CV-01.txt");

fn requisition() -> JobRequisitionInput {
    JobRequisitionInput {
        title: "Software Engineer".to_owned(),
        org_unit: "Teknologi".to_owned(),
        location: "Jakarta".to_owned(),
        employment_type: "full_time".to_owned(),
        openings: 2,
        description: Some("Software Engineer untuk tim Teknologi (live eval)".to_owned()),
        requisition_no: Some("FPPK-LIVE-SE-001".to_owned()),
        requested_by: Some("Eval Harness".to_owned()),
        justification: Some("Kebutuhan tim pada proyek berjalan".to_owned()),
        posting_channels: vec!["web_karir_test".to_owned()],
        fad_required_majors: vec![
            "Informatika".to_owned(),
            "Sistem Informasi".to_owned(),
            "Teknik Komputer".to_owned(),
        ],
        fad_min_gpa_centi: Some(300),
        fad_min_experience_months: Some(12),
        fad_min_accreditation: Some("B".to_owned()),
        expires_on: None,
    }
}

#[test]
#[ignore = "needs HRAGENTS_CAREER_EXPORT from tools/career-web/live-export.mjs"]
fn live_career_web_export_imports_with_cv_psikotes_and_packet() {
    let Some(export_path) =
        std::env::var_os("HRAGENTS_CAREER_EXPORT").map(std::path::PathBuf::from)
    else {
        eprintln!("HRAGENTS_CAREER_EXPORT unset; skipping live career-web import test");
        return;
    };

    // First-run + two-operator approval dance, exactly like
    // e2e_career_workflow.rs: the requester cannot self-approve, so the
    // job is created by rina and opened by dika before import resolves
    // the seed job (placeholder id job-seed-001) by title.
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Eval Co".into(),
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
    assert_eq!(format!("{:?}", job.status), "Draft");
    service.reauth(PW).unwrap();
    let self_approve = service
        .decide_job_requisition(job.id, true, "disetujui langsung")
        .unwrap_err();
    assert_eq!(self_approve.code(), "E_SELF_APPROVAL");
    service.logout().ok();
    service.login("dika", PW2).unwrap();
    service.reauth(PW2).unwrap();
    let opened = service
        .decide_job_requisition(job.id, true, "FPPK disetujui, terbitkan")
        .unwrap();
    assert_eq!(format!("{:?}", opened.status), "Open");
    service.logout().ok();
    service.login("rina", PW).unwrap();

    let outcome = service
        .import_web_applications_from_path(&export_path)
        .unwrap();
    assert_eq!(outcome.imported, 1);
    assert_eq!(outcome.assessments, 1);
    assert_eq!(outcome.application_ids.len(), 1);
    let application_id = outcome.application_ids[0];

    let application = service.application(application_id).unwrap();
    assert_eq!(application.job_id, job.id);
    let candidate = service.candidate(application.candidate_id).unwrap();
    assert!(
        !candidate.document_ids.is_empty(),
        "imported candidate must carry a CV document"
    );
    let cv_document_id = candidate.document_ids[0];
    let (_document, stored_bytes) = service.read_document(cv_document_id).unwrap();
    assert_eq!(
        stored_bytes,
        SEED_CV_01.as_bytes(),
        "stored CV bytes must equal seed CV-01.txt content"
    );

    let assessments = service.assessments_for(application_id).unwrap();
    let psikotes = assessments
        .iter()
        .find(|item| item.kind == AssessmentKind::Psikotes)
        .expect("live psikotes assessment present");
    assert_eq!(psikotes.passed_standard, Some(true));

    service.reauth(PW).unwrap();
    let packet = service.export_candidate_packet(candidate.id).unwrap();
    let zip_bytes = base64::engine::general_purpose::STANDARD
        .decode(&packet.base64)
        .unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).unwrap();
    let mut names: Vec<String> = Vec::new();
    for index in 0..archive.len() {
        names.push(
            archive
                .by_index(index)
                .unwrap()
                .name()
                .unwrap()
                .into_owned(),
        );
    }
    for expected in [
        "manifest.json",
        "candidate.json",
        "fad-report.json",
        "dck-report.json",
        "assessments.json",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "packet missing {expected}; entries: {names:?}"
        );
    }
    let document_index = names
        .iter()
        .position(|name| name.starts_with("documents/"))
        .expect("packet must contain a documents/ entry");
    let mut document_bytes: Vec<u8> = Vec::new();
    archive
        .by_index(document_index)
        .unwrap()
        .read_to_end(&mut document_bytes)
        .unwrap();
    assert!(!document_bytes.is_empty());
    assert_eq!(document_bytes.len(), SEED_CV_01.len());
    let document_text = String::from_utf8(document_bytes).unwrap();
    assert!(
        document_text.contains("Universitas Indonesia"),
        "packet CV must contain the seed university"
    );
}
