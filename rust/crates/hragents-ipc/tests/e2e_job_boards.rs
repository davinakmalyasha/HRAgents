//! Job-board syndication export at the service layer: only Open,
//! unexpired jobs are emitted (with their expires_on), drafts and
//! expired postings never appear, and bad board settings are refused
//! before any payload is generated.

use hragents_core::Role;
use hragents_core::hiring::JobStatus;
use hragents_core::time::BusinessDate;
use hragents_ipc::{AppService, JobBoardExportInput, JobRequisitionInput, SetupInput};

const PW: &str = "correct horse battery staple";
const PW2: &str = "second operator password";

fn service_with_second() -> AppService {
    let mut service = AppService::open_in_memory().unwrap();
    service
        .setup_first_run(SetupInput {
            company_name: "Nusantara Kopi".into(),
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

fn requisition(title: &str, expires_on: Option<BusinessDate>) -> JobRequisitionInput {
    JobRequisitionInput {
        title: title.to_owned(),
        org_unit: "Teknologi".to_owned(),
        location: "Jakarta".to_owned(),
        employment_type: "full_time".to_owned(),
        openings: 1,
        description: Some("Barista and operations role.".into()),
        requisition_no: Some(format!("FPPK-BOARD-{title}")),
        requested_by: Some("Board Harness".into()),
        justification: Some("Kebutuhan tim pada proyek berjalan".into()),
        posting_channels: vec!["indeed".into()],
        fad_required_majors: Vec::new(),
        fad_min_gpa_centi: None,
        fad_min_experience_months: None,
        fad_min_accreditation: None,
        expires_on,
    }
}

fn open_job(
    service: &mut AppService,
    title: &str,
    expires_on: Option<BusinessDate>,
) -> hragents_core::ids::JobId {
    let draft = service
        .create_job_requisition(requisition(title, expires_on))
        .unwrap();
    as_second(service);
    let opened = service
        .decide_job_requisition(draft.id, true, "FPPK disetujui, lowongan dibuka")
        .unwrap();
    assert_eq!(opened.status, JobStatus::Open);
    as_rina(service);
    opened.id
}

fn export(service: &mut AppService, kind: &str) -> hragents_ipc::JobBoardExportView {
    service
        .export_job_board_feed(JobBoardExportInput {
            board_kind: kind.into(),
            company_name: "Nusantara Kopi".into(),
            apply_base_url: "https://careers.example.com".into(),
            source_tag: "indeed".into(),
        })
        .unwrap()
}

#[test]
fn export_emits_only_open_unexpired_jobs_with_expiry() {
    let mut service = service_with_second();
    let future = BusinessDate::today().add_days(30);
    let open_undated = open_job(&mut service, "Barista", None);
    let open_dated = open_job(&mut service, "Kasir", Some(future));
    let _expired = open_job(&mut service, "Kurir", Some(date_past()));
    // A draft that was never approved must never syndicate.
    let _draft = service
        .create_job_requisition(requisition("Satpam", None))
        .unwrap();

    let view = export(&mut service, "generic_json");
    assert_eq!(view.count, 2);
    let body: serde_json::Value = serde_json::from_str(&view.payload).unwrap();
    assert_eq!(body["format"], "hragents-job-boards/1");
    let ids: Vec<&str> = body["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&open_undated.to_string().as_str()));
    assert!(ids.contains(&open_dated.to_string().as_str()));

    let indeed = export(&mut service, "indeed_xml");
    assert_eq!(indeed.count, 2);
    assert!(
        indeed
            .payload
            .contains(&format!("{}{}", "<expire_date>", future)),
        "indeed feed carries the expiry date: {}",
        indeed.payload
    );
    assert!(indeed.payload.contains("Barista"));
}

fn date_past() -> BusinessDate {
    BusinessDate::today().add_days(-1)
}

#[test]
fn export_refuses_bad_board_settings() {
    let mut service = service_with_second();
    let _job = open_job(&mut service, "Barista", None);

    let bad_kind = service
        .export_job_board_feed(JobBoardExportInput {
            board_kind: "carrier_pigeon".into(),
            company_name: "Nusantara Kopi".into(),
            apply_base_url: "https://careers.example.com".into(),
            source_tag: "indeed".into(),
        })
        .unwrap_err();
    assert_eq!(bad_kind.code(), "E_BOARD_KIND");

    let bad_base = service
        .export_job_board_feed(JobBoardExportInput {
            board_kind: "rss".into(),
            company_name: "Nusantara Kopi".into(),
            apply_base_url: "http://careers.example.com".into(),
            source_tag: "indeed".into(),
        })
        .unwrap_err();
    assert_eq!(bad_base.code(), "E_BOARD_BASE_URL");

    let bad_tag = service
        .export_job_board_feed(JobBoardExportInput {
            board_kind: "rss".into(),
            company_name: "Nusantara Kopi".into(),
            apply_base_url: "https://careers.example.com".into(),
            source_tag: "Indeed!".into(),
        })
        .unwrap_err();
    assert_eq!(bad_tag.code(), "E_BOARD_SOURCE_TAG");

    let no_company = service
        .export_job_board_feed(JobBoardExportInput {
            board_kind: "rss".into(),
            company_name: "  ".into(),
            apply_base_url: "https://careers.example.com".into(),
            source_tag: "indeed".into(),
        })
        .unwrap_err();
    assert_eq!(no_company.code(), "E_BOARD_COMPANY");
}

#[test]
fn export_requires_hr_seat() {
    let mut service = service_with_second();
    service.reauth(PW).unwrap();
    service
        .create_operator("audita", "audita", PW2, Role::ReadOnlyAuditor)
        .unwrap();
    service.logout().ok();
    service.login("audita", PW2).unwrap();
    let err = service
        .export_job_board_feed(JobBoardExportInput {
            board_kind: "rss".into(),
            company_name: "Nusantara Kopi".into(),
            apply_base_url: "https://careers.example.com".into(),
            source_tag: "indeed".into(),
        })
        .unwrap_err();
    assert_eq!(err.code(), "E_FORBIDDEN");
}
