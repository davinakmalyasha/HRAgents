//! Adversarial edges for the picture-workflow hiring expansion (FPPK,
//! FAD/DCK, psikotes + override, talent pool, DAA, D4E, recommendation
//! band, web import). Negative paths first; where current behaviour is
//! permissive by implementation this suite pins it explicitly instead
//! of asserting the stricter reading.

use hragents_core::Role;
use hragents_core::approvals::ApprovalStatus;
use hragents_core::compliance::{ConsentPurpose, SubjectType};
use hragents_core::hiring::{
    Application, ApplicationStage, AssessmentKind, Candidate, ConsentStatus, FadReport, Job,
    JobStatus, RecommendationBand, evaluate_fad, recommendation_band,
};
use hragents_core::ids::{ApplicationId, JobId};
use hragents_core::time::UtcInstant;
use hragents_ipc::{
    AppService, FinalReviewInput, ImportCandidateInput, JobRequisitionInput, RecordAssessmentInput,
    SetupInput, WebApplicationInput,
};
use std::time::Duration;

const PW: &str = "correct horse battery staple";
const PW2: &str = "second operator password";

// ---------------------------------------------------------------------
// Helpers (setup pattern mirrors e2e_career_workflow.rs)
// ---------------------------------------------------------------------

fn service_with_second() -> AppService {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Edge Co".into(),
            operator_name: "Rina".into(),
            username: "rina".into(),
            password: PW.into(),
        })
        .unwrap();
    service.reauth(PW).unwrap();
    service
        .create_operator("dika", "dika", PW2, Role::HrOperator)
        .unwrap();
    service
}

fn as_second(service: &mut AppService) {
    service.logout().ok();
    service.login("dika", PW2).unwrap();
    service.reauth(PW2).unwrap();
}

fn as_rina(service: &mut AppService) {
    service.logout().ok();
    service.login("rina", PW).unwrap();
}

fn requisition_input(
    title: &str,
    majors: &[&str],
    min_gpa_centi: Option<i64>,
    min_experience_months: Option<i64>,
    min_accreditation: Option<&str>,
) -> JobRequisitionInput {
    JobRequisitionInput {
        title: title.to_owned(),
        org_unit: "Teknologi".to_owned(),
        location: "Jakarta".to_owned(),
        employment_type: "full_time".to_owned(),
        openings: 2,
        description: Some(format!("{title} untuk tim Teknologi (edge eval)")),
        requisition_no: Some(format!("FPPK-EDGE-{title}")),
        requested_by: Some("Edge Harness".to_owned()),
        justification: Some("Kebutuhan tim pada proyek berjalan".to_owned()),
        posting_channels: vec!["web_karir_test".to_owned()],
        fad_required_majors: majors.iter().map(|value| value.to_string()).collect(),
        fad_min_gpa_centi: min_gpa_centi,
        fad_min_experience_months: min_experience_months,
        fad_min_accreditation: min_accreditation.map(ToOwned::to_owned),
        expires_on: None,
    }
}

/// Create an FPPK requisition as rina and open it via dika's approval.
/// Leaves the session back on rina.
fn open_requisition_job(
    service: &mut AppService,
    title: &str,
    majors: &[&str],
    min_gpa_centi: Option<i64>,
    min_experience_months: Option<i64>,
    min_accreditation: Option<&str>,
) -> Job {
    let draft = service
        .create_job_requisition(requisition_input(
            title,
            majors,
            min_gpa_centi,
            min_experience_months,
            min_accreditation,
        ))
        .unwrap();
    assert_eq!(draft.status, JobStatus::Draft);
    as_second(service);
    let opened = service
        .decide_job_requisition(draft.id, true, "FPPK disetujui, lowongan dibuka")
        .unwrap();
    assert_eq!(opened.status, JobStatus::Open);
    as_rina(service);
    opened
}

/// A plain open job with no FAD criteria configured.
fn plain_job(service: &mut AppService, title: &str) -> Job {
    service.create_job(title, "Teknologi").unwrap()
}

fn manual_candidate(
    service: &mut AppService,
    job_id: JobId,
    name: &str,
    email: &str,
    consent: ConsentStatus,
) -> (Candidate, Application) {
    service
        .import_candidate(ImportCandidateInput {
            full_name: name.to_owned(),
            email: Some(email.to_owned()),
            phone: None,
            source: "Manual".to_owned(),
            headline: None,
            job_id,
            consent,
            document: None,
        })
        .unwrap()
}

fn web_input(
    job_id: Option<JobId>,
    external_id: &str,
    full_name: &str,
    email: &str,
) -> WebApplicationInput {
    WebApplicationInput {
        external_id: external_id.to_owned(),
        job_id: job_id.map(|id| id.to_string()),
        full_name: full_name.to_owned(),
        email: Some(email.to_owned()),
        consent: true,
        ..Default::default()
    }
}

fn import_one(service: &mut AppService, input: WebApplicationInput) -> ApplicationId {
    let outcome = service.import_web_applications(vec![input]).unwrap();
    assert_eq!(outcome.imported, 1);
    assert_eq!(outcome.skipped, 0);
    outcome.application_ids[0]
}

fn psikotes_input(
    application_id: ApplicationId,
    passed_standard: Option<bool>,
    aptitude_bp: Option<i64>,
) -> RecordAssessmentInput {
    RecordAssessmentInput {
        application_id,
        kind: "psikotes".to_owned(),
        source: "hr_manual".to_owned(),
        external_ref: None,
        dominant_bucket: None,
        aptitude_bp,
        passed_standard,
        note: None,
    }
}

/// Assessments are ordered by created_at (millisecond resolution); keep
/// successive records on distinct milliseconds so "latest" is unambiguous.
fn tick() {
    std::thread::sleep(Duration::from_millis(15));
}

fn fad_check_passed(report: &FadReport, key: &str) -> bool {
    report
        .checks
        .iter()
        .find(|check| check.key == key)
        .unwrap_or_else(|| panic!("FAD check {key} present"))
        .passed
}

// ---------------------------------------------------------------------
// 1. FPPK
// ---------------------------------------------------------------------

#[test]
fn fppk_reject_closes_job_and_deciding_a_closed_job_errors() {
    let mut service = service_with_second();
    let draft = service
        .create_job_requisition(requisition_input(
            "Analis Data",
            &["Statistika"],
            Some(300),
            Some(12),
            Some("B"),
        ))
        .unwrap();
    assert_eq!(draft.status, JobStatus::Draft);

    as_second(&mut service);
    // A two-character rejection note is refused and leaves the job draft.
    let err = service
        .decide_job_requisition(draft.id, false, "no")
        .unwrap_err();
    assert_eq!(err.code(), "E_APPROVAL_NOTE");
    assert_eq!(
        service.store().job(draft.id).unwrap().status,
        JobStatus::Draft
    );

    let closed = service
        .decide_job_requisition(draft.id, false, "kebutuhan dibatalkan tahun ini")
        .unwrap();
    assert_eq!(closed.status, JobStatus::Closed);

    // Deciding a non-draft (closed) job errors in both directions.
    service.reauth(PW2).unwrap();
    let err = service
        .decide_job_requisition(draft.id, true, "coba buka lagi sekarang")
        .unwrap_err();
    assert_eq!(err.code(), "E_JOB_TERMS");
    service.reauth(PW2).unwrap();
    let err = service
        .decide_job_requisition(draft.id, false, "tolak sekali lagi")
        .unwrap_err();
    assert_eq!(err.code(), "E_JOB_TERMS");

    // The closed job refuses manual applications too.
    let err = service
        .import_candidate(ImportCandidateInput {
            full_name: "Terlambat Datang".into(),
            email: Some("late@example.com".into()),
            phone: None,
            source: "Manual".into(),
            headline: None,
            job_id: draft.id,
            consent: ConsentStatus::Granted,
            document: None,
        })
        .unwrap_err();
    assert_eq!(err.code(), "E_JOB_CLOSED");
}

#[test]
fn fppk_validation_edges_and_deciding_an_open_job_errors() {
    let mut service = service_with_second();

    let mut no_openings = requisition_input("Kosong Lowongan", &[], None, None, None);
    no_openings.openings = 0;
    let err = service.create_job_requisition(no_openings).unwrap_err();
    assert_eq!(err.code(), "E_JOB_OPENINGS");

    let mut gpa_ceiling = requisition_input("IPK Mustahil", &[], Some(401), None, None);
    gpa_ceiling.fad_min_gpa_centi = Some(401);
    let err = service.create_job_requisition(gpa_ceiling).unwrap_err();
    assert_eq!(err.code(), "E_JOB_TERMS");

    let mut gpa_negative = requisition_input("IPK Negatif", &[], None, None, None);
    gpa_negative.fad_min_gpa_centi = Some(-1);
    let err = service.create_job_requisition(gpa_negative).unwrap_err();
    assert_eq!(err.code(), "E_JOB_TERMS");

    let mut blank_title = requisition_input(" ", &[], None, None, None);
    blank_title.title = "   ".to_owned();
    let err = service.create_job_requisition(blank_title).unwrap_err();
    assert_eq!(err.code(), "E_JOB_TERMS");

    // Boundary GPA values are accepted.
    let at_ceiling = service
        .create_job_requisition(requisition_input(
            "IPK Tepat Empat",
            &[],
            Some(400),
            None,
            None,
        ))
        .unwrap();
    assert_eq!(at_ceiling.fad_min_gpa_centi, Some(400));
    let at_floor = service
        .create_job_requisition(requisition_input("IPK Nol", &[], Some(0), None, None))
        .unwrap();
    assert_eq!(at_floor.fad_min_gpa_centi, Some(0));

    // An approved (open) job can no longer be decided.
    as_second(&mut service);
    let opened = service
        .decide_job_requisition(at_ceiling.id, true, "FPPK disetujui, dibuka")
        .unwrap();
    assert_eq!(opened.status, JobStatus::Open);
    service.reauth(PW2).unwrap();
    let err = service
        .decide_job_requisition(at_ceiling.id, false, "batalkan yang sudah dibuka")
        .unwrap_err();
    assert_eq!(err.code(), "E_JOB_TERMS");
    service.reauth(PW2).unwrap();
    let err = service
        .decide_job_requisition(at_ceiling.id, true, "setujui dua kali")
        .unwrap_err();
    assert_eq!(err.code(), "E_JOB_TERMS");
    // The untouched draft is still decidable.
    let _ = at_floor;
}

// ---------------------------------------------------------------------
// 2. FAD
// ---------------------------------------------------------------------

#[test]
fn fad_unconfigured_job_is_eligible_and_not_configured() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Tanpa Kriteria",
        "nocriteria@example.com",
        ConsentStatus::Granted,
    );
    let report = service.fad_report(application.id).unwrap();
    assert!(report.eligible, "unconfigured FAD is vacuously eligible");
    assert!(!report.configured);
    assert!(report.complete);
    assert!(report.checks.is_empty());
}

#[test]
fn fad_configured_but_missing_candidate_data_fails_each_check() {
    let mut service = service_with_second();
    let job = open_requisition_job(
        &mut service,
        "Software Engineer",
        &["Informatika"],
        Some(300),
        Some(12),
        Some("B"),
    );
    // Manual import carries no structured FAD fields.
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Data Kosong",
        "nodata@example.com",
        ConsentStatus::Granted,
    );
    let report = service.fad_report(application.id).unwrap();
    assert!(report.configured);
    assert!(!report.eligible);
    assert!(!report.complete, "missing structured data is incomplete");
    for key in ["major", "gpa", "accreditation", "experience"] {
        assert!(
            !fad_check_passed(&report, key),
            "{key} must fail when missing"
        );
    }
    let gpa = report
        .checks
        .iter()
        .find(|check| check.key == "gpa")
        .unwrap();
    assert!(
        gpa.detail.contains("belum ada"),
        "detail names the missing data"
    );
}

#[test]
fn fad_service_matrix_substring_case_and_accreditation_ranks() {
    let mut service = service_with_second();
    let job = open_requisition_job(
        &mut service,
        "Software Engineer",
        &["Informatika"],
        Some(300),
        Some(12),
        Some("B"),
    );

    // Perfect at the exact boundaries; major match is a
    // case-insensitive substring ("INFORMATIKA" inside the major).
    let mut perfect = web_input(
        Some(job.id),
        "EDGE-FAD-1",
        "Sempurna Batas",
        "perfect@example.com",
    );
    perfect.major = Some("S1 Teknik INFORMATIKA".into());
    perfect.gpa_centi = Some(300);
    perfect.accreditation = Some("Unggul".into());
    perfect.experience_months = Some(12);
    let app = import_one(&mut service, perfect);
    let report = service.fad_report(app).unwrap();
    assert!(report.eligible && report.complete && report.configured);
    for key in ["major", "gpa", "accreditation", "experience"] {
        assert!(
            fad_check_passed(&report, key),
            "{key} passes at the boundary"
        );
    }

    // Accreditation C (rank 1) does not satisfy a B requirement, even
    // with every other field comfortably above its floor. Data is
    // present, so the report is complete but not eligible.
    let mut c_accred = web_input(Some(job.id), "EDGE-FAD-2", "Akreditasi C", "c@example.com");
    c_accred.major = Some("Informatika".into());
    c_accred.gpa_centi = Some(350);
    c_accred.accreditation = Some("C".into());
    c_accred.experience_months = Some(36);
    let app = import_one(&mut service, c_accred);
    let report = service.fad_report(app).unwrap();
    assert!(!report.eligible);
    assert!(
        report.complete,
        "present-but-failing data is still complete"
    );
    assert!(!fad_check_passed(&report, "accreditation"));
    assert!(fad_check_passed(&report, "major"));
    assert!(fad_check_passed(&report, "gpa"));
    assert!(fad_check_passed(&report, "experience"));

    // Just below every floor fails every check (but is complete).
    let mut below = web_input(
        Some(job.id),
        "EDGE-FAD-3",
        "Di Bawah Batas",
        "below@example.com",
    );
    below.major = Some("Sistem Informasi".into());
    below.gpa_centi = Some(299);
    below.accreditation = Some("Baik".into());
    below.experience_months = Some(11);
    let app = import_one(&mut service, below);
    let report = service.fad_report(app).unwrap();
    assert!(!report.eligible && report.complete);
    for key in ["major", "gpa", "accreditation", "experience"] {
        assert!(
            !fad_check_passed(&report, key),
            "{key} fails below its floor"
        );
    }

    // The substring direction matters: a candidate major that is only
    // a prefix of the required major does not contain the requirement.
    let mut prefix_only = web_input(
        Some(job.id),
        "EDGE-FAD-4",
        "Awalan Saja",
        "prefix@example.com",
    );
    prefix_only.major = Some("Inform".into());
    prefix_only.gpa_centi = Some(400);
    prefix_only.accreditation = Some("Unggul".into());
    prefix_only.experience_months = Some(60);
    let app = import_one(&mut service, prefix_only);
    let report = service.fad_report(app).unwrap();
    assert!(!fad_check_passed(&report, "major"));
    assert!(!report.eligible);
}

fn core_job(min_accreditation: Option<&str>, majors: &[&str]) -> Job {
    Job {
        id: JobId::new(),
        title: "Core Job".into(),
        org_unit: "Teknologi".into(),
        location: "Jakarta".into(),
        employment_type: "full_time".into(),
        status: JobStatus::Open,
        openings: 1,
        rubric_id: None,
        created_at: UtcInstant::now(),
        description: None,
        requisition_no: None,
        requested_by: None,
        justification: None,
        approved_by: None,
        approved_at: None,
        posting_channels: Vec::new(),
        fad_required_majors: majors.iter().map(|value| value.to_string()).collect(),
        fad_min_gpa_centi: None,
        fad_min_experience_months: None,
        fad_min_accreditation: min_accreditation.map(ToOwned::to_owned),
        expires_on: None,
    }
}

fn core_candidate(major: Option<&str>, accreditation: Option<&str>) -> Candidate {
    let mut candidate = Candidate::new("Core Kandidat", "test", UtcInstant::now());
    candidate.consent = ConsentStatus::Granted;
    candidate.major = major.map(ToOwned::to_owned);
    candidate.accreditation = accreditation.map(ToOwned::to_owned);
    candidate
}

#[test]
fn fad_core_accreditation_synonyms_and_unknown_rank() {
    // (required, candidate, expected pass) — ranks: Unggul/A=3,
    // Baik Sekali/B=2, Baik/C=1, anything else=0.
    let job_b = core_job(Some("B"), &[]);
    for (candidate_accred, expected) in [
        ("Unggul", true),
        ("unggul", true),
        ("UNGGUL", true),
        ("A", true),
        ("Baik Sekali", true),
        ("baik sekali", true),
        ("B", true),
        ("C", false),
        ("Baik", false),
        ("XYZ-unknown", false),
    ] {
        let report = evaluate_fad(&job_b, &core_candidate(None, Some(candidate_accred)));
        assert_eq!(
            fad_check_passed(&report, "accreditation"),
            expected,
            "candidate accreditation {candidate_accred} vs required B"
        );
    }

    // A higher requirement is not satisfied by a lower rank.
    let job_unggul = core_job(Some("Unggul"), &[]);
    let report = evaluate_fad(&job_unggul, &core_candidate(None, Some("B")));
    assert!(!fad_check_passed(&report, "accreditation"));

    // Blank or missing accreditation is incomplete, not a rank-0 pass.
    for missing in [None, Some(""), Some("   ")] {
        let report = evaluate_fad(&job_b, &core_candidate(None, missing));
        assert!(!fad_check_passed(&report, "accreditation"));
        assert!(!report.complete);
        assert!(!report.eligible);
    }

    // Major matching is case-insensitive in both directions.
    let job_major = core_job(None, &["informatika"]);
    let report = evaluate_fad(
        &job_major,
        &core_candidate(Some("TEKNIK INFORMATIKA"), None),
    );
    assert!(fad_check_passed(&report, "major"));
    let report = evaluate_fad(&job_major, &core_candidate(Some("Informatika"), None));
    assert!(fad_check_passed(&report, "major"));
    let report = evaluate_fad(&job_major, &core_candidate(None, None));
    assert!(!fad_check_passed(&report, "major"));
    assert!(!report.complete);
}

#[test]
fn fad_confirm_reject_on_eligible_or_unconfigured_candidate_errors() {
    let mut service = service_with_second();
    let configured = open_requisition_job(
        &mut service,
        "Software Engineer",
        &["Informatika"],
        Some(300),
        Some(12),
        Some("B"),
    );
    let mut perfect = web_input(
        Some(configured.id),
        "EDGE-FADOK-1",
        "Layak Penuh",
        "eligible@example.com",
    );
    perfect.major = Some("Informatika".into());
    perfect.gpa_centi = Some(350);
    perfect.accreditation = Some("Unggul".into());
    perfect.experience_months = Some(24);
    let eligible_app = import_one(&mut service, perfect);

    let plain = plain_job(&mut service, "Backend Engineer");
    let (_, unconfigured) = manual_candidate(
        &mut service,
        plain.id,
        "Tanpa Kriteria",
        "plainfad@example.com",
        ConsentStatus::Granted,
    );

    service.reauth(PW).unwrap();
    for application_id in [eligible_app, unconfigured.id] {
        let err = service
            .confirm_fad_reject(application_id, "jurusan tidak sesuai kualifikasi lowongan")
            .unwrap_err();
        assert_eq!(err.code(), "E_FAD_NOT_FAILED");
        assert_eq!(
            format!("{:?}", service.application(application_id).unwrap().stage),
            "Imported",
            "a refused FAD reject must not close the application"
        );
        service.reauth(PW).unwrap();
    }
}

#[test]
fn fad_confirm_reject_succeeds_with_adequate_reason_and_prefixes_it() {
    let mut service = service_with_second();
    let job = open_requisition_job(
        &mut service,
        "Software Engineer",
        &["Informatika"],
        Some(300),
        Some(12),
        Some("B"),
    );
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Gagal Kriteria",
        "fadfail@example.com",
        ConsentStatus::Granted,
    );

    service.reauth(PW).unwrap();
    let rejected = service
        .confirm_fad_reject(application.id, "semua data kriteria wajib tidak terpenuhi")
        .unwrap();
    assert_eq!(format!("{:?}", rejected.stage), "Rejected");
    let reason = rejected.rejection_reason.clone().expect("stored reason");
    assert!(
        reason.starts_with("FAD tidak memenuhi ["),
        "composed: {reason}"
    );
    assert!(
        reason.contains("semua data kriteria wajib tidak terpenuhi"),
        "HR reason is appended: {reason}"
    );
    assert!(reason.contains("IPK"), "failing checks are named: {reason}");
    assert!(rejected.rejected_by.is_some());

    // A second confirmation hits the closed application.
    service.reauth(PW).unwrap();
    let err = service
        .confirm_fad_reject(application.id, "konfirmasi kedua yang harus gagal")
        .unwrap_err();
    assert_eq!(err.code(), "E_APPLICATION_CLOSED");
}

/// The service doc promises "reauth + reason ≥10" (hiring_services.rs
/// confirm_fad_reject), and Application::reject enforces a 10-character
/// reason — but confirm_fad_reject composes the prefix BEFORE that
/// check, so a one-character (or empty) HR reason passes on the
/// prefix's length alone. Fixed by validating the operator reason
/// itself in `confirm_fad_reject`.
#[test]
fn fad_confirm_reject_short_reason_must_be_rejected() {
    let mut service = service_with_second();
    let job = open_requisition_job(
        &mut service,
        "Software Engineer",
        &["Informatika"],
        Some(300),
        Some(12),
        Some("B"),
    );
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Alasan Pendek",
        "shortreason@example.com",
        ConsentStatus::Granted,
    );
    service.reauth(PW).unwrap();
    let err = service.confirm_fad_reject(application.id, "x").unwrap_err();
    assert_eq!(err.code(), "E_REJECT_REASON");
}

// ---------------------------------------------------------------------
// 3. Psikotes
// ---------------------------------------------------------------------

#[test]
fn psikotes_record_validation_kind_and_aptitude_range() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Tes Validasi",
        "validation@example.com",
        ConsentStatus::Granted,
    );

    for bad_kind in ["iq_test", "", "psikotes2", "finalreview"] {
        let mut input = psikotes_input(application.id, Some(true), Some(5000));
        input.kind = bad_kind.to_owned();
        let err = service.record_assessment(input).unwrap_err();
        assert_eq!(err.code(), "E_ASSESSMENT_KIND", "kind {bad_kind:?}");
    }

    // Aptitude is 0..=10000 bp; out-of-range reuses E_ASSESSMENT_KIND.
    for bad_aptitude in [-1, 10_001, 999_999] {
        let err = service
            .record_assessment(psikotes_input(
                application.id,
                Some(true),
                Some(bad_aptitude),
            ))
            .unwrap_err();
        assert_eq!(err.code(), "E_ASSESSMENT_KIND", "aptitude {bad_aptitude}");
    }

    // Boundaries and kind normalisation (trim + case) are accepted.
    service
        .record_assessment(psikotes_input(application.id, Some(true), Some(0)))
        .unwrap();
    service
        .record_assessment(psikotes_input(application.id, Some(true), Some(10_000)))
        .unwrap();
    let mut mixed = psikotes_input(application.id, Some(true), None);
    mixed.kind = "  PsikoTES ".to_owned();
    let recorded = service.record_assessment(mixed).unwrap();
    assert_eq!(recorded.kind, AssessmentKind::Psikotes);
    assert_eq!(recorded.aptitude_bp, None);
}

#[test]
fn psikotes_record_without_consent_errors() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");

    let (_, pending) = manual_candidate(
        &mut service,
        job.id,
        "Belum Setuju",
        "pending@example.com",
        ConsentStatus::Pending,
    );
    let err = service
        .record_assessment(psikotes_input(pending.id, Some(true), Some(5000)))
        .unwrap_err();
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");

    let (_, withdrawn) = manual_candidate(
        &mut service,
        job.id,
        "Sudah Menarik",
        "withdrawn@example.com",
        ConsentStatus::Withdrawn,
    );
    let err = service
        .record_assessment(psikotes_input(withdrawn.id, Some(true), Some(5000)))
        .unwrap_err();
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");
}

#[test]
fn psikotes_override_rules_final_review_and_short_reason() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Tes Override",
        "override@example.com",
        ConsentStatus::Granted,
    );
    let psikotes = service
        .record_assessment(psikotes_input(application.id, Some(false), Some(3000)))
        .unwrap();

    // Short reasons are refused before any state change.
    for short in ["pendek", "  ", "123456789"] {
        service.reauth(PW).unwrap();
        let err = service.override_assessment(psikotes.id, short).unwrap_err();
        assert_eq!(err.code(), "E_ASSESSMENT_OVERRIDE", "reason {short:?}");
    }

    // A final-review assessment cannot be overridden as a psikotes.
    service.reauth(PW).unwrap();
    let final_review = service
        .record_final_review(FinalReviewInput {
            application_id: application.id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: false,
            note: Some("menunggu persetujuan user".into()),
        })
        .unwrap();
    service.reauth(PW).unwrap();
    let err = service
        .override_assessment(final_review.id, "alasan override yang cukup panjang")
        .unwrap_err();
    assert_eq!(err.code(), "E_ASSESSMENT_KIND");

    // A proper override keeps the failing standard visible.
    service.reauth(PW).unwrap();
    let overridden = service
        .override_assessment(
            psikotes.id,
            "nilai tes tidak mutlak; wawancara dinilai layak lanjut",
        )
        .unwrap();
    assert!(overridden.override_passed);
    assert_eq!(
        overridden.passed_standard,
        Some(false),
        "original result retained"
    );
    assert!(overridden.effectively_passed());
    let rec = service.recommendation(application.id).unwrap();
    assert!(!rec.assessment_blocked);
}

#[test]
fn psikotes_override_on_already_passed_is_allowed_current_behaviour() {
    // Pin: override_assessment has no passed-standard check, so
    // overriding an already-passed (or undecided) psikotes succeeds
    // and simply sets the override flag.
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Sudah Lulus Tes",
        "passed@example.com",
        ConsentStatus::Granted,
    );

    let passed = service
        .record_assessment(psikotes_input(application.id, Some(true), Some(8000)))
        .unwrap();
    service.reauth(PW).unwrap();
    let overridden = service
        .override_assessment(passed.id, "konfirmasi manual hasil tes yang lulus")
        .unwrap();
    assert!(overridden.override_passed);
    assert_eq!(overridden.passed_standard, Some(true));

    tick();
    let undecided = service
        .record_assessment(psikotes_input(application.id, None, Some(5000)))
        .unwrap();
    service.reauth(PW).unwrap();
    let overridden = service
        .override_assessment(
            undecided.id,
            "hasil tes belum ada standar; diloloskan manual",
        )
        .unwrap();
    assert!(overridden.override_passed);
    assert!(overridden.effectively_passed());
}

#[test]
fn psikotes_latest_record_wins_in_recommendation() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Tes Berganda",
        "multiple@example.com",
        ConsentStatus::Granted,
    );

    let first = service
        .record_assessment(psikotes_input(application.id, Some(false), Some(2000)))
        .unwrap();
    let rec = service.recommendation(application.id).unwrap();
    assert!(rec.assessment_blocked);
    assert!(rec.reasons.contains(&"psikotes_failed".to_owned()));

    tick();
    let second = service
        .record_assessment(psikotes_input(application.id, Some(true), Some(9000)))
        .unwrap();
    let rec = service.recommendation(application.id).unwrap();
    assert!(
        !rec.assessment_blocked,
        "latest pass supersedes earlier fail"
    );
    assert!(!rec.reasons.contains(&"psikotes_failed".to_owned()));

    // assessments_for is newest-first: the pass now leads.
    let listed = service.assessments_for(application.id).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, second.id);
    assert_eq!(listed[1].id, first.id);

    // A newer fail blocks again, and overriding that fail unblocks.
    tick();
    let third = service
        .record_assessment(psikotes_input(application.id, Some(false), Some(1000)))
        .unwrap();
    assert!(
        service
            .recommendation(application.id)
            .unwrap()
            .assessment_blocked
    );
    service.reauth(PW).unwrap();
    service
        .override_assessment(third.id, "tes ulang dinilai layak oleh HR penilai")
        .unwrap();
    assert!(
        !service
            .recommendation(application.id)
            .unwrap()
            .assessment_blocked
    );
}

#[test]
fn psikotes_undecided_latest_standard_blocks_recommendation() {
    // Pin: a latest psikotes with passed_standard=None is treated as
    // not effectively passed, so it blocks (fail-closed) — but the reason
    // distinguishes pending (no standard recorded) from failed.
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Tes Tanpa Standar",
        "nostandard@example.com",
        ConsentStatus::Granted,
    );
    service
        .record_assessment(psikotes_input(application.id, None, Some(5000)))
        .unwrap();
    let rec = service.recommendation(application.id).unwrap();
    assert!(rec.assessment_blocked);
    assert!(rec.reasons.contains(&"psikotes_pending".to_owned()));
    assert!(!rec.reasons.contains(&"psikotes_failed".to_owned()));
}

// ---------------------------------------------------------------------
// 4. Recommendation bands
// ---------------------------------------------------------------------

#[test]
fn recommendation_service_fad_fail_alone() {
    let mut service = service_with_second();
    let job = open_requisition_job(
        &mut service,
        "Software Engineer",
        &["Informatika"],
        Some(300),
        Some(12),
        Some("B"),
    );
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Gagal FAD Saja",
        "fadonly@example.com",
        ConsentStatus::Granted,
    );
    let rec = service.recommendation(application.id).unwrap();
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    assert!(!rec.fad_eligible);
    assert!(!rec.assessment_blocked);
    assert_eq!(rec.reasons, vec!["fad_not_met".to_owned()]);
    assert_eq!(rec.combined_bp, None);

    // A passing psikotes does not rescue a FAD failure.
    service
        .record_assessment(psikotes_input(application.id, Some(true), Some(9000)))
        .unwrap();
    let rec = service.recommendation(application.id).unwrap();
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    assert_eq!(rec.reasons, vec!["fad_not_met".to_owned()]);
}

#[test]
fn recommendation_service_psikotes_fail_alone_and_no_evidence() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");

    // No evidence at all on an unconfigured job.
    let (_, bare) = manual_candidate(
        &mut service,
        job.id,
        "Tanpa Bukti",
        "noevidence@example.com",
        ConsentStatus::Granted,
    );
    let rec = service.recommendation(bare.id).unwrap();
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    assert!(rec.fad_eligible);
    assert!(!rec.assessment_blocked);
    assert_eq!(rec.combined_bp, None);
    assert_eq!(rec.reasons, vec!["no_evidence".to_owned()]);

    // Psikotes failure alone.
    let (_, failed) = manual_candidate(
        &mut service,
        job.id,
        "Gagal Psikotes",
        "psifail@example.com",
        ConsentStatus::Granted,
    );
    service
        .record_assessment(psikotes_input(failed.id, Some(false), Some(1000)))
        .unwrap();
    let rec = service.recommendation(failed.id).unwrap();
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    assert!(rec.fad_eligible);
    assert!(rec.assessment_blocked);
    assert_eq!(rec.reasons, vec!["psikotes_failed".to_owned()]);
}

#[test]
fn recommendation_band_direct_core_boundaries() {
    // Exactly at the thresholds.
    let rec = recommendation_band(Some(7_500), None, true, false);
    assert_eq!(rec.band, RecommendationBand::Recommend);
    assert_eq!(rec.combined_bp, Some(7_500));
    assert!(rec.reasons.is_empty());

    let rec = recommendation_band(Some(5_500), None, true, false);
    assert_eq!(rec.band, RecommendationBand::Consider);
    assert_eq!(rec.combined_bp, Some(5_500));

    // One point below each threshold.
    let rec = recommendation_band(Some(7_499), None, true, false);
    assert_eq!(rec.band, RecommendationBand::Consider);
    let rec = recommendation_band(Some(5_499), None, true, false);
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    assert!(rec.reasons.is_empty(), "low score carries no reason string");

    // Interview-only evidence: centi × 20 = bp.
    let rec = recommendation_band(None, Some(375), true, false);
    assert_eq!(rec.combined_bp, Some(7_500));
    assert_eq!(rec.band, RecommendationBand::Recommend);
    let rec = recommendation_band(None, Some(275), true, false);
    assert_eq!(rec.combined_bp, Some(5_500));
    assert_eq!(rec.band, RecommendationBand::Consider);

    // Combined weighting is (cv*2 + interview_bp*3) / 5.
    let rec = recommendation_band(Some(10_000), Some(0), true, false);
    assert_eq!(rec.combined_bp, Some(4_000));
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    let rec = recommendation_band(Some(0), Some(500), true, false);
    assert_eq!(rec.combined_bp, Some(6_000));
    assert_eq!(rec.band, RecommendationBand::Consider);
    let rec = recommendation_band(Some(6_000), Some(300), true, false);
    assert_eq!(rec.combined_bp, Some(6_000));

    // Hard blockers override any score and keep the combined value.
    let rec = recommendation_band(Some(10_000), Some(500), false, false);
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    assert_eq!(rec.combined_bp, Some(10_000));
    assert_eq!(rec.reasons, vec!["fad_not_met".to_owned()]);

    let rec = recommendation_band(Some(10_000), None, true, true);
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    assert_eq!(rec.reasons, vec!["psikotes_failed".to_owned()]);

    let rec = recommendation_band(Some(10_000), None, false, true);
    assert_eq!(
        rec.reasons,
        vec!["fad_not_met".to_owned(), "psikotes_failed".to_owned()]
    );

    // No evidence — and no_evidence is only appended when no hard
    // blocker already explains the band.
    let rec = recommendation_band(None, None, true, false);
    assert_eq!(rec.band, RecommendationBand::NotRecommend);
    assert_eq!(rec.combined_bp, None);
    assert_eq!(rec.reasons, vec!["no_evidence".to_owned()]);
    let rec = recommendation_band(None, None, false, false);
    assert_eq!(rec.reasons, vec!["fad_not_met".to_owned()]);
}

// ---------------------------------------------------------------------
// 5. Talent pool
// ---------------------------------------------------------------------

#[test]
fn talent_pool_toggles_persist_and_unknown_application_errors() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Kandidat Cadangan",
        "reserve@example.com",
        ConsentStatus::Granted,
    );
    assert!(!service.application(application.id).unwrap().talent_pool);

    let pooled = service
        .set_talent_pool(application.id, true, "cadangan untuk batch berikutnya")
        .unwrap();
    assert!(pooled.talent_pool);
    assert!(service.application(application.id).unwrap().talent_pool);

    let unpooled = service
        .set_talent_pool(application.id, false, "dikeluarkan dari cadangan")
        .unwrap();
    assert!(!unpooled.talent_pool);
    assert!(!service.application(application.id).unwrap().talent_pool);

    service
        .set_talent_pool(application.id, true, "cadangan lagi untuk batch berikutnya")
        .unwrap();
    assert!(service.application(application.id).unwrap().talent_pool);

    // Unknown application id errors (store failures surface as E_STORE).
    let err = service
        .set_talent_pool(ApplicationId::new(), true, "cadangan hantu")
        .unwrap_err();
    assert!(err.code() == "E_STORE" || err.code() == "E_NOT_FOUND");
}

// ---------------------------------------------------------------------
// 6. DAA
// ---------------------------------------------------------------------

#[test]
fn daa_request_is_idempotent_and_pending_filters_decided() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Kandidat DAA",
        "daa@example.com",
        ConsentStatus::Granted,
    );

    let first = service
        .request_user_interview(application.id, "mohon review user")
        .unwrap();
    let again = service
        .request_user_interview(application.id, "pengingat kedua")
        .unwrap();
    assert_eq!(
        first.id, again.id,
        "second request returns the open approval"
    );

    let pending = service
        .pending_approvals_for_application(application.id)
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, first.id);

    // The requester cannot decide their own DAA while dika exists.
    service.reauth(PW).unwrap();
    let err = service
        .decide_approval(&first.id, true, "setuju sendiri")
        .unwrap_err();
    assert_eq!(err.code(), "E_SELF_APPROVAL");

    as_second(&mut service);
    let decided = service
        .decide_approval(&first.id, true, "user menyetujui wawancara")
        .unwrap();
    assert_eq!(decided.status, ApprovalStatus::Approved);

    // Decided approvals leave the pending list and cannot be re-decided.
    let pending = service
        .pending_approvals_for_application(application.id)
        .unwrap();
    assert!(!pending.iter().any(|item| item.id == first.id));
    service.reauth(PW2).unwrap();
    let err = service
        .decide_approval(&first.id, true, "setujui lagi")
        .unwrap_err();
    assert_eq!(err.code(), "E_APPROVAL_CLOSED");

    // A fresh request after the decision creates a new approval.
    as_rina(&mut service);
    let renewed = service
        .request_user_interview(application.id, "mohon review ulang")
        .unwrap();
    assert_ne!(renewed.id, first.id);
    let pending = service
        .pending_approvals_for_application(application.id)
        .unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, renewed.id);
}

#[test]
fn daa_request_without_consent_errors() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Belum Setuju DAA",
        "daanoconsent@example.com",
        ConsentStatus::Pending,
    );
    let err = service
        .request_user_interview(application.id, "mohon tanpa persetujuan")
        .unwrap_err();
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");
    assert!(
        service
            .pending_approvals_for_application(application.id)
            .unwrap()
            .is_empty()
    );
}

// ---------------------------------------------------------------------
// 7. Final review (D4E)
// ---------------------------------------------------------------------

#[test]
fn final_review_partial_checks_fail_and_payload_records_all_three() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Kandidat Final",
        "final@example.com",
        ConsentStatus::Granted,
    );

    service.reauth(PW).unwrap();
    let partial = service
        .record_final_review(FinalReviewInput {
            application_id: application.id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: false,
            note: Some("persetujuan user belum turun".into()),
        })
        .unwrap();
    assert_eq!(partial.kind, AssessmentKind::FinalReview);
    assert_eq!(partial.passed_standard, Some(false));

    let payload: serde_json::Value = serde_json::from_str(partial.payload_json.as_deref().unwrap())
        .expect("payload_json is JSON");
    assert_eq!(payload["documents_verified"], true);
    assert_eq!(payload["evaluation_reviewed"], true);
    assert_eq!(payload["user_approved"], false);

    // assessments_for surfaces it with kind final_review.
    let listed = service.assessments_for(application.id).unwrap();
    assert!(listed.iter().any(|item| item.id == partial.id
        && item.kind == AssessmentKind::FinalReview
        && item.passed_standard == Some(false)));

    // All three checks pass the standard.
    tick();
    service.reauth(PW).unwrap();
    let full = service
        .record_final_review(FinalReviewInput {
            application_id: application.id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: true,
            note: None,
        })
        .unwrap();
    assert_eq!(full.passed_standard, Some(true));
    let payload: serde_json::Value =
        serde_json::from_str(full.payload_json.as_deref().unwrap()).unwrap();
    assert_eq!(payload["user_approved"], true);
}

// ---------------------------------------------------------------------
// 8. Web import
// ---------------------------------------------------------------------

#[test]
fn web_import_unknown_job_and_consent_false_row_error() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");

    // Unknown job title (no parseable UUID to resolve by).
    let mut unknown = web_input(None, "EDGE-WEB-1", "Judul Aneh", "wizard@example.com");
    unknown.job_title = Some("Chief Wizard".into());
    let err = service.import_web_applications(vec![unknown]).unwrap_err();
    assert_eq!(err.code(), "E_WEB_IMPORT");

    // consent=false row.
    let mut no_consent = web_input(
        Some(job.id),
        "EDGE-WEB-2",
        "Tanpa Izin",
        "noconsent@example.com",
    );
    no_consent.consent = false;
    let err = service
        .import_web_applications(vec![no_consent])
        .unwrap_err();
    assert_eq!(err.code(), "E_WEB_IMPORT");

    // Empty external id hits the same validation.
    let mut no_external = web_input(Some(job.id), "", "Tanpa ID", "noid@example.com");
    no_external.external_id = "   ".to_owned();
    let err = service
        .import_web_applications(vec![no_external])
        .unwrap_err();
    assert_eq!(err.code(), "E_WEB_IMPORT");

    // Nothing was imported by the failing rows.
    assert!(service.list_applications(None).unwrap().is_empty());
    let _ = job;
}

#[test]
fn web_import_duplicate_email_different_job_imports_both() {
    let mut service = service_with_second();
    let job_a = plain_job(&mut service, "Backend Engineer");
    let job_b = plain_job(&mut service, "Data Analyst");

    let first = import_one(
        &mut service,
        web_input(
            Some(job_a.id),
            "EDGE-DUP-1",
            "Email Sama",
            "same@example.com",
        ),
    );
    let second = import_one(
        &mut service,
        web_input(
            Some(job_b.id),
            "EDGE-DUP-2",
            "Email Sama",
            "same@example.com",
        ),
    );
    assert_ne!(first, second);
    assert_eq!(service.application(first).unwrap().job_id, job_a.id);
    assert_eq!(service.application(second).unwrap().job_id, job_b.id);

    // The same email to the SAME job is the dedup case.
    let outcome = service
        .import_web_applications(vec![web_input(
            Some(job_a.id),
            "EDGE-DUP-3",
            "Email Sama Lagi",
            "same@example.com",
        )])
        .unwrap();
    assert_eq!(outcome.imported, 0);
    assert_eq!(outcome.skipped, 1);
}

#[test]
fn web_import_by_uuid_string_and_cvless_dck_cv_absent() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");

    // A parseable job UUID resolves by id even when the title disagrees.
    let mut by_uuid = web_input(
        Some(job.id),
        "EDGE-UUID-1",
        "Lewat UUID",
        "uuid@example.com",
    );
    by_uuid.job_title = Some("Totally Different Title".into());
    by_uuid.cv_text = None;
    let application_id = import_one(&mut service, by_uuid);
    assert_eq!(service.application(application_id).unwrap().job_id, job.id);

    // CV-less import: no document, and DCK marks the cv field absent.
    let candidate_id = service.application(application_id).unwrap().candidate_id;
    assert!(
        service
            .candidate(candidate_id)
            .unwrap()
            .document_ids
            .is_empty()
    );
    let dck = service.dck_report(application_id).unwrap();
    let cv_field = dck.fields.iter().find(|field| field.key == "cv").unwrap();
    assert!(!cv_field.present);
    assert!(!dck.complete);

    // Contrast: a CV-bearing import marks the field present.
    let mut with_cv = web_input(
        Some(job.id),
        "EDGE-UUID-2",
        "Punya CV",
        "withcv@example.com",
    );
    with_cv.cv_text = Some("Curriculum vitae: backend engineer pengalaman lima tahun.".into());
    let cv_app = import_one(&mut service, with_cv);
    let dck = service.dck_report(cv_app).unwrap();
    assert!(
        dck.fields
            .iter()
            .find(|field| field.key == "cv")
            .unwrap()
            .present
    );
}

#[test]
fn web_import_unknown_uuid_and_closed_job_behaviour() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");

    // Pin: a parseable-but-unknown job UUID errors from the store and
    // does NOT fall back to the (valid) title — title fallback only
    // applies to unparseable placeholder ids.
    let mut unknown_uuid = web_input(None, "EDGE-UUID-3", "UUID Hantu", "ghost@example.com");
    unknown_uuid.job_id = Some(JobId::new().to_string());
    unknown_uuid.job_title = Some("Backend Engineer".into());
    let err = service
        .import_web_applications(vec![unknown_uuid])
        .unwrap_err();
    assert!(err.code() == "E_STORE" || err.code() == "E_NOT_FOUND");

    // A closed (rejected FPPK) job refuses web imports by UUID.
    let draft = service
        .create_job_requisition(requisition_input("Ditolak FPPK", &[], None, None, None))
        .unwrap();
    as_second(&mut service);
    service
        .decide_job_requisition(draft.id, false, "kebutuhan dibatalkan sepihak")
        .unwrap();
    as_rina(&mut service);
    let err = service
        .import_web_applications(vec![web_input(
            Some(draft.id),
            "EDGE-UUID-4",
            "Sesudah Tutup",
            "closed@example.com",
        )])
        .unwrap_err();
    assert_eq!(err.code(), "E_WEB_IMPORT");
    let _ = job;
}

// ---------------------------------------------------------------------
// 9. Consent withdrawal mid-flow
// ---------------------------------------------------------------------

#[test]
fn consent_withdrawal_midflow_blocks_assessment_daa_and_fad_reject() {
    let mut service = service_with_second();
    let job = open_requisition_job(
        &mut service,
        "Software Engineer",
        &["Informatika"],
        Some(300),
        Some(12),
        Some("B"),
    );
    // Missing FAD data, so this candidate is FAD-failing.
    let (candidate, application) = manual_candidate(
        &mut service,
        job.id,
        "Menarik Persetujuan",
        "withdrawmid@example.com",
        ConsentStatus::Granted,
    );

    // While granted, recording and DAA requests work.
    service
        .record_assessment(psikotes_input(application.id, Some(true), Some(7000)))
        .unwrap();
    service
        .request_user_interview(application.id, "mohon review user")
        .unwrap();

    // Withdraw recruitment consent through the service API.
    service
        .withdraw_consent(
            SubjectType::Candidate,
            &candidate.id.to_string(),
            "kandidat menarik persetujuan pemrosesan",
            Some(ConsentPurpose::Recruitment),
        )
        .unwrap();
    assert_eq!(
        service.candidate(candidate.id).unwrap().consent,
        ConsentStatus::Withdrawn
    );

    let err = service
        .record_assessment(psikotes_input(application.id, Some(true), Some(7000)))
        .unwrap_err();
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");

    // Consent is checked before the idempotent-open-approval return.
    let err = service
        .request_user_interview(application.id, "mohon lagi setelah tarik")
        .unwrap_err();
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");

    // Consent is checked before the FAD-eligibility gate.
    service.reauth(PW).unwrap();
    let err = service
        .confirm_fad_reject(application.id, "semua kriteria wajib tidak terpenuhi")
        .unwrap_err();
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");

    service.reauth(PW).unwrap();
    let err = service
        .record_final_review(FinalReviewInput {
            application_id: application.id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: true,
            note: None,
        })
        .unwrap_err();
    assert_eq!(err.code(), "E_CONSENT_REQUIRED");

    // Nothing about the application was closed by the blocked calls.
    assert_eq!(
        format!("{:?}", service.application(application.id).unwrap().stage),
        "Imported"
    );

    // A fresh grant (new consent record) re-enables processing.
    service
        .grant_consent(
            SubjectType::Candidate,
            &candidate.id.to_string(),
            ConsentPurpose::Recruitment,
            "persetujuan tertulis baru",
        )
        .unwrap();
    assert_eq!(
        service.candidate(candidate.id).unwrap().consent,
        ConsentStatus::Granted
    );
    service
        .record_assessment(psikotes_input(application.id, Some(true), Some(7000)))
        .unwrap();
}

// ---------------------------------------------------------------------
// 10. Candidate withdrawal (administrative closure)
// ---------------------------------------------------------------------

#[test]
fn withdraw_application_succeeds_short_reason_terminal_and_consent_states() {
    let mut service = service_with_second();
    let job = plain_job(&mut service, "Backend Engineer");

    // Granted consent: short reasons are refused with no state change.
    let (_, application) = manual_candidate(
        &mut service,
        job.id,
        "Kandidat Mundur",
        "withdrawok@example.com",
        ConsentStatus::Granted,
    );
    for short in ["pendek", "123456789", "  pendek  "] {
        let err = service
            .withdraw_application(application.id, short)
            .unwrap_err();
        assert_eq!(err.code(), "E_REJECT_REASON", "reason {short:?}");
    }
    assert_eq!(
        service.application(application.id).unwrap().stage,
        ApplicationStage::Imported,
        "a refused withdrawal must not close the application"
    );

    // A sufficient reason withdraws silently: stage + stored reason,
    // persisted, and audited as application.withdrawn.
    let withdrawn = service
        .withdraw_application(application.id, "kandidat mengundurkan diri dari proses")
        .unwrap();
    assert_eq!(withdrawn.stage, ApplicationStage::Withdrawn);
    assert_eq!(
        withdrawn.rejection_reason.as_deref(),
        Some("kandidat mengundurkan diri dari proses")
    );
    assert_eq!(
        service.application(application.id).unwrap().stage,
        ApplicationStage::Withdrawn
    );
    assert!(
        service
            .audit_recent(100)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "application.withdrawn"
                && entry.subject_id == application.id.to_string()),
        "withdrawal writes an application.withdrawn audit entry"
    );

    // Withdrawn is terminal: a second withdrawal is refused.
    let err = service
        .withdraw_application(application.id, "penarikan kedua yang cukup panjang")
        .unwrap_err();
    assert_eq!(err.code(), "E_APPLICATION_CLOSED");

    // An already-rejected (terminal) application cannot be withdrawn.
    let (_, rejected) = manual_candidate(
        &mut service,
        job.id,
        "Sudah Ditolak",
        "withdrawrejected@example.com",
        ConsentStatus::Granted,
    );
    service.reauth(PW).unwrap();
    service
        .reject_candidate(rejected.id, "kandidat tidak memenuhi kualifikasi lowongan")
        .unwrap();
    let err = service
        .withdraw_application(rejected.id, "coba tarik yang sudah ditolak")
        .unwrap_err();
    assert_eq!(err.code(), "E_APPLICATION_CLOSED");
    assert_eq!(
        service.application(rejected.id).unwrap().stage,
        ApplicationStage::Rejected
    );

    // Withdrawal is silent administrative closure, so consent state
    // must not block it: Pending and Withdrawn both withdraw (no
    // E_CONSENT_REQUIRED, unlike processing operations).
    for (name, email, consent) in [
        (
            "Persetujuan Pending",
            "withdrawpending@example.com",
            ConsentStatus::Pending,
        ),
        (
            "Persetujuan Ditarik",
            "withdrawnconsent@example.com",
            ConsentStatus::Withdrawn,
        ),
    ] {
        let (_, app) = manual_candidate(&mut service, job.id, name, email, consent);
        let withdrawn = service
            .withdraw_application(app.id, "tutup administratif tanpa persetujuan")
            .unwrap();
        assert_eq!(withdrawn.stage, ApplicationStage::Withdrawn, "{name}");
        assert_eq!(
            service.application(app.id).unwrap().stage,
            ApplicationStage::Withdrawn,
            "{name} persisted"
        );
    }
}
