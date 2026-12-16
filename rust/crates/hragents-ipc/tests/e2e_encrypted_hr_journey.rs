#![cfg(feature = "sqlcipher")]

//! A complete encrypted-database journey: batch CV → consent → score → stages
//! → offer → employee/compensation/contract → verified rates → payroll → audit.
//! This is the packaged path, not the keyless in-memory harness.

use base64::Engine;
use hragents_core::hiring::{Dimension, Rubric};
use hragents_core::money::Money;
use hragents_core::payroll::PayrollKind;
use hragents_core::statutory::{ReviewScope, ReviewSubjectKind};
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    AppService, BatchFileInput, CompanyProfileView, PayrollDecision, RecordStatutoryReviewInput,
    SetupInput,
};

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
fn encrypted_hr_journey_builds_an_employee_and_pays_them() {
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
    service
        .update_company(
            "Nusantara Labs PT",
            Some("01.234.567.8-901.000"),
            Some("Jl. Sudirman 1, Jakarta"),
        )
        .unwrap();
    let company: CompanyProfileView = service.company_profile().unwrap();
    assert_eq!(company.legal_name, "Nusantara Labs PT");
    assert_eq!(company.npwp.as_deref(), Some("01.234.567.8-901.000"));
    assert_eq!(company.address.as_deref(), Some("Jl. Sudirman 1, Jakarta"));

    let job = service.create_job("Backend Engineer", "Product").unwrap();
    service.save_job_rubric(job.id, rubric()).unwrap();
    let cv = "Dimas Pratama — dimas@example.com\n\
              Built a Rust ingestion pipeline handling 2M events per day. \
              Reduced p99 latency from 900ms to 180ms across checkout.";
    let batch = service
        .import_candidates_batch(
            job.id,
            vec![BatchFileInput {
                filename: "dimas-cv.txt".into(),
                mime_type: "text/plain".into(),
                base64: base64::engine::general_purpose::STANDARD.encode(cv.as_bytes()),
                tags: Vec::new(),
            }],
        )
        .unwrap();
    assert_eq!(batch.imported, 1);
    assert_eq!(service.grant_batch_consent(&batch.batch_id).unwrap(), 1);
    assert_eq!(
        service.score_import_batch(&batch.batch_id).unwrap().scored,
        1
    );
    let candidate_id = batch.items[0].candidate_id.clone().unwrap();
    let application_id = batch.items[0].application_id.clone().unwrap();
    let document_id = batch.items[0].document_id.clone().unwrap();
    let candidate = service.candidate(candidate_id.parse().unwrap()).unwrap();
    assert_eq!(candidate.email.as_deref(), Some("dimas@example.com"));
    let application_id: hragents_core::ids::ApplicationId = application_id.parse().unwrap();
    assert!(service.evaluation_for(application_id).unwrap().is_some());
    assert_eq!(
        service
            .read_document(document_id.parse().unwrap())
            .unwrap()
            .1,
        cv.as_bytes()
    );

    for stage in ["screening", "review", "interview", "offer"] {
        service.advance_application(application_id, stage).unwrap();
    }
    service.reauth(PASSWORD).unwrap();
    service
        .record_final_review(hragents_ipc::FinalReviewInput {
            application_id: application_id,
            documents_verified: true,
            evaluation_reviewed: true,
            user_approved: true,
            note: Some("final review lengkap untuk tawaran".into()),
        })
        .unwrap();
    let offer = service
        .create_offer(
            application_id,
            "Backend Engineer",
            Some(12_000_000 * 100),
            Some(BusinessDate::parse("2026-12-01").unwrap()),
            None,
        )
        .unwrap();
    service.reauth(PASSWORD).unwrap();
    service.approve_offer(offer.id).unwrap();
    let letter = service.generate_offer_letter(offer.id).unwrap();
    service.send_offer(offer.id).unwrap();
    let (_, pdf) = service.read_document(letter.id).unwrap();
    assert!(pdf.starts_with(b"%PDF"), "offer letter is a real PDF");
    assert!(
        String::from_utf8_lossy(&pdf).contains("OFFER OF EMPLOYMENT"),
        "the letter contains its title"
    );
    assert!(
        String::from_utf8_lossy(&pdf).contains("12000000"),
        "the letter contains the salary"
    );
    assert!(
        service
            .sign_and_accept_offer(offer.id, "Someone Else", true)
            .is_err(),
        "a mismatched typed name is refused"
    );
    let signed = service
        .sign_and_accept_offer(offer.id, "Dimas Pratama", true)
        .unwrap();
    assert!(signed.signature_hash.is_some());
    assert!(signed.signed_at.is_some());
    let employee = service.onboard_accepted_offer(offer.id).unwrap();
    assert_eq!(employee.full_name, "Dimas Pratama");
    assert_eq!(
        service
            .compensation_for(employee.id, BusinessDate::parse("2026-12-01").unwrap())
            .unwrap()
            .expect("offer salary becomes compensation")
            .base_salary,
        Money::from_rupiah(12_000_000).unwrap()
    );
    assert_eq!(service.list_contracts(Some(employee.id)).unwrap().len(), 1);
    service
        .update_employee(
            employee.id,
            hragents_ipc::UpdateEmployeeInput {
                version: employee.version,
                employee_no: employee.employee_no.clone(),
                full_name: employee.full_name.clone(),
                preferred_name: None,
                email: employee.email.clone(),
                phone: None,
                job_title: employee.job_title.clone(),
                org_unit: employee.org_unit.clone(),
                manager_id: None,
                shift_id: None,
                status: "active".into(),
                hire_date: employee.hire_date,
                end_date: None,
                birth_date: None,
                ptkp_status: Some("TK/0".into()),
                dependents: 0,
                jkk_risk_class: Some(1),
                npwp: Some("01.234.567.8-901.000".into()),
                bank_name: Some("BCA".into()),
                bank_account: Some("1234567890".into()),
                bpjs_kesehatan_no: Some("0001234567890".into()),
                bpjs_ketenagakerjaan_no: Some("0001234567891".into()),
            },
        )
        .unwrap();

    service
        .seed_demo_rate_tables(BusinessDate::parse("2026-01-01").unwrap())
        .unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .verify_rate_table(table.id, "journey fixture: operator source note")
            .unwrap();
    }
    service.reauth(PASSWORD).unwrap();
    for table in service.rate_tables().unwrap() {
        service
            .record_statutory_review(RecordStatutoryReviewInput {
                subject_kind: ReviewSubjectKind::RateTable,
                subject_id: table.id.to_string(),
                scope: ReviewScope::RateTable,
                reviewer_name: "Journey fixture — not a real attestation".into(),
                reviewer_firm: Some("HRAgents test suite".into()),
                reviewer_reference: "FIXTURE-ENCRYPTED-JOURNEY".into(),
                reviewed_on: BusinessDate::today(),
                note: Some("Automated test fixture; never a production approval.".into()),
            })
            .unwrap();
    }
    service
        .record_statutory_review(RecordStatutoryReviewInput {
            subject_kind: ReviewSubjectKind::Policy,
            subject_id: "thr_pph21".into(),
            scope: ReviewScope::ThrPolicy,
            reviewer_name: "Journey fixture — not a real attestation".into(),
            reviewer_firm: Some("HRAgents test suite".into()),
            reviewer_reference: "FIXTURE-ENCRYPTED-JOURNEY".into(),
            reviewed_on: BusinessDate::today(),
            note: Some("Automated test fixture; never a production approval.".into()),
        })
        .unwrap();
    let period = BusinessDate::parse("2026-12-01").unwrap();
    let preview = service.payroll_preview(period).unwrap();
    let decisions: Vec<PayrollDecision> = preview
        .lines
        .iter()
        .map(|line| PayrollDecision {
            employee_id: line.input.employee_id,
            deduct_missing_checkin_x2: 0,
            approved_overtime_minutes: 0,
            note: String::new(),
            ..PayrollDecision::default()
        })
        .collect();
    let payroll = service
        .compute_payroll_from_preview(PayrollKind::Monthly, period, decisions)
        .unwrap();
    assert_eq!(payroll.run.lines.len(), 1);
    assert_eq!(
        payroll.run.lines[0].base_salary,
        Money::from_rupiah(12_000_000).unwrap()
    );
    service.reauth(PASSWORD).unwrap();
    let approved = service.approve_payroll(payroll.run.id).unwrap();
    assert_eq!(
        format!("{:?}", approved.status),
        "Approved",
        "the encrypted journey can sign off a payroll run"
    );
    assert!(service.audit_verify().unwrap().entries > 10);
}
