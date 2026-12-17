//! Hiring workflow services: scheduling, offers, messaging, feedback.
//!
//! Same pattern as growth_services: session/audit/store rules shared with the
//! core AppService. Every consequential transition is named and audited.

use super::{AppError, AppResult, AppService, EvaluationView};
use hragents_agents::provider::ProviderExtractor;
use hragents_agents::{ExtractionRequest, Extractor, KeywordExtractor, documents_text};
use hragents_core::approvals::{ApprovalKind, ApprovalRequest, ApprovalStatus, Priority};
use hragents_core::compensation::Compensation;
use hragents_core::compliance::{ConsentPurpose, ConsentRecord, SubjectType};
use hragents_core::error::DomainError;
use hragents_core::hiring::{
    Assessment, AssessmentKind, Candidate, ConsentStatus, DckReport, Evaluation, FadReport, Job,
    JobBoardConfig, JobStatus, Recommendation, Rubric, WEB_APPLICATIONS_FORMAT, dck_completeness,
    eligible_syndication_jobs, evaluate_fad, evaluate_policy, indeed_xml_feed, job_board_json_feed,
    job_postings_json_ld, parse_cv_profile, recommendation_band, rss_feed,
};
use hragents_core::hiring_comms::{
    CandidateMessage, FeedbackReport, InterviewSlot, MessageChannel, MessageKind, MessageTemplate,
    Offer, ScheduleProposal,
};
use hragents_core::ids::{
    ApplicationId, AssessmentId, CandidateId, ContractId, DocumentId, JobId, MessageId,
    MessageTemplateId, OfferId, ScheduleId,
};
use hragents_core::money::Money;
use hragents_core::people::{
    Contract, ContractKind, ContractStatus, Document, DocumentOwnerType, DocumentStatus,
    OnboardingPlan,
};
use hragents_core::time::{BusinessDate, UtcInstant};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Result of `export_candidate_packet`: a .zip folder (full candidate data)
/// encoded for transport to the desktop UI.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CandidatePacketExport {
    pub filename: String,
    pub base64: String,
    pub file_count: usize,
}

fn sanitize_packet_filename(filename: &str) -> String {
    let base = filename
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(filename)
        .trim();
    let cleaned: String = base
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-').to_owned();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "document".to_owned()
    } else {
        cleaned.chars().take(100).collect()
    }
}

fn slugify_packet_name(full_name: &str, fallback_id: &str) -> String {
    let slug: String = full_name
        .to_lowercase()
        .chars()
        .map(|ch| if ch.is_alphanumeric() { ch } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug: String = slug.chars().take(48).collect();
    let slug = slug.trim_matches('-').to_owned();
    if slug.is_empty() {
        fallback_id.chars().take(8).collect()
    } else {
        slug
    }
}

/// Write shape for `save_message_template` (desktop command + agent).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SaveMessageTemplateInput {
    #[serde(default)]
    pub id: Option<MessageTemplateId>,
    pub name: String,
    pub kind: String,
    pub channel: String,
    pub subject: Option<String>,
    pub body: String,
}

impl AppService {
    // ------------------------------------------------------------------
    // Scheduling
    // ------------------------------------------------------------------

    pub fn propose_schedule(
        &mut self,
        application_id: ApplicationId,
        slots: Vec<InterviewSlot>,
    ) -> AppResult<ScheduleProposal> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let application = self.store().application(application_id)?;
        if !self
            .store()
            .candidate(application.candidate_id)?
            .consent
            .permits_processing()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; scheduling is blocked",
            )));
        }
        let proposal = ScheduleProposal::propose(application_id, slots, now)?;
        let subject_id = proposal.id.to_string();
        let slots_len = proposal.slots.len();
        self.transact_audit(
            "schedule.proposed",
            "schedule_proposal",
            &subject_id,
            serde_json::json!({
                "application_id": application_id.to_string(),
                "slots": slots_len,
            }),
            now,
            |tx| {
                tx.save_schedule_proposal(&proposal)?;
                Ok(proposal.clone())
            },
        )
    }

    fn schedule_proposal(&self, id: ScheduleId) -> AppResult<ScheduleProposal> {
        self.store()
            .list_schedule_proposals(None)?
            .into_iter()
            .find(|proposal| proposal.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "schedule_proposal",
                    id: id.to_string(),
                })
            })
    }

    pub fn confirm_schedule(
        &mut self,
        id: ScheduleId,
        index: usize,
    ) -> AppResult<ScheduleProposal> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut proposal = self.schedule_proposal(id)?;
        let application = self.store().application(proposal.application_id)?;
        if !self
            .store()
            .candidate(application.candidate_id)?
            .consent
            .permits_processing()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; confirming a schedule is blocked",
            )));
        }
        proposal.confirm(index, now)?;
        let subject_id = proposal.id.to_string();
        self.transact_audit(
            "schedule.confirmed",
            "schedule_proposal",
            &subject_id,
            serde_json::json!({"slot_index": index}),
            now,
            |tx| {
                tx.save_schedule_proposal(&proposal)?;
                Ok(proposal.clone())
            },
        )
    }

    pub fn decline_schedule(
        &mut self,
        id: ScheduleId,
        reason: &str,
    ) -> AppResult<ScheduleProposal> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut proposal = self.schedule_proposal(id)?;
        proposal.decline(reason, now)?;
        let subject_id = proposal.id.to_string();
        self.transact_audit(
            "schedule.declined",
            "schedule_proposal",
            &subject_id,
            serde_json::json!({"reason": reason}),
            now,
            |tx| {
                tx.save_schedule_proposal(&proposal)?;
                Ok(proposal.clone())
            },
        )
    }

    pub fn list_schedule_proposals(
        &self,
        application_id: Option<ApplicationId>,
    ) -> AppResult<Vec<ScheduleProposal>> {
        self.require_session_pub()?;
        Ok(self.store().list_schedule_proposals(application_id)?)
    }

    // ------------------------------------------------------------------
    // Offers
    // ------------------------------------------------------------------

    pub fn create_offer(
        &mut self,
        application_id: ApplicationId,
        position_title: &str,
        salary_sen: Option<i64>,
        start_date: Option<BusinessDate>,
        expires_on: Option<BusinessDate>,
    ) -> AppResult<Offer> {
        self.create_offer_with_note(
            application_id,
            position_title,
            salary_sen,
            start_date,
            expires_on,
            None,
        )
    }

    pub fn create_offer_with_note(
        &mut self,
        application_id: ApplicationId,
        position_title: &str,
        salary_sen: Option<i64>,
        start_date: Option<BusinessDate>,
        expires_on: Option<BusinessDate>,
        note: Option<String>,
    ) -> AppResult<Offer> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let application = self.store().application(application_id)?;
        if application.stage != hragents_core::hiring::ApplicationStage::Offer {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_STAGE",
                "move the application to the offer stage before drafting an offer",
            )));
        }
        let job = self.store().job(application.job_id)?;
        if job.status != hragents_core::hiring::JobStatus::Open {
            return Err(AppError::Domain(DomainError::conflict(
                "E_JOB_CLOSED",
                "the job for this application is not open; reopen the job before offering",
            )));
        }
        if self
            .store()
            .list_offers(Some(application_id))?
            .iter()
            .any(|existing| {
                matches!(
                    existing.status,
                    hragents_core::hiring_comms::OfferStatus::Draft
                        | hragents_core::hiring_comms::OfferStatus::Approved
                        | hragents_core::hiring_comms::OfferStatus::Sent
                )
            })
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_STATE",
                "this application already has an active draft/approved/sent offer; continue or decline that offer first",
            )));
        }
        if !self
            .store()
            .candidate(application.candidate_id)?
            .consent
            .permits_processing()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; offers are blocked",
            )));
        }
        // D4E gate: a passing final review (documents verified, evaluation
        // reviewed, user approved) is required before drafting an offer.
        let final_review_passed = self
            .store()
            .assessments_for_application(application_id)?
            .into_iter()
            .find(|item| item.kind == AssessmentKind::FinalReview)
            .and_then(|item| item.passed_standard)
            .unwrap_or(false);
        if !final_review_passed {
            return Err(AppError::Domain(DomainError::conflict(
                "E_FINAL_REVIEW",
                "record a passing D4E final review (documents verified, evaluation reviewed, user approved) before drafting an offer",
            )));
        }
        let mut offer = Offer::draft(
            application_id,
            position_title,
            salary_sen.map(Money::from_sen),
            start_date,
            expires_on,
            note,
            now,
        )?;
        offer.created_by = Some(self.require_hr_active_pub()?.operator_id);
        let subject_id = offer.id.to_string();
        let title = offer.position_title.clone();
        let has_note = offer.note.is_some();
        self.transact_audit(
            "offer.created",
            "offer",
            &subject_id,
            serde_json::json!({
                "application_id": application_id.to_string(),
                "position": title,
                "has_note": has_note,
            }),
            now,
            |tx| {
                tx.save_offer(&offer)?;
                Ok(offer.clone())
            },
        )
    }

    fn offer(&self, id: OfferId) -> AppResult<Offer> {
        self.store()
            .list_offers(None)?
            .into_iter()
            .find(|offer| offer.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "offer",
                    id: id.to_string(),
                })
            })
    }

    /// Offer approval is a named-human gate: fresh re-auth required.
    pub fn approve_offer(&mut self, id: OfferId) -> AppResult<Offer> {
        let now = UtcInstant::now();
        let approver_id = self.require_hr_reauth_pub()?.operator_id;
        let mut offer = self.offer(id)?;
        // Separation of duties (mirrors decide_approval/decide_leave):
        // the operator who drafted the offer may not approve it while a
        // second active operator account exists. Single-operator installs
        // stay usable (the reauth + audit receipt still name the actor).
        if offer.created_by == Some(approver_id) && self.another_hr_operator_exists(approver_id)? {
            return Err(AppError::Domain(DomainError::conflict(
                "E_SELF_APPROVAL",
                "the operator who drafted this offer cannot approve it while another operator account exists; sign in as a second operator to approve",
            )));
        }
        // Consent withdrawn after drafting must stop approval too:
        // `send_offer` already refuses, and approval must not be the
        // ungated step in between.
        let application = self.store().application(offer.application_id)?;
        if application.stage != hragents_core::hiring::ApplicationStage::Offer {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_STAGE",
                "the application is no longer in the offer stage",
            )));
        }
        if self.store().job(application.job_id)?.status != hragents_core::hiring::JobStatus::Open {
            return Err(AppError::Domain(DomainError::conflict(
                "E_JOB_CLOSED",
                "the job for this offer is not open; reopen the job before approving",
            )));
        }
        if !self
            .store()
            .candidate(application.candidate_id)?
            .consent
            .permits_processing()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; approving an offer is blocked",
            )));
        }
        // Rehydrate the human-readable terms lost to the slim offers table.
        offer.approve()?;
        let subject_id = offer.id.to_string();
        self.transact_audit(
            "offer.approved",
            "offer",
            &subject_id,
            serde_json::json!({"reauth": true}),
            now,
            |tx| {
                tx.save_offer(&offer)?;
                Ok(offer.clone())
            },
        )
    }

    pub fn send_offer(&mut self, id: OfferId) -> AppResult<Offer> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut offer = self.offer(id)?;
        let application = self.store().application(offer.application_id)?;
        if application.stage != hragents_core::hiring::ApplicationStage::Offer {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_STAGE",
                "the application is no longer in the offer stage",
            )));
        }
        if self.store().job(application.job_id)?.status != hragents_core::hiring::JobStatus::Open {
            return Err(AppError::Domain(DomainError::conflict(
                "E_JOB_CLOSED",
                "the job for this offer is not open; reopen the job before sending",
            )));
        }
        if !self
            .store()
            .candidate(application.candidate_id)?
            .consent
            .permits_processing()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; sending an offer is blocked",
            )));
        }
        if offer
            .expires_on
            .is_some_and(|expires| expires < BusinessDate::today())
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_EXPIRED",
                "this offer's expiry date has passed; create a new offer instead of sending a stale one",
            )));
        }
        offer.send()?;
        let subject_id = offer.id.to_string();
        let sent = self.transact_audit(
            "offer.sent",
            "offer",
            &subject_id,
            serde_json::json!({}),
            now,
            |tx| {
                tx.save_offer(&offer)?;
                Ok(offer.clone())
            },
        )?;
        let application = self.store().application(offer.application_id)?;
        if let Ok(candidate) = self.store().candidate(application.candidate_id)
            && candidate.consent.permits_processing()
        {
            let expiry = offer
                .expires_on
                .map(|date| format!(" Berlaku sampai {date}."))
                .unwrap_or_default();
            let body = format!(
                "Halo {}, kami dengan senang hati menawarkan posisi {} kepada Anda.{} Silakan hubungi HR untuk informasi lebih lanjut dan proses selanjutnya.",
                candidate.full_name, offer.position_title, expiry
            );
            self.queue_automated_email(
                "offer.sent",
                candidate.email.clone(),
                &format!("Tawaran kerja: {}", offer.position_title),
                &body,
            );
            self.queue_automated_messaging(
                "whatsapp",
                candidate.phone.as_deref(),
                &body,
                Some(candidate.id),
                Some(application.id),
                None,
            );
        }
        Ok(sent)
    }

    /// Render and store the offer letter as an encrypted candidate document.
    /// Draft offers cannot produce a letter; approval is the named gate.
    pub fn generate_offer_letter(&mut self, id: OfferId) -> AppResult<Document> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut offer = self.offer(id)?;
        let application = self.store().application(offer.application_id)?;
        let candidate = self.store().candidate(application.candidate_id)?;
        // Consent first: withdrawn consent blocks letter work outright,
        // whatever the offer state.
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; generating an offer letter is blocked",
            )));
        }
        if offer.status != hragents_core::hiring_comms::OfferStatus::Approved {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_LETTER_STATE",
                "the offer letter can only be generated while the offer is approved (before it is sent)",
            )));
        }
        let company = self
            .company_profile()
            .map(|profile| profile.legal_name)
            .unwrap_or_else(|_| "Company".to_owned());
        let bytes = super::offer_letter::render(
            &company,
            &candidate.full_name,
            &offer.position_title,
            offer.salary_sen.map(|salary| salary.sen()),
            offer.start_date.map(|date| date.to_string()).as_deref(),
            offer.expires_on.map(|date| date.to_string()).as_deref(),
            offer.note.as_deref(),
        )
        .map_err(AppError::Export)?;
        let document = self.upload_document(
            DocumentOwnerType::Candidate,
            &candidate.id.to_string(),
            &format!(
                "offer-{}.pdf",
                offer.id.to_string().chars().take(8).collect::<String>()
            ),
            "application/pdf",
            bytes,
        )?;
        offer.letter_document_id = Some(document.id);
        let subject_id = offer.id.to_string();
        let document_id = document.id.to_string();
        self.transact_audit(
            "offer.letter_generated",
            "offer",
            &subject_id,
            serde_json::json!({"document_id": document_id}),
            now,
            |tx| {
                tx.save_offer(&offer)?;
                Ok(())
            },
        )?;
        Ok(document)
    }

    /// Record the candidate's typed acceptance against the stored letter hash.
    /// This is a local attestation, not a qualified e-signature.
    pub fn sign_and_accept_offer(
        &mut self,
        id: OfferId,
        signer_name: &str,
        consent: bool,
    ) -> AppResult<Offer> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        if !consent {
            return Err(AppError::Domain(DomainError::validation(
                "E_SIGNATURE_CONSENT",
                "the candidate must confirm that they accept the offer",
            )));
        }
        let actor = self.require_hr_active_pub()?.actor();
        let mut offer = self.offer(id)?;
        if offer.status != hragents_core::hiring_comms::OfferStatus::Sent {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_STATE",
                "only a sent offer can be signed and accepted",
            )));
        }
        let mut application = self.store().application(offer.application_id)?;
        if offer
            .expires_on
            .is_some_and(|expires| expires < BusinessDate::today())
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_EXPIRED",
                "this offer expired before it was signed; issue a new offer",
            )));
        }
        // Never resurrect a decided application: signing requires the
        // offer stage, exactly like the (retired) unsigned path checked.
        if application.stage != hragents_core::hiring::ApplicationStage::Offer {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_STAGE",
                "only an application in the offer stage can sign and accept an offer",
            )));
        }
        let candidate = self.store().candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; accepting an offer is blocked",
            )));
        }
        let normalize = |value: &str| {
            value
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        if normalize(signer_name) != normalize(&candidate.full_name) {
            return Err(AppError::Domain(DomainError::validation(
                "E_SIGNATURE_NAME",
                "the typed name must match the candidate's full name exactly",
            )));
        }
        let document_id = offer.letter_document_id.ok_or_else(|| {
            AppError::Domain(DomainError::conflict(
                "E_OFFER_LETTER_MISSING",
                "generate the offer letter before recording acceptance",
            ))
        })?;
        let (_, bytes) = self.read_document(document_id)?;
        let hash = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        offer.signature_name = Some(signer_name.trim().to_owned());
        offer.signature_hash = Some(hash.clone());
        offer.signed_at = Some(now);
        offer.accept(now)?;
        application.stage = hragents_core::hiring::ApplicationStage::Hired;
        application.updated_at = now;
        let mut job = self.store().job(application.job_id)?;
        let openings_before = job.openings;
        if job.openings > 0 {
            job.openings -= 1;
            if job.openings == 0 {
                job.status = hragents_core::hiring::JobStatus::Closed;
            }
        }
        let openings_remaining = job.openings;
        let job_closed = job.status == hragents_core::hiring::JobStatus::Closed;
        let job_for_tx = job.clone();
        let subject_id = offer.id.to_string();
        let application_id = offer.application_id.to_string();
        self.store_mut().transact(|tx| {
            tx.save_offer(&offer)?;
            tx.save_application(&application)?;
            if openings_before != openings_remaining || job_closed {
                tx.save_job(&job_for_tx)?;
            }
            tx.append_audit(
                &actor,
                "offer.signed_accepted",
                "offer",
                &subject_id,
                serde_json::json!({
                    "application_id": application_id,
                    "document_id": document_id.to_string(),
                    "signature_hash": hash,
                    "method": "local_typed_attestation",
                    "job_openings_remaining": openings_remaining,
                    "job_closed": job_closed,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(offer)
    }

    /// Turn an accepted offer into a People record and an onboarding plan.
    /// Idempotent on the derived employee number: re-running returns the same
    /// record instead of creating a duplicate.
    pub fn onboard_accepted_offer(
        &mut self,
        id: OfferId,
    ) -> AppResult<hragents_core::people::Employee> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let offer = self.offer(id)?;
        if offer.status != hragents_core::hiring_comms::OfferStatus::Accepted {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_NOT_ACCEPTED",
                "only an accepted offer can create an employee record",
            )));
        }
        let application = self.store().application(offer.application_id)?;
        let candidate = self.store().candidate(application.candidate_id)?;
        // Withdrawn consent stops candidate processing immediately,
        // including converting an accepted offer into a people record.
        // (Re-running after a *successful* onboarding is unaffected in
        // substance: the employee record already exists and this call
        // then fails loudly instead of silently returning it.)
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; onboarding from an offer is blocked",
            )));
        }
        let job = self.store().job(application.job_id)?;
        // 12 hex chars (48 bits): the old 6-char derivation collided
        // with near-even odds by ~5,000 hires.
        let employee_no = format!(
            "E-{}",
            application
                .id
                .to_string()
                .replace('-', "")
                .chars()
                .take(12)
                .collect::<String>()
                .to_uppercase()
        );
        // The offer's position title wins over the job requisition title
        // (they differ when HR negotiated a variant role at offer time).
        let job_title = if offer.position_title.trim().is_empty() {
            job.title.clone()
        } else {
            offer.position_title.clone()
        };
        if let Some(existing) = self.store().employee_by_no(&employee_no)? {
            // Idempotent re-run returns the same person — proven by
            // identity, not by number alone. A stranger holding the
            // number (manual entry or a true collision) must never be
            // silently substituted for this candidate.
            let same_identity = existing
                .full_name
                .trim()
                .eq_ignore_ascii_case(candidate.full_name.trim())
                && match (&existing.email, &candidate.email) {
                    (Some(a), Some(b)) => a.trim().eq_ignore_ascii_case(b.trim()),
                    (None, None) => {
                        existing.job_title == job_title
                            && match offer.start_date {
                                Some(start) => existing.hire_date == start,
                                None => existing.email.is_none(),
                            }
                    }
                    _ => false,
                };
            if same_identity {
                return Ok(existing);
            }
            return Err(AppError::Domain(DomainError::conflict(
                "E_EMPLOYEE_NO_COLLISION",
                format!(
                    "employee number {employee_no} already belongs to a different person; rename that record in People before onboarding this candidate"
                ),
            )));
        }
        let hire_date = offer.start_date.unwrap_or_else(BusinessDate::today);
        let mut employee = hragents_core::people::Employee::new(
            employee_no.clone(),
            candidate.full_name.clone(),
            job_title.clone(),
            job.org_unit.clone(),
            hire_date,
            now,
        );
        employee.email = candidate.email.clone();
        employee.phone = candidate.phone.clone();
        let plan = OnboardingPlan::start(
            employee.id,
            "Hired from offer",
            super::default_onboarding_steps("Standard onboarding"),
            now,
        )?;
        let operator_name = self.require_hr_active_pub()?.operator_name.clone();
        let actor = self.require_hr_active_pub()?.actor();
        let compensation = offer
            .salary_sen
            .map(|salary| {
                Compensation::new(
                    employee.id,
                    hire_date,
                    salary,
                    Money::ZERO,
                    Money::ZERO,
                    operator_name.clone(),
                    now,
                )
            })
            .transpose()?;
        // The job's employment type carries into the contract: an intern
        // or fixed-term hire must not silently become a permanent,
        // open-ended employee. HR sets the fixed-term end date in People.
        let contract_kind = match job.employment_type.trim().to_lowercase().as_str() {
            "internship" | "intern" => ContractKind::Intern,
            "contract" | "fixed_term" | "fixed-term" => ContractKind::FixedTerm,
            _ => ContractKind::Permanent,
        };
        let contract = Contract {
            id: ContractId::new(),
            employee_id: employee.id,
            kind: contract_kind,
            start_date: hire_date,
            end_date: None,
            status: ContractStatus::Active,
            document_id: None,
            created_at: now,
        };
        let employee_subject = employee.id.to_string();
        let plan_id = plan.id.to_string();
        let offer_id = offer.id.to_string();
        let application_id = application.id.to_string();
        let employee_no_for_audit = employee_no.clone();
        let compensation_id = compensation.as_ref().map(|value| value.id.to_string());
        let contract_id = contract.id.to_string();
        self.store_mut().transact(|tx| {
            tx.save_employee(&employee)?;
            tx.save_onboarding_plan(&plan)?;
            if let Some(compensation) = &compensation {
                tx.save_compensation(compensation)?;
            }
            tx.save_contract(&contract)?;
            tx.append_audit(
                &actor,
                "offer.onboarded",
                "employee",
                &employee_subject,
                serde_json::json!({
                    "offer_id": offer_id,
                    "application_id": application_id,
                    "employee_no": employee_no_for_audit,
                    "onboarding_plan_id": plan_id,
                    "compensation_id": compensation_id,
                    "contract_id": contract_id,
                    "contract_kind": format!("{:?}", contract.kind).to_lowercase(),
                    "job_title": job_title,
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(employee)
    }

    pub fn decline_offer(&mut self, id: OfferId, reason: &str) -> AppResult<Offer> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut offer = self.offer(id)?;
        offer.decline(reason, now)?;
        let subject_id = offer.id.to_string();
        self.transact_audit(
            "offer.declined",
            "offer",
            &subject_id,
            serde_json::json!({"reason": reason}),
            now,
            |tx| {
                tx.save_offer(&offer)?;
                Ok(offer.clone())
            },
        )
    }

    pub fn sweep_expired_offers(&mut self, today: BusinessDate) -> AppResult<usize> {
        let actor = self.actor()?;
        self.sweep_expired_offers_with_actor(today, &actor)
    }

    /// Sweep with an explicit audit actor (scheduler housekeeping passes a
    /// system actor so the receipt names the job). Gates are unchanged.
    pub fn sweep_expired_offers_with_actor(
        &mut self,
        today: BusinessDate,
        actor: &hragents_core::audit::AuditActor,
    ) -> AppResult<usize> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut expired = 0;
        for mut offer in self.store().list_offers(None)? {
            if offer.expire_if_past(today, now) {
                let subject_id = offer.id.to_string();
                self.transact_audit_as(
                    actor.clone(),
                    "offer.expired",
                    "offer",
                    &subject_id,
                    serde_json::json!({}),
                    now,
                    |tx| {
                        tx.save_offer(&offer)?;
                        Ok(())
                    },
                )?;
                expired += 1;
            }
        }
        Ok(expired)
    }

    pub fn list_offers(&self, application_id: Option<ApplicationId>) -> AppResult<Vec<Offer>> {
        self.require_session_pub()?;
        Ok(self.store().list_offers(application_id)?)
    }

    // ------------------------------------------------------------------
    // Messaging
    // ------------------------------------------------------------------

    /// An application-scoped message must belong to that candidate: a
    /// mismatched pair would file one person's communication under
    /// another's case file (and consent checks key off the pair).
    fn require_application_matches_candidate(
        &self,
        candidate_id: CandidateId,
        application_id: Option<ApplicationId>,
    ) -> AppResult<()> {
        if let Some(application_id) = application_id {
            let application = self.store().application(application_id)?;
            if application.candidate_id != candidate_id {
                return Err(AppError::Domain(DomainError::validation(
                    "E_MESSAGE_SUBJECT",
                    "the application belongs to a different candidate",
                )));
            }
        }
        Ok(())
    }

    pub fn list_message_templates(&self) -> AppResult<Vec<MessageTemplate>> {
        self.require_read()?;
        Ok(self.store().list_message_templates()?)
    }

    /// Create or update a message template. `id: None` creates; an
    /// existing id updates in place (created_at preserved).
    pub fn save_message_template(
        &mut self,
        input: SaveMessageTemplateInput,
    ) -> AppResult<MessageTemplate> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let kind = match input.kind.trim().to_lowercase().as_str() {
            "rejection" => MessageKind::Rejection,
            "offer" => MessageKind::Offer,
            "interview" => MessageKind::Interview,
            "update" => MessageKind::Update,
            _ => {
                return Err(AppError::Domain(DomainError::validation(
                    "E_TEMPLATE_KIND",
                    "template kind must be rejection, offer, interview, or update",
                )));
            }
        };
        let channel = match input.channel.trim().to_lowercase().as_str() {
            "email" => MessageChannel::Email,
            "whatsapp" => MessageChannel::Whatsapp,
            "phone" => MessageChannel::Phone,
            "note" => MessageChannel::Note,
            _ => {
                return Err(AppError::Domain(DomainError::validation(
                    "E_TEMPLATE_CHANNEL",
                    "template channel must be email, whatsapp, phone, or note",
                )));
            }
        };
        let subject = input
            .subject
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let template = match input.id {
            Some(id) => {
                let existing = self
                    .store()
                    .list_message_templates()?
                    .into_iter()
                    .find(|item| item.id == id)
                    .ok_or_else(|| {
                        AppError::Domain(DomainError::NotFound {
                            entity: "message_template",
                            id: id.to_string(),
                        })
                    })?;
                MessageTemplate {
                    id: existing.id,
                    name: input.name,
                    kind,
                    channel,
                    subject,
                    body: input.body,
                    created_at: existing.created_at,
                    updated_at: now,
                }
            }
            None => MessageTemplate::create(input.name, kind, channel, subject, input.body, now)?,
        };
        template.validate().map_err(AppError::Domain)?;
        let subject_id = template.id.to_string();
        let template_name = template.name.clone();
        let template_for_tx = template.clone();
        self.transact_audit(
            "message_template.saved",
            "message_template",
            &subject_id,
            serde_json::json!({"name": template_name}),
            now,
            |tx| {
                tx.save_message_template(&template_for_tx)?;
                Ok(template_for_tx)
            },
        )
    }

    pub fn delete_message_template(&mut self, id: MessageTemplateId) -> AppResult<()> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let subject_id = id.to_string();
        self.transact_audit(
            "message_template.deleted",
            "message_template",
            &subject_id,
            serde_json::json!({}),
            now,
            |tx| {
                if !tx.delete_message_template(id)? {
                    return Err(hragents_store::StoreError::NotFound {
                        entity: "message_template",
                        id: subject_id.clone(),
                    });
                }
                Ok(())
            },
        )
    }

    pub fn draft_message(
        &mut self,
        candidate_id: CandidateId,
        application_id: Option<ApplicationId>,
        kind: MessageKind,
        channel: MessageChannel,
        subject: Option<String>,
        body: &str,
    ) -> AppResult<CandidateMessage> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        if !self
            .store()
            .candidate(candidate_id)?
            .consent
            .permits_processing()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; messaging is blocked",
            )));
        }
        self.require_application_matches_candidate(candidate_id, application_id)?;
        let message = CandidateMessage::draft(
            candidate_id,
            application_id,
            kind,
            channel,
            subject,
            body,
            now,
        )?;
        let subject_id = message.id.to_string();
        self.transact_audit(
            "message.drafted",
            "message",
            &subject_id,
            serde_json::json!({
                "candidate_id": candidate_id.to_string(),
                "kind": format!("{kind:?}"),
                "channel": format!("{channel:?}"),
            }),
            now,
            |tx| {
                tx.save_message(&message)?;
                Ok(message.clone())
            },
        )
    }

    fn message(&self, id: MessageId) -> AppResult<CandidateMessage> {
        self.store()
            .list_messages(None)?
            .into_iter()
            .find(|message| message.id == id)
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "message",
                    id: id.to_string(),
                })
            })
    }

    /// Queueing is the human gate: the operator saw the exact preview and
    /// approved this body. Requires a fresh re-auth like every consequential
    /// candidate-facing act.
    pub fn queue_message(&mut self, id: MessageId) -> AppResult<CandidateMessage> {
        let now = UtcInstant::now();
        self.require_hr_reauth_pub()?;
        let mut message = self.message(id)?;
        if !self
            .store()
            .candidate(message.candidate_id)?
            .consent
            .permits_processing()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; queueing a message is blocked",
            )));
        }
        message.queue()?;
        let subject_id = message.id.to_string();
        let body_hash = hragents_core::audit::hex_sha256(message.body.as_bytes());
        self.transact_audit(
            "message.queued",
            "message",
            &subject_id,
            serde_json::json!({"body_sha256": body_hash, "reauth": true}),
            now,
            |tx| {
                tx.save_message(&message)?;
                Ok(message.clone())
            },
        )
    }

    pub fn mark_message_sent(&mut self, id: MessageId) -> AppResult<CandidateMessage> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut message = self.message(id)?;
        let candidate = self.store().candidate(message.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; sending this message is blocked",
            )));
        }
        message.mark_sent(now)?;
        let subject_id = message.id.to_string();
        let payload = serde_json::json!({
            "channel": format!("{:?}", message.channel),
            "candidate_id": message.candidate_id.to_string(),
        });
        self.transact_audit("message.sent", "message", &subject_id, payload, now, |tx| {
            tx.save_message(&message)?;
            Ok(message.clone())
        })
    }

    pub fn cancel_message(&mut self, id: MessageId, reason: &str) -> AppResult<CandidateMessage> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut message = self.message(id)?;
        message.cancel(reason)?;
        let subject_id = message.id.to_string();
        self.transact_audit(
            "message.cancelled",
            "message",
            &subject_id,
            serde_json::json!({"reason": reason}),
            now,
            |tx| {
                tx.save_message(&message)?;
                Ok(message.clone())
            },
        )
    }

    pub fn record_inbound_reply(
        &mut self,
        candidate_id: CandidateId,
        application_id: Option<ApplicationId>,
        body: &str,
    ) -> AppResult<CandidateMessage> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        if !self
            .store()
            .candidate(candidate_id)?
            .consent
            .permits_processing()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; recording a reply is blocked",
            )));
        }
        self.require_application_matches_candidate(candidate_id, application_id)?;
        let message = CandidateMessage::inbound(candidate_id, application_id, body, now)?;
        let subject_id = message.id.to_string();
        self.transact_audit(
            "message.reply_recorded",
            "message",
            &subject_id,
            serde_json::json!({"candidate_id": candidate_id.to_string()}),
            now,
            |tx| {
                tx.save_message(&message)?;
                Ok(message.clone())
            },
        )
    }

    pub fn list_messages(
        &self,
        application_id: Option<ApplicationId>,
    ) -> AppResult<Vec<CandidateMessage>> {
        self.require_session_pub()?;
        Ok(self.store().list_messages(application_id)?)
    }

    // ------------------------------------------------------------------
    // Feedback
    // ------------------------------------------------------------------

    pub fn generate_feedback(
        &mut self,
        application_id: ApplicationId,
    ) -> AppResult<FeedbackReport> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let application = self.store().application(application_id)?;
        let candidate = self.store().candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; generating candidate feedback is blocked",
            )));
        }
        let job = self.store().job(application.job_id)?;
        let evaluation = self
            .store()
            .evaluation_for(application_id)?
            .ok_or_else(|| {
                AppError::Domain(DomainError::NotFound {
                    entity: "evaluation",
                    id: application_id.to_string(),
                })
            })?;
        let report = FeedbackReport::from_evaluation(
            application_id,
            candidate.full_name,
            job.title,
            &evaluation,
            now,
        )?;
        let subject_id = report.id.to_string();
        self.transact_audit(
            "feedback.generated",
            "feedback",
            &subject_id,
            serde_json::json!({"application_id": application_id.to_string()}),
            now,
            |tx| {
                tx.save_feedback(&report)?;
                Ok(report.clone())
            },
        )
    }

    /// Provider-backed extraction for an operator-configured model.
    /// The provider selects verbatim evidence only; deterministic code turns
    /// validated evidence into the score (one quote = 60%, each additional
    /// distinct quote = +20%, capped at 100%). Used only when the operator
    /// configured a provider; otherwise the offline path is the default. The
    /// provider key is read from the environment at call time and never stored.
    pub fn extract_with_provider(
        &mut self,
        application_id: ApplicationId,
        document_text: &str,
        rubric: Rubric,
    ) -> AppResult<EvaluationView> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        if document_text.trim().is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_EMPTY",
                "document text is empty",
            )));
        }
        if document_text.len() > 20_000 {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_TOO_LARGE",
                "provider extraction is limited to 20,000 characters per run",
            )));
        }
        let application = self.store().application(application_id)?;
        let rubric = self.frozen_rubric_for(&application, &rubric)?;
        let mut candidate = self.store().candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; extraction and scoring are blocked",
            )));
        }
        let provider = self.stored_provider_config()?.ok_or_else(|| {
            AppError::Domain(DomainError::validation(
                "E_PROVIDER_NOT_CONFIGURED",
                "configure a provider before using live extraction",
            ))
        })?;
        let provider_name = provider.provider.clone();
        let model_name = provider.model.clone();
        let client = self
            .provider_client(&provider)
            .map_err(|error| AppError::Agent(error.to_string()))?;
        // The provider may select evidence, but its source must be a stored,
        // encrypted document. Persist pasted text first so every quote is
        // auditable and erasable with the candidate.
        let (document, path) =
            self.create_pasted_document(candidate.id, document_text, "pasted-cv.txt")?;
        let document_id = document.id;
        candidate.document_ids.push(document.id);
        self.ensure_daily_provider_budget()?;
        let extractor = ProviderExtractor::new(client);
        let extracted = match extractor.extract_structured(
            document_text,
            Some(document_id),
            &rubric.dimensions,
        ) {
            Ok(extracted) => extracted,
            Err(error) => {
                // Spend already happened: receipt it before failing.
                let usage = extractor.total_usage();
                self.record_provider_usage(
                    usage,
                    &provider_name,
                    &model_name,
                    "cv_extraction",
                    &application.id.to_string(),
                );
                let _ = std::fs::remove_file(&path);
                return Err(AppError::Agent(error.to_string()));
            }
        };
        let extraction_usage = extractor.total_usage();
        let evaluation = Evaluation::from_runs(
            application.id,
            &rubric,
            &extracted.runs,
            extracted.evidence,
            now,
        )?;
        let policy = evaluate_policy(candidate.consent, Some(&evaluation), &rubric);
        let actor = self.require_hr_active_pub()?.actor();
        let candidate_for_save = candidate.clone();
        let stored_path = path.display().to_string();
        let result = self.store_mut().transact(|tx| {
            tx.save_document(&document, &stored_path)?;
            tx.save_candidate(&candidate_for_save)?;
            tx.save_evaluation(&evaluation)?;
            tx.append_audit(
                &actor,
                "candidate.extracted",
                "application",
                &application.id.to_string(),
                serde_json::json!({
                    "candidate_id": candidate.id.to_string(),
                    "document_id": document_id.to_string(),
                    "runs": evaluation.runs,
                    "overall_bp": evaluation.overall_bp,
                    "sigma_bp": evaluation.sigma_bp,
                    "evidence": evaluation.evidence.len(),
                    "extractor": format!("provider:{provider_name}"),
                    "model": model_name,
                }),
                now,
            )?;
            tx.append_audit(
                &actor,
                "candidate.evaluated",
                "application",
                &application.id.to_string(),
                serde_json::json!({
                    "overall_bp": evaluation.overall_bp,
                    "sigma_bp": evaluation.sigma_bp,
                    "policy": format!("{policy:?}"),
                }),
                now,
            )?;
            Ok(())
        });
        if let Err(error) = result {
            let _ = std::fs::remove_file(&path);
            return Err(error.into());
        }
        self.record_provider_usage(
            extraction_usage,
            &provider_name,
            &model_name,
            "cv_extraction",
            &application.id.to_string(),
        );
        Ok(EvaluationView {
            evaluation,
            policy,
            candidate_name: candidate.full_name,
        })
    }

    pub fn feedback_for(&self, application_id: ApplicationId) -> AppResult<Option<FeedbackReport>> {
        self.require_session_pub()?;
        Ok(self.store().feedback_for(application_id)?)
    }

    // ------------------------------------------------------------------
    // File extraction
    // ------------------------------------------------------------------

    /// Extract text from an uploaded document (PDF/DOCX/TXT) and score it.
    /// The bytes on disk are the auditable source; the extractor produces
    /// evidence and scores, never decisions.
    pub fn extract_and_evaluate(
        &mut self,
        application_id: ApplicationId,
        document_id: DocumentId,
        rubric: Rubric,
    ) -> AppResult<EvaluationView> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let application = self.store().application(application_id)?;
        let candidate = self.store().candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; extraction and scoring are blocked",
            )));
        }
        let document = self.store().document(document_id)?;
        let path = self.store().document_path(document_id)?;
        if document.owner_type != hragents_core::people::DocumentOwnerType::Candidate
            || document.owner_id != candidate.id.to_string()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_DOCUMENT_OWNER",
                "this document does not belong to the candidate",
            )));
        }
        let rubric = self.frozen_rubric_for(&application, &rubric)?;
        let bytes = self.verified_document_bytes(&document, &path)?;
        let text = documents_text::extract_text(&document.filename, &bytes)
            .map_err(|error| AppError::Agent(error.to_string()))?;
        let request = ExtractionRequest {
            document_text: text,
            document_id: Some(document_id),
            dimensions: rubric.dimensions.clone(),
        };
        let extracted = KeywordExtractor::new()
            .extract(&request)
            .map_err(|error| AppError::Agent(error.to_string()))?;
        let evaluation = Evaluation::from_runs(
            application.id,
            &rubric,
            &extracted.runs,
            extracted.evidence,
            now,
        )?;
        let policy = evaluate_policy(candidate.consent, Some(&evaluation), &rubric);
        let actor = self.require_hr_active_pub()?.actor();
        self.store_mut().transact(|tx| {
            tx.save_evaluation(&evaluation)?;
            tx.append_audit(
                &actor,
                "candidate.extracted",
                "application",
                &application.id.to_string(),
                serde_json::json!({
                    "candidate_id": candidate.id.to_string(),
                    "document_id": document_id.to_string(),
                    "parser": document.filename.rsplit('.').next().unwrap_or(""),
                    "runs": evaluation.runs,
                    "overall_bp": evaluation.overall_bp,
                    "sigma_bp": evaluation.sigma_bp,
                    "evidence": evaluation.evidence.len(),
                    "extractor": "keyword-offline-v1",
                }),
                now,
            )?;
            tx.append_audit(
                &actor,
                "candidate.evaluated",
                "application",
                &application.id.to_string(),
                serde_json::json!({
                    "overall_bp": evaluation.overall_bp,
                    "sigma_bp": evaluation.sigma_bp,
                    "policy": format!("{policy:?}"),
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(EvaluationView {
            evaluation,
            policy,
            candidate_name: candidate.full_name,
        })
    }
}

// ----------------------------------------------------------------------
// Picture-workflow expansion (FPPK → FAD/DCK → psikotes → DAA/D4E →
// talent pool → recommendation). Deterministic core functions decide;
// every consequential transition is named, reauthenticated where the
// existing hiring gates require it, and audited.
// ----------------------------------------------------------------------

/// FPPK create shape (desktop requisition form).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JobRequisitionInput {
    pub title: String,
    pub org_unit: String,
    pub location: String,
    pub employment_type: String,
    pub openings: u16,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub requisition_no: Option<String>,
    #[serde(default)]
    pub requested_by: Option<String>,
    #[serde(default)]
    pub justification: Option<String>,
    #[serde(default)]
    pub posting_channels: Vec<String>,
    #[serde(default)]
    pub fad_required_majors: Vec<String>,
    #[serde(default)]
    pub fad_min_gpa_centi: Option<i64>,
    #[serde(default)]
    pub fad_min_experience_months: Option<i64>,
    #[serde(default)]
    pub fad_min_accreditation: Option<String>,
    /// Last day the posting may be syndicated to job boards (schema v31).
    #[serde(default)]
    pub expires_on: Option<BusinessDate>,
}

/// Record-assessment shape (psikotes result or final review).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RecordAssessmentInput {
    pub application_id: ApplicationId,
    pub kind: String,
    pub source: String,
    #[serde(default)]
    pub external_ref: Option<String>,
    #[serde(default)]
    pub dominant_bucket: Option<String>,
    #[serde(default)]
    pub aptitude_bp: Option<i64>,
    #[serde(default)]
    pub passed_standard: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Certified psych-test provider result import shape (webhook evidence).
///
/// Canonical signed payload (HMAC-SHA256, see `import_psych_provider_result`):
/// exactly these lines joined by `\n` with no trailing newline, where scale
/// entries are sorted by key ascending (byte order) and each value is
/// formatted with fixed four decimal places (`{:.4}`, `-0.0` normalised to
/// `0.0`):
///
/// ```text
/// psych-provider-result/v1
/// provider_id=<trimmed provider_id>
/// provider_result_id=<trimmed provider_result_id>
/// application_id=<application UUID>
/// aptitude_bp=<decimal integer, or empty when None>
/// provider_band=<verbatim provider_band>
/// scales=<key>=<value.4dp>[,<key>=<value.4dp>...]   (empty when no scales)
/// ```
///
/// Provider ids and scale keys are restricted to `[A-Za-z0-9._-]` and the
/// band may not contain `|` or newlines, so no field can forge a separator
/// and collide with a different payload. The cutoffs below are NOT part of
/// the signed payload: they are HR-configured values the trusted caller
/// (webhook handler) injects from operator settings — a provider-supplied
/// JSON body must never be deserialised into them unchecked. Provider
/// evidence only: `passed_standard` is derived deterministically in code
/// from those cutoffs, never from a provider-sent pass/fail boolean (any
/// such field rejects the payload). Scale scores are finite values in
/// `0.0..=100.0` (percentile-style scores), at most 24 entries, keys at
/// most 40 characters.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PsychProviderResultInput {
    pub provider_id: String,
    pub provider_result_id: String,
    pub application_id: ApplicationId,
    #[serde(default)]
    pub scales: BTreeMap<String, f64>,
    #[serde(default)]
    pub aptitude_bp: Option<i64>,
    pub provider_band: String,
    #[serde(default)]
    pub dominant_bucket: Option<String>,
    /// HR-configured minimum aptitude (bp 0..=10000); trusted caller only.
    #[serde(default)]
    pub min_aptitude_bp: Option<i64>,
    /// HR-configured required per-scale minimums (same scale range/bounds
    /// as `scales`); trusted caller only.
    #[serde(default)]
    pub required_scale_minimums: BTreeMap<String, f64>,
    /// Trap for a provider-sent verdict: `Some(_)`, under this name or the
    /// aliases `passed`, `passed_standard`, `pass_fail`,
    /// `result_passed`, rejects the whole payload.
    #[serde(
        default,
        alias = "passed",
        alias = "passed_standard",
        alias = "pass_fail",
        alias = "result_passed"
    )]
    pub provider_passed: Option<bool>,
}

/// D4E final-review checklist shape.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FinalReviewInput {
    pub application_id: ApplicationId,
    pub documents_verified: bool,
    pub evaluation_reviewed: bool,
    pub user_approved: bool,
    #[serde(default)]
    pub note: Option<String>,
}

/// Deterministic 3-point recommendation view (computed, never stored
/// as a model verdict).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RecommendationView {
    pub band: hragents_core::hiring::RecommendationBand,
    pub combined_bp: Option<i64>,
    pub reasons: Vec<String>,
    pub fad_eligible: bool,
    pub assessment_blocked: bool,
    pub evaluation_bp: Option<i64>,
    pub interview_weighted_centi: Option<i64>,
}

/// One application from the test career web export.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WebPsikotesInput {
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub dominant_bucket: Option<String>,
    #[serde(default)]
    pub aptitude_bp: Option<i64>,
    #[serde(default)]
    pub passed_standard: Option<bool>,
    #[serde(default)]
    pub external_ref: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WebApplicationInput {
    #[serde(default)]
    pub external_id: String,
    /// UUID string when the job came from a desktop career export;
    /// placeholder ids (e.g. seed "job-seed-001") fall back to title.
    #[serde(default)]
    pub job_id: Option<String>,
    #[serde(default)]
    pub job_title: Option<String>,
    #[serde(default)]
    pub full_name: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub major: Option<String>,
    #[serde(default)]
    pub university: Option<String>,
    #[serde(default)]
    pub accreditation: Option<String>,
    #[serde(default)]
    pub gpa_centi: Option<i64>,
    #[serde(default)]
    pub experience_months: Option<i64>,
    #[serde(default)]
    pub address: Option<String>,
    #[serde(default)]
    pub headline: Option<String>,
    #[serde(default)]
    pub cv_filename: Option<String>,
    #[serde(default)]
    pub cv_text: Option<String>,
    #[serde(default)]
    pub consent: bool,
    #[serde(default)]
    pub psikotes: Option<WebPsikotesInput>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WebApplicationImportFile {
    pub format: String,
    #[serde(default)]
    pub applications: Vec<WebApplicationInput>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WebImportOutcome {
    pub imported: usize,
    pub skipped: usize,
    pub assessments: usize,
    pub application_ids: Vec<ApplicationId>,
}

impl AppService {
    /// FPPK: create a job in Draft with its requisition + FAD criteria
    /// and raise the JobRequisition approval. The job cannot accept
    /// applications as a published opening until approved (decide).
    pub fn create_job_requisition(&mut self, input: JobRequisitionInput) -> AppResult<Job> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        if input.title.trim().is_empty()
            || input.org_unit.trim().is_empty()
            || input.location.trim().is_empty()
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_JOB_TERMS",
                "job title, org unit, and location are required",
            )));
        }
        if input.openings == 0 {
            return Err(AppError::Domain(DomainError::validation(
                "E_JOB_OPENINGS",
                "a job needs at least one opening",
            )));
        }
        if input.employment_type.trim().is_empty() {
            return Err(AppError::Domain(DomainError::validation(
                "E_JOB_TERMS",
                "employment type is required (e.g. permanent, contract, internship)",
            )));
        }
        if let Some(months) = input.fad_min_experience_months
            && !(0..=1200).contains(&months)
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_JOB_TERMS",
                "FAD minimum experience must be between 0 and 1200 months",
            )));
        }
        if let Some(accreditation) = input.fad_min_accreditation.as_deref() {
            let normalized = accreditation.trim().to_ascii_lowercase();
            if !matches!(
                normalized.as_str(),
                "unggul" | "a" | "baik sekali" | "b" | "baik" | "c"
            ) {
                return Err(AppError::Domain(DomainError::validation(
                    "E_JOB_TERMS",
                    "FAD minimum accreditation must be unggul, baik sekali, or baik (or A/B/C)",
                )));
            }
        }
        if let Some(gpa) = input.fad_min_gpa_centi
            && !(0..=400).contains(&gpa)
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_JOB_TERMS",
                "FAD minimum GPA must be between 0.00 and 4.00",
            )));
        }
        if let Some(requisition_no) = input.requisition_no.as_deref()
            && !requisition_no.trim().is_empty()
            && self.store().list_jobs()?.iter().any(|job| {
                job.status != JobStatus::Closed
                    && job
                        .requisition_no
                        .as_deref()
                        .is_some_and(|no| no.trim().eq_ignore_ascii_case(requisition_no.trim()))
            })
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_JOB_TERMS",
                "another active requisition already uses this requisition number",
            )));
        }
        let mut job = Job {
            id: JobId::new(),
            title: input.title.trim().to_owned(),
            org_unit: input.org_unit.trim().to_owned(),
            location: input.location.trim().to_owned(),
            employment_type: input.employment_type.trim().to_owned(),
            status: JobStatus::Draft,
            openings: input.openings,
            rubric_id: None,
            created_at: now,
            description: input.description,
            requisition_no: input.requisition_no,
            requested_by: input.requested_by.clone(),
            justification: input.justification.clone(),
            approved_by: None,
            approved_at: None,
            posting_channels: input.posting_channels,
            fad_required_majors: input.fad_required_majors,
            fad_min_gpa_centi: input.fad_min_gpa_centi,
            fad_min_experience_months: input.fad_min_experience_months,
            fad_min_accreditation: input.fad_min_accreditation,
            expires_on: input.expires_on,
        };
        let actor = self.require_hr_active_pub()?.actor();
        let operator_id = self.require_hr_active_pub()?.operator_id;
        let mut approval = ApprovalRequest::new(
            ApprovalKind::JobRequisition,
            format!(
                "FPPK {}: {}",
                job.requisition_no.as_deref().unwrap_or("tanpa nomor"),
                job.title
            ),
            format!(
                "Permintaan pemenuhan karyawan {}. {}",
                input.requested_by.as_deref().unwrap_or(""),
                input.justification.as_deref().unwrap_or("")
            ),
            "job",
            job.id.to_string(),
            now,
        );
        approval.priority = Priority::High;
        approval.due_on = Some(now.business_date().add_days(7));
        approval.requested_by = Some(operator_id);
        let subject_id = job.id.to_string();
        let job_for_tx = job.clone();
        self.store_mut().transact(|tx| {
            tx.save_job(&job_for_tx)?;
            tx.save_approval(&approval)?;
            tx.append_audit(
                &actor,
                "job.requisition_created",
                "job",
                &subject_id,
                serde_json::json!({
                    "title": job_for_tx.title,
                    "requisition_no": job_for_tx.requisition_no,
                    "approval_id": approval.id,
                }),
                now,
            )?;
            Ok(())
        })?;
        job.status = JobStatus::Draft;
        Ok(job)
    }

    /// Decide an FPPK requisition: approval opens the job for sourcing;
    /// rejection closes it. Reauthenticated; the requester cannot
    /// self-approve while another approver-capable operator exists.
    pub fn decide_job_requisition(
        &mut self,
        job_id: JobId,
        approve: bool,
        note: &str,
    ) -> AppResult<Job> {
        let now = UtcInstant::now();
        let operator_id = self.require_hr_reauth_pub()?.operator_id;
        let mut job = self.store().job(job_id)?;
        if job.status != JobStatus::Draft {
            return Err(AppError::Domain(DomainError::conflict(
                "E_JOB_TERMS",
                "only a draft requisition job can be decided",
            )));
        }
        let mut approval = self
            .store()
            .list_approvals(false)?
            .into_iter()
            .find(|approval| {
                approval.kind == ApprovalKind::JobRequisition
                    && approval.subject_type == "job"
                    && approval.subject_id == job_id.to_string()
                    && approval.status == ApprovalStatus::Open
            })
            .ok_or_else(|| {
                AppError::Domain(DomainError::conflict(
                    "E_APPROVAL_REQUIRED",
                    "no open requisition approval exists for this job",
                ))
            })?;
        if approve
            && approval.requested_by == Some(operator_id)
            && self.another_hr_operator_exists(operator_id)?
        {
            return Err(AppError::Domain(DomainError::conflict(
                "E_SELF_APPROVAL",
                "the requisition requester cannot approve their own FPPK while another approver-capable operator exists",
            )));
        }
        if approve {
            approval.approve(operator_id, note, now)?;
            job.status = JobStatus::Open;
            job.approved_by = Some(operator_id);
            job.approved_at = Some(now);
        } else {
            approval.reject(operator_id, note, now)?;
            job.status = JobStatus::Closed;
        }
        let actor = self.require_hr_active_pub()?.actor();
        let subject_id = job.id.to_string();
        let job_for_tx = job.clone();
        self.store_mut().transact(|tx| {
            tx.save_job(&job_for_tx)?;
            tx.save_approval(&approval)?;
            tx.append_audit(
                &actor,
                "job.requisition_decided",
                "job",
                &subject_id,
                serde_json::json!({"approved": approve, "note": note, "reauth": true}),
                now,
            )?;
            Ok(())
        })?;
        Ok(job)
    }

    fn fad_and_candidate(
        &self,
        application_id: ApplicationId,
    ) -> AppResult<(hragents_core::hiring::Application, Candidate, Job)> {
        let application = self.store().application(application_id)?;
        let candidate = self.store().candidate(application.candidate_id)?;
        let job = self.store().job(application.job_id)?;
        Ok((application, candidate, job))
    }

    /// FAD absolute-criteria report for an application (deterministic).
    pub fn fad_report(&self, application_id: ApplicationId) -> AppResult<FadReport> {
        self.require_session_pub()?;
        let (_, candidate, job) = self.fad_and_candidate(application_id)?;
        Ok(evaluate_fad(&job, &candidate))
    }

    /// DCK completeness report for an application (deterministic).
    pub fn dck_report(&self, application_id: ApplicationId) -> AppResult<DckReport> {
        self.require_session_pub()?;
        let (_, candidate, _) = self.fad_and_candidate(application_id)?;
        Ok(dck_completeness(
            &candidate,
            !candidate.document_ids.is_empty(),
        ))
    }

    /// Downloadable full-data packet for one candidate: a .zip folder with
    /// the candidate + application records, every stored document (the CV
    /// first), the deterministic FAD/DCK reports for the newest
    /// application, all assessments (psikotes included), the latest rubric
    /// evaluation, and a manifest with per-file SHA-256. Evidence export
    /// only — no decisions are recomputed or altered.
    pub fn export_candidate_packet(
        &mut self,
        candidate_id: CandidateId,
    ) -> AppResult<CandidatePacketExport> {
        use std::io::Write as _;

        let actor = self.require_hr_active_pub()?.actor();
        let candidate = self.store().candidate(candidate_id)?;
        let applications = self.store().applications_for_candidate(candidate_id)?;
        let primary = applications.first();

        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        entries.push((
            "candidate.json".to_owned(),
            serde_json::to_vec_pretty(&serde_json::json!({
                "candidate": candidate,
                "applications": applications,
            }))
            .map_err(|error| AppError::Export(error.to_string()))?,
        ));

        for (index, document_id) in candidate.document_ids.iter().enumerate() {
            let document = self.store().document(*document_id)?;
            let path = self.store().document_path(*document_id)?;
            let bytes = self.verified_document_bytes(&document, &path)?;
            let safe_name = sanitize_packet_filename(&document.filename);
            entries.push((format!("documents/{index:02}-{safe_name}"), bytes));
        }

        if let Some(application) = primary {
            entries.push((
                "fad-report.json".to_owned(),
                serde_json::to_vec_pretty(&self.fad_report(application.id)?)
                    .map_err(|error| AppError::Export(error.to_string()))?,
            ));
            entries.push((
                "dck-report.json".to_owned(),
                serde_json::to_vec_pretty(&self.dck_report(application.id)?)
                    .map_err(|error| AppError::Export(error.to_string()))?,
            ));
            let assessments = self.store().assessments_for_application(application.id)?;
            entries.push((
                "assessments.json".to_owned(),
                serde_json::to_vec_pretty(&serde_json::json!({
                    "application_id": application.id,
                    "assessments": assessments,
                    "note": "psikotes results are assessments with kind psikotes; pending means no such assessment exists yet",
                }))
                .map_err(|error| AppError::Export(error.to_string()))?,
            ));
            if let Some(evaluation) = self.store().evaluation_for(application.id)? {
                entries.push((
                    "evaluation.json".to_owned(),
                    serde_json::to_vec_pretty(&evaluation)
                        .map_err(|error| AppError::Export(error.to_string()))?,
                ));
            }
        }

        let manifest = serde_json::json!({
            "format": "hragents-candidate-packet/1",
            "exported_at": UtcInstant::now().to_string(),
            "candidate_id": candidate.id,
            "primary_application_id": primary.map(|application| application.id),
            "files": entries
                .iter()
                .map(|(name, bytes)| {
                    let mut hasher = Sha256::new();
                    hasher.update(bytes);
                    serde_json::json!({
                        "path": name,
                        "bytes": bytes.len(),
                        "sha256": hasher
                            .finalize()
                            .iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect::<String>(),
                    })
                })
                .collect::<Vec<_>>(),
        });
        entries.push((
            "manifest.json".to_owned(),
            serde_json::to_vec_pretty(&manifest)
                .map_err(|error| AppError::Export(error.to_string()))?,
        ));

        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in &entries {
            writer
                .start_file(name, options)
                .map_err(|error| AppError::Export(error.to_string()))?;
            writer
                .write_all(bytes)
                .map_err(|error| AppError::Export(error.to_string()))?;
        }
        let cursor = writer
            .finish()
            .map_err(|error| AppError::Export(error.to_string()))?;
        let zip_bytes = cursor.into_inner();

        self.store_mut().transact(|tx| {
            tx.append_audit(
                &actor,
                "candidate.packet_exported",
                "candidate",
                &candidate_id.to_string(),
                serde_json::json!({
                    "files": entries.len(),
                    "bytes": zip_bytes.len(),
                    "primary_application_id": primary.map(|a| a.id.to_string()),
                }),
                UtcInstant::now(),
            )
        })?;

        use base64::Engine as _;
        Ok(CandidatePacketExport {
            filename: format!(
                "{}-candidate-packet.zip",
                slugify_packet_name(&candidate.full_name, &candidate.id.to_string())
            ),
            base64: base64::engine::general_purpose::STANDARD.encode(zip_bytes),
            file_count: entries.len(),
        })
    }

    /// Confirm a FAD rejection as a named human (reauth + reason ≥10).
    /// FAD failure alone never rejects: this is the explicit act.
    pub fn confirm_fad_reject(
        &mut self,
        application_id: ApplicationId,
        reason: &str,
    ) -> AppResult<hragents_core::hiring::Application> {
        let now = UtcInstant::now();
        let operator_id = self.require_hr_reauth_pub()?.operator_id;
        let (mut application, candidate, job) = self.fad_and_candidate(application_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; the record cannot be processed",
            )));
        }
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        let report = evaluate_fad(&job, &candidate);
        if !report.configured || report.eligible {
            return Err(AppError::Domain(DomainError::validation(
                "E_FAD_NOT_FAILED",
                "this application meets the configured FAD criteria (or none are configured); use the normal rejection path instead",
            )));
        }
        // The ≥10-char rule applies to the OPERATOR's reason, not the
        // composed prefix (which would always pass it).
        if reason.trim().chars().count() < 10 {
            return Err(AppError::Domain(DomainError::validation(
                "E_REJECT_REASON",
                "a rejection needs a reason of at least 10 characters",
            )));
        }
        let failed: Vec<String> = report
            .checks
            .iter()
            .filter(|check| !check.passed)
            .map(|check| format!("{}: {}", check.label, check.detail))
            .collect();
        let full_reason = format!(
            "FAD tidak memenuhi [{}]: {}",
            failed.join("; "),
            reason.trim()
        );
        application.reject(operator_id, &full_reason, now)?;
        let _actor = self.require_hr_active_pub()?.actor();
        let subject_id = application.id.to_string();
        let to_save = application.clone();
        self.transact_audit(
            "application.fad_rejected",
            "application",
            &subject_id,
            serde_json::json!({"reason": full_reason, "reauth": true}),
            now,
            |tx| {
                tx.save_application(&to_save)?;
                Ok(())
            },
        )?;
        if candidate.consent.permits_processing() {
            self.queue_automated_email(
                "candidate.rejected",
                candidate.email.clone(),
                "Hasil lamaran Anda",
                &format!(
                    "Halo {}, terima kasih telah melamar dan mengikuti proses rekrutmen kami. Setelah meninjau lamaran Anda, kami belum dapat melanjutkan ke tahap berikutnya. Kami menghargai waktu dan minat Anda.",
                    candidate.full_name
                ),
            );
        }
        Ok(application)
    }

    /// Record a psikotes result (or another assessment) for an application.
    pub fn record_assessment(&mut self, input: RecordAssessmentInput) -> AppResult<Assessment> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let (application, candidate, _) = self.fad_and_candidate(input.application_id)?;
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; assessment recording is blocked",
            )));
        }
        let kind = match input.kind.trim().to_ascii_lowercase().as_str() {
            "psikotes" => AssessmentKind::Psikotes,
            _ => {
                return Err(AppError::Domain(DomainError::validation(
                    "E_ASSESSMENT_KIND",
                    "assessment kind must be psikotes (final reviews use record_final_review)",
                )));
            }
        };
        if let Some(aptitude) = input.aptitude_bp
            && !(0..=10_000).contains(&aptitude)
        {
            return Err(AppError::Domain(DomainError::validation(
                "E_ASSESSMENT_KIND",
                "aptitude score must be between 0 and 10000 bp",
            )));
        }
        let operator_id = self.require_hr_active_pub()?.operator_id;
        let assessment = Assessment {
            id: AssessmentId::new(),
            application_id: input.application_id,
            kind,
            source: input.source,
            external_ref: input.external_ref,
            dominant_bucket: input.dominant_bucket,
            aptitude_bp: input.aptitude_bp,
            passed_standard: input.passed_standard,
            override_passed: false,
            override_reason: None,
            payload_json: None,
            note: input.note,
            recorded_by: Some(operator_id),
            created_at: now,
        };
        let _actor = self.require_hr_active_pub()?.actor();
        let subject_id = assessment.id.to_string();
        let to_save = assessment.clone();
        self.transact_audit(
            "assessment.recorded",
            "application",
            &input.application_id.to_string(),
            serde_json::json!({
                "assessment_id": subject_id,
                "kind": format!("{:?}", assessment.kind),
                "source": assessment.source,
                "passed_standard": assessment.passed_standard,
            }),
            now,
            |tx| {
                tx.save_assessment(&to_save)?;
                Ok(())
            },
        )?;
        Ok(assessment)
    }

    /// HR override of a failed psikotes standard (reauth + reason).
    /// The original failing result stays visible; the override is a flag.
    pub fn override_assessment(
        &mut self,
        assessment_id: AssessmentId,
        reason: &str,
    ) -> AppResult<Assessment> {
        let now = UtcInstant::now();
        let operator_id = self.require_hr_reauth_pub()?.operator_id;
        if reason.trim().chars().count() < 10 {
            return Err(AppError::Domain(DomainError::validation(
                "E_ASSESSMENT_OVERRIDE",
                "an override needs a reason of at least 10 characters",
            )));
        }
        let mut assessment = self.store().assessment(assessment_id)?;
        let (application, candidate, _) = self.fad_and_candidate(assessment.application_id)?;
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; assessment override is blocked",
            )));
        }
        if assessment.kind != AssessmentKind::Psikotes {
            return Err(AppError::Domain(DomainError::validation(
                "E_ASSESSMENT_KIND",
                "only a psikotes assessment can be overridden",
            )));
        }
        assessment.override_passed = true;
        assessment.override_reason = Some(reason.trim().to_owned());
        let _actor = self.require_hr_active_pub()?.actor();
        let subject_id = assessment.id.to_string();
        let to_save = assessment.clone();
        self.transact_audit(
            "assessment.overridden",
            "application",
            &assessment.application_id.to_string(),
            serde_json::json!({
                "assessment_id": subject_id,
                "reason": reason.trim(),
                "overridden_by": operator_id.to_string(),
            }),
            now,
            |tx| {
                tx.save_assessment(&to_save)?;
                Ok(())
            },
        )?;
        Ok(assessment)
    }

    pub fn assessments_for(&self, application_id: ApplicationId) -> AppResult<Vec<Assessment>> {
        self.require_session_pub()?;
        Ok(self.store().assessments_for_application(application_id)?)
    }

    // ------------------------------------------------------------------
    // Certified psych-test provider result import
    //
    // Provider data is evidence only. Deterministic code decides: the
    // imported `passed_standard` is derived here from HR-configured
    // cutoffs carried in the input, and the existing
    // `Assessment::effectively_passed`, recommendation/final-review
    // blocking logic and the HR `override_assessment` path remain the
    // decision path. A provider-sent pass/fail boolean is never trusted
    // (it rejects the payload). Authentication is the HMAC secret, not
    // an HR session (like the employee portal punch): the audit actor
    // is the system actor `psych_provider:<provider_id>`.
    // ------------------------------------------------------------------

    /// Canonical payload string signed by the provider (see the doc
    /// comment on [`PsychProviderResultInput`] for the exact format).
    /// Associated function so callers can build/verify signatures without
    /// a session; assumes the input has passed structural validation.
    pub fn psych_provider_canonical_payload(input: &PsychProviderResultInput) -> String {
        let scales = input
            .scales
            .iter()
            .map(|(key, value)| {
                let value = if *value == 0.0 { 0.0 } else { *value };
                format!("{key}={value:.4}")
            })
            .collect::<Vec<_>>()
            .join(",");
        [
            "psych-provider-result/v1".to_owned(),
            format!("provider_id={}", input.provider_id.trim()),
            format!("provider_result_id={}", input.provider_result_id.trim()),
            format!("application_id={}", input.application_id),
            format!(
                "aptitude_bp={}",
                input
                    .aptitude_bp
                    .map(|value| value.to_string())
                    .unwrap_or_default()
            ),
            format!("provider_band={}", input.provider_band),
            format!("scales={scales}"),
        ]
        .join("\n")
    }

    /// Lowercase-hex HMAC-SHA256 signature of the canonical payload.
    /// Hand-rolled over `sha2` (the only crypto dependency this crate
    /// already has); identical construction to the verification path.
    pub fn psych_provider_signature_hex(
        input: &PsychProviderResultInput,
        provider_secret: &str,
    ) -> String {
        let mac = Self::psych_hmac_sha256(
            provider_secret.trim().as_bytes(),
            Self::psych_provider_canonical_payload(input).as_bytes(),
        );
        mac.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Import one certified provider psikotes result as evidence.
    ///
    /// Order: provider-verdict trap, structural bounds (ids 1..=64 /
    /// 1..=128 chars of `[A-Za-z0-9._-]`; ≤24 scales, keys 1..=40 of the
    /// same charset, values finite in `0.0..=100.0`; aptitude and its
    /// cutoff in `0..=10000` bp; band 1..=80 chars stored verbatim, no
    /// `|`/newline; dominant bucket ≤40 chars), then constant-time
    /// HMAC-SHA256 verification over the canonical payload, then
    /// idempotency on `(provider_id, provider_result_id)` globally (an
    /// exact replay returns the existing assessment; the same key with
    /// different evidence is a conflict), then consent/terminal gates.
    /// `passed_standard` is derived from the HR cutoffs: no cutoffs →
    /// `None` (undecided, which blocks downstream like a failure);
    /// every configured check must pass → `Some(true)`, else
    /// `Some(false)`. Scales and the verbatim band are stored in the
    /// existing `payload_json` evidence field; `recorded_by` is `None`
    /// because no HR operator recorded this import.
    pub fn import_psych_provider_result(
        &mut self,
        input: PsychProviderResultInput,
        signature_hex: &str,
        provider_secret: &str,
        now: UtcInstant,
    ) -> AppResult<Assessment> {
        if input.provider_passed.is_some() {
            return Err(AppError::Domain(DomainError::validation(
                "E_PSYCH_PROVIDER_VERDICT",
                "provider-sent pass/fail booleans are never trusted; pass/fail is derived from HR-configured cutoffs",
            )));
        }
        let (provider_id, provider_result_id, dominant_bucket) =
            Self::validate_psych_provider_input(&input)?;
        let secret = provider_secret.trim();
        if secret.is_empty() || secret.len() > 1024 {
            return Err(AppError::Domain(DomainError::validation(
                "E_PSYCH_PROVIDER_SECRET",
                "the psych provider secret is not configured",
            )));
        }
        let expected = Self::psych_hmac_sha256(
            secret.as_bytes(),
            Self::psych_provider_canonical_payload(&input).as_bytes(),
        );
        let provided = Self::psych_decode_hex32(signature_hex).ok_or_else(|| {
            AppError::Domain(DomainError::validation(
                "E_PSYCH_PROVIDER_SIGNATURE",
                "signature must be 64 hex characters",
            ))
        })?;
        if !Self::psych_constant_time_eq(&expected, &provided) {
            return Err(AppError::Domain(DomainError::validation(
                "E_PSYCH_PROVIDER_SIGNATURE",
                "psych provider signature mismatch",
            )));
        }
        // Idempotency before consent/terminal gates: an exact replay of
        // an already-imported result is acked with the existing record
        // even if the application has since closed or consent was
        // withdrawn; no new evidence is processed by acking it. The
        // store has no global assessment index, so this scans
        // applications (webhook imports are low-volume).
        let source = format!("psych_provider:{provider_id}");
        for application in self.store().list_applications(None)? {
            for existing in self.store().assessments_for_application(application.id)? {
                if existing.kind != AssessmentKind::Psikotes
                    || existing.source != source
                    || existing.external_ref.as_deref() != Some(provider_result_id.as_str())
                {
                    continue;
                }
                if Self::psych_payload_matches(&existing, &input, &dominant_bucket) {
                    return Ok(existing);
                }
                return Err(AppError::Domain(DomainError::conflict(
                    "E_PSYCH_PROVIDER_CONFLICT",
                    "this provider result id was already imported with different evidence",
                )));
            }
        }
        let application = self.store().application(input.application_id)?;
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        let candidate = self.store().candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; psych provider import is blocked",
            )));
        }
        let passed_standard = Self::derive_psych_passed_standard(&input);
        let payload = serde_json::json!({
            "provider_id": provider_id,
            "provider_result_id": provider_result_id,
            "provider_band": input.provider_band,
            "scales": input.scales,
            "aptitude_bp": input.aptitude_bp,
            "dominant_bucket": dominant_bucket,
            "cutoffs": {
                "min_aptitude_bp": input.min_aptitude_bp,
                "required_scale_minimums": input.required_scale_minimums,
            },
            "passed_standard_derived": passed_standard,
        });
        let assessment = Assessment {
            id: AssessmentId::new(),
            application_id: input.application_id,
            kind: AssessmentKind::Psikotes,
            source: source.clone(),
            external_ref: Some(provider_result_id.clone()),
            dominant_bucket: dominant_bucket.clone(),
            aptitude_bp: input.aptitude_bp,
            passed_standard,
            override_passed: false,
            override_reason: None,
            payload_json: Some(payload.to_string()),
            note: Some(format!(
                "Hasil psikotes dari {provider_id}: {}",
                input.provider_band
            )),
            recorded_by: None,
            created_at: now,
        };
        let actor = hragents_core::audit::AuditActor::system(source);
        let subject_id = assessment.id.to_string();
        let to_save = assessment.clone();
        let audit_payload = serde_json::json!({
            "assessment_id": subject_id,
            "provider_id": provider_id,
            "provider_result_id": provider_result_id,
            "provider_band": input.provider_band,
            "aptitude_bp": input.aptitude_bp,
            "passed_standard_derived": passed_standard,
            "scales": input.scales.len(),
        });
        self.store_mut().transact(|tx| {
            tx.save_assessment(&to_save)?;
            tx.append_audit(
                &actor,
                "assessment.psych_provider_imported",
                "application",
                &input.application_id.to_string(),
                audit_payload,
                now,
            )?;
            Ok(())
        })?;
        Ok(assessment)
    }

    fn validate_psych_provider_input(
        input: &PsychProviderResultInput,
    ) -> AppResult<(String, String, Option<String>)> {
        fn validation(code: &'static str, message: &str) -> AppError {
            AppError::Domain(DomainError::validation(code, message))
        }
        fn id_chars_ok(value: &str) -> bool {
            !value.is_empty()
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        }
        let provider_id = input.provider_id.trim().to_owned();
        if provider_id.chars().count() > 64 || !id_chars_ok(&provider_id) {
            return Err(validation(
                "E_PSYCH_PROVIDER_ID",
                "provider_id must be 1-64 characters of letters, digits, dot, underscore, or dash",
            ));
        }
        let provider_result_id = input.provider_result_id.trim().to_owned();
        if provider_result_id.chars().count() > 128 || !id_chars_ok(&provider_result_id) {
            return Err(validation(
                "E_PSYCH_PROVIDER_ID",
                "provider_result_id must be 1-128 characters of letters, digits, dot, underscore, or dash",
            ));
        }
        if input.scales.len() > 24 {
            return Err(validation(
                "E_PSYCH_PROVIDER_SCALES",
                "at most 24 scales may be imported",
            ));
        }
        for (key, value) in &input.scales {
            if key.chars().count() > 40 || !id_chars_ok(key) {
                return Err(validation(
                    "E_PSYCH_PROVIDER_SCALES",
                    "scale keys must be 1-40 characters of letters, digits, dot, underscore, or dash",
                ));
            }
            if !value.is_finite() || !(0.0..=100.0).contains(value) {
                return Err(validation(
                    "E_PSYCH_PROVIDER_SCALES",
                    "scale values must be finite and in 0.0..=100.0",
                ));
            }
        }
        if let Some(aptitude) = input.aptitude_bp
            && !(0..=10_000).contains(&aptitude)
        {
            return Err(validation(
                "E_PSYCH_PROVIDER_APTITUDE",
                "aptitude score must be between 0 and 10000 bp",
            ));
        }
        if input.provider_band.trim().is_empty()
            || input.provider_band.chars().count() > 80
            || input
                .provider_band
                .bytes()
                .any(|byte| byte == b'|' || byte == b'\n' || byte == b'\r')
        {
            return Err(validation(
                "E_PSYCH_PROVIDER_BAND",
                "provider band must be 1-80 characters without '|' or newlines",
            ));
        }
        let dominant_bucket = input
            .dominant_bucket
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        if dominant_bucket
            .as_deref()
            .is_some_and(|value| value.chars().count() > 40)
        {
            return Err(validation(
                "E_PSYCH_PROVIDER_SCALES",
                "dominant bucket must be at most 40 characters",
            ));
        }
        if let Some(minimum) = input.min_aptitude_bp
            && !(0..=10_000).contains(&minimum)
        {
            return Err(validation(
                "E_PSYCH_PROVIDER_CUTOFF",
                "minimum aptitude cutoff must be between 0 and 10000 bp",
            ));
        }
        if input.required_scale_minimums.len() > 24 {
            return Err(validation(
                "E_PSYCH_PROVIDER_CUTOFF",
                "at most 24 required scale minimums may be configured",
            ));
        }
        for (key, value) in &input.required_scale_minimums {
            if key.chars().count() > 40
                || !id_chars_ok(key)
                || !value.is_finite()
                || !(0.0..=100.0).contains(value)
            {
                return Err(validation(
                    "E_PSYCH_PROVIDER_CUTOFF",
                    "required scale minimums need valid keys and finite values in 0.0..=100.0",
                ));
            }
        }
        Ok((provider_id, provider_result_id, dominant_bucket))
    }

    fn derive_psych_passed_standard(input: &PsychProviderResultInput) -> Option<bool> {
        if input.min_aptitude_bp.is_none() && input.required_scale_minimums.is_empty() {
            return None;
        }
        if let Some(minimum) = input.min_aptitude_bp {
            match input.aptitude_bp {
                Some(value) if value >= minimum => {}
                _ => return Some(false),
            }
        }
        for (key, minimum) in &input.required_scale_minimums {
            match input.scales.get(key) {
                Some(value) if value >= minimum => {}
                _ => return Some(false),
            }
        }
        Some(true)
    }

    fn psych_payload_matches(
        existing: &Assessment,
        input: &PsychProviderResultInput,
        dominant_bucket: &Option<String>,
    ) -> bool {
        if existing.application_id != input.application_id
            || existing.aptitude_bp != input.aptitude_bp
            || existing.dominant_bucket != *dominant_bucket
        {
            return false;
        }
        let Some(payload) = existing
            .payload_json
            .as_deref()
            .and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok())
        else {
            return false;
        };
        payload
            .get("provider_band")
            .and_then(|value| value.as_str())
            == Some(input.provider_band.as_str())
            && payload.get("scales").cloned() == serde_json::to_value(&input.scales).ok()
    }

    fn psych_hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
        const BLOCK_LEN: usize = 64;
        let mut key_block = [0u8; BLOCK_LEN];
        if key.len() > BLOCK_LEN {
            key_block[..32].copy_from_slice(&Sha256::digest(key));
        } else {
            key_block[..key.len()].copy_from_slice(key);
        }
        let mut inner = Sha256::new();
        inner.update(key_block.iter().map(|byte| byte ^ 0x36).collect::<Vec<_>>());
        inner.update(message);
        let inner_hash = inner.finalize();
        let mut outer = Sha256::new();
        outer.update(key_block.iter().map(|byte| byte ^ 0x5c).collect::<Vec<_>>());
        outer.update(inner_hash);
        outer.finalize().into()
    }

    fn psych_decode_hex32(value: &str) -> Option<[u8; 32]> {
        let bytes = value.trim().as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let nibble = |byte: u8| -> Option<u8> {
            match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            }
        };
        let mut out = [0u8; 32];
        for (index, pair) in bytes.as_chunks::<2>().0.iter().enumerate() {
            out[index] = (nibble(pair[0])? << 4) | nibble(pair[1])?;
        }
        Some(out)
    }

    fn psych_constant_time_eq(left: &[u8; 32], right: &[u8; 32]) -> bool {
        let mut diff = 0u8;
        for (left_byte, right_byte) in left.iter().zip(right.iter()) {
            diff |= left_byte ^ right_byte;
        }
        diff == 0
    }

    /// Archive/unarchive an application in the talent pool.
    pub fn set_talent_pool(
        &mut self,
        application_id: ApplicationId,
        enabled: bool,
        note: &str,
    ) -> AppResult<hragents_core::hiring::Application> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let mut application = self.store().application(application_id)?;
        application.talent_pool = enabled;
        application.updated_at = now;
        let _actor = self.require_hr_active_pub()?.actor();
        let subject_id = application.id.to_string();
        let to_save = application.clone();
        self.transact_audit(
            if enabled {
                "application.talent_pooled"
            } else {
                "application.talent_unpooled"
            },
            "application",
            &subject_id,
            serde_json::json!({"note": note}),
            now,
            |tx| {
                tx.save_application(&to_save)?;
                Ok(())
            },
        )?;
        Ok(application)
    }

    /// DAA: request the hiring user's approval to interview this
    /// candidate. Decision runs through the generic decide_approval
    /// separation-of-duties path.
    pub fn request_user_interview(
        &mut self,
        application_id: ApplicationId,
        note: &str,
    ) -> AppResult<ApprovalRequest> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let (application, candidate, _) = self.fad_and_candidate(application_id)?;
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; a user-interview request is blocked",
            )));
        }
        if let Some(existing) = self
            .store()
            .list_approvals(false)?
            .into_iter()
            .find(|approval| {
                approval.kind == ApprovalKind::UserInterview
                    && approval.subject_type == "application"
                    && approval.subject_id == application_id.to_string()
                    && approval.status == ApprovalStatus::Open
            })
        {
            return Ok(existing);
        }
        let evaluation_bp = self
            .store()
            .evaluation_for(application_id)?
            .map(|e| e.overall_bp);
        let mut approval = ApprovalRequest::new(
            ApprovalKind::UserInterview,
            format!("DAA: wawancara user {}", candidate.full_name),
            format!(
                "Persetujuan user untuk mewawancarai {} (skor CV: {} bp). {}",
                candidate.full_name,
                evaluation_bp
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "-".into()),
                note.trim()
            ),
            "application",
            application_id.to_string(),
            now,
        );
        approval.requested_by = Some(self.require_hr_active_pub()?.operator_id);
        approval.due_on = Some(now.business_date().add_days(7));
        let _actor = self.require_hr_active_pub()?.actor();
        let subject_id = application_id.to_string();
        let to_save = approval.clone();
        self.transact_audit(
            "user_interview.requested",
            "application",
            &subject_id,
            serde_json::json!({"approval_id": approval.id, "note": note}),
            now,
            |tx| {
                tx.save_approval(&to_save)?;
                Ok(())
            },
        )?;
        Ok(approval)
    }

    /// Open approvals attached to one application (decide surface data).
    pub fn pending_approvals_for_application(
        &self,
        application_id: ApplicationId,
    ) -> AppResult<Vec<ApprovalRequest>> {
        self.require_session_pub()?;
        Ok(self
            .store()
            .list_approvals(false)?
            .into_iter()
            .filter(|approval| {
                approval.subject_type == "application"
                    && approval.subject_id == application_id.to_string()
                    && approval.status == ApprovalStatus::Open
            })
            .collect())
    }

    /// D4E: record the final review checklist (reauthenticated).
    pub fn record_final_review(&mut self, input: FinalReviewInput) -> AppResult<Assessment> {
        let now = UtcInstant::now();
        let operator_id = self.require_hr_reauth_pub()?.operator_id;
        let (application, candidate, _) = self.fad_and_candidate(input.application_id)?;
        if application.stage.is_terminal() {
            return Err(AppError::Domain(DomainError::conflict(
                "E_APPLICATION_CLOSED",
                "this application is already closed (rejected/hired/withdrawn)",
            )));
        }
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; final review is blocked",
            )));
        }
        let payload = serde_json::json!({
            "documents_verified": input.documents_verified,
            "evaluation_reviewed": input.evaluation_reviewed,
            "user_approved": input.user_approved,
            "note": input.note,
        });
        let assessment = Assessment {
            id: AssessmentId::new(),
            application_id: input.application_id,
            kind: AssessmentKind::FinalReview,
            source: "hr_manual".to_owned(),
            external_ref: None,
            dominant_bucket: None,
            aptitude_bp: None,
            passed_standard: Some(
                input.documents_verified && input.evaluation_reviewed && input.user_approved,
            ),
            override_passed: false,
            override_reason: None,
            payload_json: Some(payload.to_string()),
            note: input.note.clone(),
            recorded_by: Some(operator_id),
            created_at: now,
        };
        let _actor = self.require_hr_active_pub()?.actor();
        let subject_id = assessment.id.to_string();
        let to_save = assessment.clone();
        self.transact_audit(
            "final_review.recorded",
            "application",
            &input.application_id.to_string(),
            serde_json::json!({
                "assessment_id": subject_id,
                "documents_verified": input.documents_verified,
                "evaluation_reviewed": input.evaluation_reviewed,
                "user_approved": input.user_approved,
                "reauth": true,
            }),
            now,
            |tx| {
                tx.save_assessment(&to_save)?;
                Ok(())
            },
        )?;
        Ok(assessment)
    }

    /// Deterministic 3-point recommendation from stored human facts.
    pub fn recommendation(&self, application_id: ApplicationId) -> AppResult<RecommendationView> {
        self.require_session_pub()?;
        let (_, candidate, job) = self.fad_and_candidate(application_id)?;
        let fad_eligible = evaluate_fad(&job, &candidate).eligible;
        let assessments = self.store().assessments_for_application(application_id)?;
        let latest_psikotes = assessments
            .iter()
            .find(|item| item.kind == AssessmentKind::Psikotes);
        // Fail-closed: an undecided (None) or failed latest psikotes blocks.
        let assessment_blocked = latest_psikotes.is_some_and(|item| !item.effectively_passed());
        let evaluation_bp = self
            .store()
            .evaluation_for(application_id)?
            .map(|evaluation| evaluation.overall_bp);
        // Sessions are newest-first: the first scored round is the latest.
        let mut interview_centi: Option<i64> = None;
        for session in self.store().list_interview_sessions(application_id)? {
            let view = self.interview_session_view(session.id)?;
            if let Some(centi) = view.aggregate.weighted_average_centi {
                interview_centi = Some(centi);
                break;
            }
        }
        let mut rec: Recommendation = recommendation_band(
            evaluation_bp,
            interview_centi,
            fad_eligible,
            assessment_blocked,
        );
        // Distinguish "no pass/fail recorded yet" from an actual failure so
        // the UI can say the standard is pending instead of failed.
        if latest_psikotes.is_some_and(|item| item.passed_standard.is_none()) {
            for reason in &mut rec.reasons {
                if reason == "psikotes_failed" {
                    *reason = "psikotes_pending".to_owned();
                }
            }
        }
        Ok(RecommendationView {
            band: rec.band,
            combined_bp: rec.combined_bp,
            reasons: rec.reasons,
            fad_eligible,
            assessment_blocked,
            evaluation_bp,
            interview_weighted_centi: interview_centi,
        })
    }

    /// Export open jobs for the test career web to a dialog-approved path.
    pub fn export_career_jobs(&mut self, path: impl AsRef<std::path::Path>) -> AppResult<u64> {
        use std::io::Write;
        self.require_hr_active_pub()?;
        let path = path.as_ref();
        let jobs: Vec<_> = self
            .store()
            .list_jobs()?
            .into_iter()
            .filter(|job| {
                job.status == JobStatus::Open
                    && (job.posting_channels.is_empty()
                        || job.posting_channels.iter().any(|channel| {
                            matches!(channel.as_str(), "web_career" | "web_karir_test")
                        }))
            })
            .map(|job| {
                serde_json::json!({
                    "id": job.id.to_string(),
                    "title": job.title,
                    "org_unit": job.org_unit,
                    "location": job.location,
                    "employment_type": job.employment_type,
                    "description": job.description,
                    "fad": {
                        "min_gpa_centi": job.fad_min_gpa_centi,
                        "required_majors": job.fad_required_majors,
                        "min_experience_months": job.fad_min_experience_months,
                        "min_accreditation": job.fad_min_accreditation,
                    },
                })
            })
            .collect();
        let count = jobs.len();
        let body = serde_json::to_string_pretty(&jobs)
            .map_err(|error| AppError::Export(error.to_string()))?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| AppError::Export(e.to_string()))?;
        }
        {
            let mut file = std::io::BufWriter::new(
                std::fs::File::create(path).map_err(|e| AppError::Export(e.to_string()))?,
            );
            file.write_all(body.as_bytes())
                .and_then(|()| file.flush())
                .map_err(|e| AppError::Export(e.to_string()))?;
        }
        hragents_store::security::protect_path(path).map_err(AppError::Export)?;
        let size = std::fs::metadata(path)
            .map_err(|e| AppError::Export(e.to_string()))?
            .len();
        let now = UtcInstant::now();
        let actor = self.require_hr_active_pub()?.actor();
        if let Err(error) = self.store_mut().transact(|tx| {
            tx.append_audit(
                &actor,
                "job.career_exported",
                "job",
                "career_web",
                serde_json::json!({"count": count, "size_bytes": size}),
                now,
            )
        }) {
            let _ = std::fs::remove_file(path);
            return Err(error.into());
        }
        Ok(size)
    }

    /// Import applications exported from the test career web. Each row
    /// becomes candidate + encrypted CV document + application (+
    /// psikotes assessment when present). Duplicates (same email
    /// already applied to the same job) are skipped, not duplicated.
    pub fn import_web_applications(
        &mut self,
        applications: Vec<WebApplicationInput>,
    ) -> AppResult<WebImportOutcome> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        // Validate and resolve every row first: a bad row must reject the
        // whole batch before any candidate/document/email is committed.
        let mut prepared: Vec<(usize, WebApplicationInput, Job)> =
            Vec::with_capacity(applications.len());
        let jobs = self.store().list_jobs()?;
        for (index, input) in applications.into_iter().enumerate() {
            if input.external_id.trim().is_empty()
                || input.full_name.trim().is_empty()
                || !input.consent
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_WEB_IMPORT",
                    format!(
                        "application #{} needs an external id, a name, and consent",
                        index + 1
                    ),
                )));
            }
            if let Some(gpa) = input.gpa_centi
                && !(0..=400).contains(&gpa)
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_WEB_IMPORT",
                    format!("application #{} has a GPA outside 0.00..4.00", index + 1),
                )));
            }
            if let Some(months) = input.experience_months
                && !(0..=1200).contains(&months)
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_WEB_IMPORT",
                    format!(
                        "application #{} has an out-of-range experience duration",
                        index + 1
                    ),
                )));
            }
            if let Some(aptitude) = input
                .psikotes
                .as_ref()
                .and_then(|psikotes| psikotes.aptitude_bp)
                && !(0..=10_000).contains(&aptitude)
            {
                return Err(AppError::Domain(DomainError::validation(
                    "E_WEB_IMPORT",
                    format!(
                        "application #{} has an aptitude score outside 0..10000 bp",
                        index + 1
                    ),
                )));
            }
            let resolved_by_id = input
                .job_id
                .as_deref()
                .and_then(|raw| raw.trim().parse::<JobId>().ok());
            let job = match resolved_by_id {
                Some(job_id) => self.store().job(job_id)?,
                None => {
                    let title = input.job_title.clone().unwrap_or_default();
                    let matches: Vec<&Job> = jobs
                        .iter()
                        .filter(|job| job.title.trim().eq_ignore_ascii_case(title.trim()))
                        .collect();
                    if matches.is_empty() {
                        return Err(AppError::Domain(DomainError::validation(
                            "E_WEB_IMPORT",
                            format!("unknown job '{title}' in web application #{}", index + 1),
                        )));
                    }
                    if let Some(open) = matches.iter().find(|job| job.status == JobStatus::Open) {
                        (*open).clone()
                    } else {
                        return Err(AppError::Domain(DomainError::validation(
                            "E_WEB_IMPORT",
                            format!("job '{}' is not open", matches[0].title),
                        )));
                    }
                }
            };
            if job.status != JobStatus::Open {
                return Err(AppError::Domain(DomainError::validation(
                    "E_WEB_IMPORT",
                    format!("job '{}' is not open", job.title),
                )));
            }
            prepared.push((index, input, job));
        }
        let mut outcome = WebImportOutcome {
            imported: 0,
            skipped: 0,
            assessments: 0,
            application_ids: Vec::new(),
        };
        for (index, input, job) in prepared {
            // Dedup: same email already applied to this job → skip.
            let mut duplicate = false;
            if let Some(email) = &input.email
                && !email.trim().is_empty()
            {
                for existing in self.store().list_candidates()? {
                    if existing
                        .email
                        .as_ref()
                        .is_some_and(|value| value.eq_ignore_ascii_case(email.trim()))
                    {
                        let apps = self.store().applications_for_candidate(existing.id)?;
                        if apps.iter().any(|app| app.job_id == job.id) {
                            duplicate = true;
                            break;
                        }
                    }
                }
            }
            if duplicate {
                outcome.skipped += 1;
                continue;
            }
            let mut candidate = Candidate::new(
                input.full_name.trim().to_owned(),
                input
                    .source
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| "web_karir".to_owned()),
                now,
            );
            candidate.email = input.email.clone();
            candidate.phone = input.phone.clone();
            candidate.headline = input.headline.clone();
            candidate.major = input.major.clone();
            candidate.university = input.university.clone();
            candidate.accreditation = input.accreditation.clone();
            candidate.gpa_centi = input.gpa_centi;
            candidate.experience_months = input.experience_months;
            candidate.address = input.address.clone();
            candidate.consent = ConsentStatus::Granted;
            // Encrypted CV document (same path as manual import).
            let mut document_file: Option<(Document, std::path::PathBuf)> = None;
            if let Some(cv_text) = &input.cv_text
                && !cv_text.trim().is_empty()
            {
                let bytes = cv_text.as_bytes().to_vec();
                if bytes.len() > 25 * 1024 * 1024 {
                    return Err(AppError::Domain(DomainError::validation(
                        "E_WEB_IMPORT",
                        format!("CV in web application #{} exceeds 25 MB", index + 1),
                    )));
                }
                let sha256 = hragents_core::audit::hex_sha256(&bytes);
                let size_bytes = bytes.len() as i64;
                let document_id = DocumentId::new();
                let raw_name = input
                    .cv_filename
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| format!("CV-{}.txt", input.external_id));
                // Web intake transports plain CV text; always store a .txt
                // file so document text extraction and DCK auto-fill work.
                let stem = std::path::Path::new(&raw_name)
                    .file_stem()
                    .and_then(std::ffi::OsStr::to_str)
                    .filter(|name| !name.is_empty())
                    .unwrap_or("cv");
                let safe_name = format!("{stem}.txt");
                let path = self.documents_dir.join(format!("{document_id}.txt"));
                let on_disk = match &self.document_key {
                    Some(key) => hragents_store::document_crypto::encrypt(key, &bytes)?,
                    None => bytes.clone(),
                };
                hragents_store::security::write_blob_durably(&path, &on_disk)
                    .map_err(AppError::Export)?;
                let stored = Document {
                    id: document_id,
                    owner_type: DocumentOwnerType::Candidate,
                    owner_id: candidate.id.to_string(),
                    filename: safe_name,
                    mime_type: "text/plain".to_owned(),
                    sha256,
                    size_bytes,
                    status: DocumentStatus::Pending,
                    expires_on: None,
                    uploaded_at: now,
                    verified_at: None,
                    verified_by: None,
                    rejection_reason: None,
                    tags: Vec::new(),
                };
                candidate.document_ids.push(stored.id);
                document_file = Some((stored, path));
            }
            let mut consent_record = ConsentRecord::new(
                SubjectType::Candidate,
                candidate.id.to_string(),
                ConsentPurpose::Recruitment,
                "web_import",
                now,
            );
            consent_record.grant(now)?;
            let application = hragents_core::hiring::Application::new(candidate.id, job.id, now);
            let importer_operator_id = self.require_hr_active_pub()?.operator_id;
            let assessment = input.psikotes.as_ref().map(|psikotes| Assessment {
                id: AssessmentId::new(),
                application_id: application.id,
                kind: AssessmentKind::Psikotes,
                source: psikotes
                    .source
                    .clone()
                    .filter(|value| !value.trim().is_empty())
                    .unwrap_or_else(|| "web_simulation".to_owned()),
                external_ref: psikotes.external_ref.clone(),
                dominant_bucket: psikotes.dominant_bucket.clone(),
                aptitude_bp: psikotes.aptitude_bp,
                passed_standard: psikotes.passed_standard,
                override_passed: false,
                override_reason: None,
                payload_json: None,
                note: Some(format!("web application {}", input.external_id)),
                recorded_by: Some(importer_operator_id),
                created_at: now,
            });
            let fad_eligible = evaluate_fad(&job, &candidate).eligible;
            let actor = self.require_hr_active_pub()?.actor();
            let candidate_for_tx = candidate.clone();
            let application_for_tx = application.clone();
            let assessment_for_tx = assessment.clone();
            let external_id = input.external_id.clone();
            let result = self.store_mut().transact(|tx| {
                if let Some((stored, path)) = &document_file {
                    tx.save_document(stored, &path.display().to_string())?;
                }
                tx.save_consent(&consent_record)?;
                tx.append_audit(
                    &actor,
                    "consent.granted",
                    "consent",
                    &consent_record.id.to_string(),
                    serde_json::json!({
                        "subject_id": candidate_for_tx.id.to_string(),
                        "purpose": "recruitment",
                        "source": "web_import",
                    }),
                    now,
                )?;
                tx.save_candidate(&candidate_for_tx)?;
                tx.save_application(&application_for_tx)?;
                if let Some(item) = &assessment_for_tx {
                    tx.save_assessment(item)?;
                }
                tx.append_audit(
                    &actor,
                    "candidate.web_imported",
                    "candidate",
                    &candidate_for_tx.id.to_string(),
                    serde_json::json!({
                        "external_id": external_id,
                        "application_id": application_for_tx.id.to_string(),
                        "job_id": job.id.to_string(),
                        "fad_eligible": fad_eligible,
                        "has_psikotes": assessment_for_tx.is_some(),
                    }),
                    now,
                )?;
                Ok(())
            });
            if let Err(error) = result {
                if let Some((_, path)) = &document_file {
                    let _ = std::fs::remove_file(path);
                }
                return Err(error.into());
            }
            if assessment.is_some() {
                outcome.assessments += 1;
            }
            self.queue_automated_email(
                "application.received",
                candidate.email.clone(),
                &format!("Lamaran Anda untuk {} telah diterima", job.title),
                &format!(
                    "Halo {}, terima kasih telah melamar posisi {}. Tim HR akan meninjau lamaran Anda dan menghubungi Anda untuk tahap berikutnya.",
                    candidate.full_name, job.title
                ),
            );
            let report = dck_completeness(&candidate, !candidate.document_ids.is_empty());
            if !report.complete {
                let missing: Vec<&str> = report
                    .fields
                    .iter()
                    .filter(|field| !field.present)
                    .map(|field| field.label.as_str())
                    .collect();
                self.queue_automated_email(
                    "application.dck_incomplete",
                    candidate.email.clone(),
                    "Lengkapi data lamaran Anda",
                    &format!(
                        "Halo {}, lamaran Anda untuk {} sudah kami terima. Mohon lengkapi data berikut: {}. Terima kasih.",
                        candidate.full_name,
                        job.title,
                        missing.join(", ")
                    ),
                );
            }
            outcome.imported += 1;
            outcome.application_ids.push(application.id);
        }
        Ok(outcome)
    }

    /// DCK auto-fill: deterministic offline parse of the candidate's CV
    /// text fills ONLY the profile fields that are currently missing
    /// (never overwrites operator-entered data). No model call.
    pub fn autofill_candidate_profile(
        &mut self,
        application_id: ApplicationId,
    ) -> AppResult<Candidate> {
        let now = UtcInstant::now();
        self.require_hr_active_pub()?;
        let (_, mut candidate, _) = self.fad_and_candidate(application_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; CV processing is blocked",
            )));
        }
        let document_id = candidate.document_ids.first().copied().ok_or_else(|| {
            AppError::Domain(DomainError::validation(
                "E_DOCUMENT_REQUIRED",
                "the candidate has no CV document to auto-fill from",
            ))
        })?;
        let document = self.store().document(document_id)?;
        let path = self.store().document_path(document_id)?;
        let bytes = self.verified_document_bytes(&document, &path)?;
        let text = documents_text::extract_text(&document.filename, &bytes)
            .map_err(|error| AppError::Agent(error.to_string()))?;
        let profile = parse_cv_profile(&text);
        let mut filled: Vec<&'static str> = Vec::new();
        let mut fill = |slot: &mut Option<String>, value: Option<String>, name: &'static str| {
            if slot
                .as_deref()
                .is_none_or(|current| current.trim().is_empty())
                && let Some(value) = value
                && !value.trim().is_empty()
            {
                *slot = Some(value);
                filled.push(name);
            }
        };
        fill(&mut candidate.email, profile.email, "email");
        fill(&mut candidate.phone, profile.phone, "phone");
        fill(&mut candidate.major, profile.major, "major");
        fill(&mut candidate.university, profile.university, "university");
        fill(
            &mut candidate.accreditation,
            profile.accreditation,
            "accreditation",
        );
        fill(&mut candidate.address, profile.address, "address");
        if candidate.gpa_centi.is_none()
            && let Some(value) = profile.gpa_centi
        {
            candidate.gpa_centi = Some(value);
            filled.push("gpa");
        }
        if candidate.experience_months.is_none()
            && let Some(value) = profile.experience_months
        {
            candidate.experience_months = Some(value);
            filled.push("experience");
        }
        let actor = self.require_hr_active_pub()?.actor();
        let candidate_for_tx = candidate.clone();
        let filled_log = filled.clone();
        let subject_id = candidate.id.to_string();
        self.store_mut().transact(|tx| {
            tx.save_candidate(&candidate_for_tx)?;
            tx.append_audit(
                &actor,
                "candidate.profile_autofilled",
                "candidate",
                &subject_id,
                serde_json::json!({
                    "application_id": application_id.to_string(),
                    "document_id": document_id.to_string(),
                    "fields": filled_log,
                    "extractor": "cv-profile-offline-v1",
                }),
                now,
            )?;
            Ok(())
        })?;
        Ok(candidate)
    }

    /// Draft a completeness-reminder message listing the candidate's
    /// missing DCK fields (manual send stays with HR; the message is a
    /// draft only). Channel is chosen by the operator.
    pub fn draft_dck_reminder(
        &mut self,
        application_id: ApplicationId,
        channel: MessageChannel,
    ) -> AppResult<CandidateMessage> {
        self.require_hr_active_pub()?;
        let (application, candidate, _) = self.fad_and_candidate(application_id)?;
        let report = dck_completeness(&candidate, !candidate.document_ids.is_empty());
        if report.complete {
            return Err(AppError::Domain(DomainError::validation(
                "E_DCK_COMPLETE",
                "the candidate's data is already complete; no completeness reminder is needed",
            )));
        }
        let missing: Vec<&str> = report
            .fields
            .iter()
            .filter(|field| !field.present)
            .map(|field| field.label.as_str())
            .collect();
        let body = format!(
            "Halo {}, untuk melengkapi data lamaran Anda, mohon lengkapi: {}. Terima kasih.",
            candidate.full_name,
            missing.join(", ")
        );
        self.draft_message(
            candidate.id,
            Some(application.id),
            MessageKind::Update,
            channel,
            Some("Lengkapi data lamaran".to_owned()),
            &body,
        )
    }

    /// Read + parse a career-web export file from a dialog-approved path.
    pub fn import_web_applications_from_path(
        &mut self,
        path: impl AsRef<std::path::Path>,
    ) -> AppResult<WebImportOutcome> {
        let metadata =
            std::fs::metadata(path.as_ref()).map_err(|e| AppError::Export(e.to_string()))?;
        if metadata.len() > 32 * 1024 * 1024 {
            return Err(AppError::Domain(DomainError::validation(
                "E_WEB_IMPORT",
                "the web application file exceeds 32 MB",
            )));
        }
        let bytes = std::fs::read(path.as_ref()).map_err(|e| AppError::Export(e.to_string()))?;
        let file: WebApplicationImportFile = serde_json::from_slice(&bytes)
            .map_err(|e| AppError::Export(format!("parse web applications: {e}")))?;
        if file.format != WEB_APPLICATIONS_FORMAT {
            return Err(AppError::Domain(DomainError::validation(
                "E_WEB_IMPORT",
                format!("not a {WEB_APPLICATIONS_FORMAT} export file"),
            )));
        }
        self.import_web_applications(file.applications)
    }
}

// ---------------------------------------------------------------------------
// Job-board syndication export (Wave 2 wiring of the core feed generators):
// only Open, unexpired jobs are emitted; expiry comes from jobs.expires_on.

/// Write shape for `export_job_board_feed` (desktop command).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JobBoardExportInput {
    /// `indeed_xml` | `generic_json` | `rss` | `json_ld`.
    pub board_kind: String,
    pub company_name: String,
    pub apply_base_url: String,
    pub source_tag: String,
}

/// One generated feed payload, ready to hand to the board (or a file).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JobBoardExportView {
    pub payload: String,
    pub format: String,
    pub source_tag: String,
    pub count: usize,
    pub generated_at: UtcInstant,
}

impl AppService {
    pub fn export_job_board_feed(
        &mut self,
        input: JobBoardExportInput,
    ) -> AppResult<JobBoardExportView> {
        self.require_hr_active_pub()?;
        let kind = input.board_kind.trim();
        if !matches!(kind, "indeed_xml" | "generic_json" | "rss" | "json_ld") {
            return Err(AppError::Domain(DomainError::validation(
                "E_BOARD_KIND",
                "board kind must be indeed_xml, generic_json, rss, or json_ld",
            )));
        }
        let jobs = self.store.list_jobs()?;
        let generated_at = UtcInstant::now();
        let mut config = JobBoardConfig::new(
            input.apply_base_url.clone(),
            input.source_tag.clone(),
            generated_at,
        );
        for job in &jobs {
            if let Some(expires_on) = job.expires_on {
                config = config.with_job_expiry(job.id, expires_on);
            }
        }
        let count = eligible_syndication_jobs(&jobs, &config).len();
        let format = kind.to_owned();
        let payload = match kind {
            "indeed_xml" => indeed_xml_feed(&jobs, &input.company_name, &config)?,
            "generic_json" => job_board_json_feed(&jobs, &input.company_name, &config)?,
            "rss" => rss_feed(&jobs, &input.company_name, &config)?,
            _ => job_postings_json_ld(&jobs, &input.company_name, &config)?,
        };
        Ok(JobBoardExportView {
            payload,
            format,
            source_tag: input.source_tag,
            count,
            generated_at,
        })
    }
}
