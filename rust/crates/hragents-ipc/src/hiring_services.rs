//! Hiring workflow services: scheduling, offers, messaging, feedback.
//!
//! Same pattern as growth_services: session/audit/store rules shared with the
//! core AppService. Every consequential transition is named and audited.

use super::{AppError, AppResult, AppService, EvaluationView};
use hragents_agents::provider::ProviderExtractor;
use hragents_agents::{ExtractionRequest, Extractor, KeywordExtractor, documents_text};
use hragents_core::compensation::Compensation;
use hragents_core::error::DomainError;
use hragents_core::hiring::{Evaluation, Rubric, evaluate_policy};
use hragents_core::hiring_comms::{
    CandidateMessage, FeedbackReport, InterviewSlot, MessageChannel, MessageKind, MessageTemplate,
    Offer, ScheduleProposal,
};
use hragents_core::ids::{
    ApplicationId, CandidateId, ContractId, DocumentId, MessageId, MessageTemplateId, OfferId,
    ScheduleId,
};
use hragents_core::money::Money;
use hragents_core::people::{
    Contract, ContractKind, ContractStatus, Document, DocumentOwnerType, OnboardingPlan,
};
use hragents_core::time::{BusinessDate, UtcInstant};
use sha2::{Digest, Sha256};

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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
        let application = self.store().application(application_id)?;
        if application.stage != hragents_core::hiring::ApplicationStage::Offer {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_STAGE",
                "move the application to the offer stage before drafting an offer",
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
        let mut offer = Offer::draft(
            application_id,
            position_title,
            salary_sen.map(Money::from_sen),
            start_date,
            expires_on,
            note,
            now,
        )?;
        offer.created_by = Some(self.require_active_pub()?.operator_id);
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
        let approver_id = self.require_reauth_pub()?.operator_id;
        let mut offer = self.offer(id)?;
        // Separation of duties (mirrors decide_approval/decide_leave):
        // the operator who drafted the offer may not approve it while a
        // second active operator account exists. Single-operator installs
        // stay usable (the reauth + audit receipt still name the actor).
        if offer.created_by == Some(approver_id) {
            let another_active = self
                .store()
                .list_operators()?
                .iter()
                .any(|operator| operator.active && operator.id != approver_id);
            if another_active {
                return Err(AppError::Domain(DomainError::conflict(
                    "E_SELF_APPROVAL",
                    "the operator who drafted this offer cannot approve it while another operator account exists; sign in as a second operator to approve",
                )));
            }
        }
        // Consent withdrawn after drafting must stop approval too:
        // `send_offer` already refuses, and approval must not be the
        // ungated step in between.
        let application = self.store().application(offer.application_id)?;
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
        self.require_active_pub()?;
        let mut offer = self.offer(id)?;
        let application = self.store().application(offer.application_id)?;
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
        self.transact_audit(
            "offer.sent",
            "offer",
            &subject_id,
            serde_json::json!({}),
            now,
            |tx| {
                tx.save_offer(&offer)?;
                Ok(offer.clone())
            },
        )
    }

    /// Render and store the offer letter as an encrypted candidate document.
    /// Draft offers cannot produce a letter; approval is the named gate.
    pub fn generate_offer_letter(&mut self, id: OfferId) -> AppResult<Document> {
        let now = UtcInstant::now();
        self.require_active_pub()?;
        let mut offer = self.offer(id)?;
        if !matches!(
            offer.status,
            hragents_core::hiring_comms::OfferStatus::Approved
                | hragents_core::hiring_comms::OfferStatus::Sent
        ) {
            return Err(AppError::Domain(DomainError::conflict(
                "E_OFFER_LETTER_STATE",
                "approve the offer before generating its letter",
            )));
        }
        let application = self.store().application(offer.application_id)?;
        let candidate = self.store().candidate(application.candidate_id)?;
        if !candidate.consent.permits_processing() {
            return Err(AppError::Domain(DomainError::validation(
                "E_CONSENT_REQUIRED",
                "consent is not granted; generating an offer letter is blocked",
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
        self.require_active_pub()?;
        if !consent {
            return Err(AppError::Domain(DomainError::validation(
                "E_SIGNATURE_CONSENT",
                "the candidate must confirm that they accept the offer",
            )));
        }
        let actor = self.require_active_pub()?.actor();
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
        let subject_id = offer.id.to_string();
        let application_id = offer.application_id.to_string();
        self.store_mut().transact(|tx| {
            tx.save_offer(&offer)?;
            tx.save_application(&application)?;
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
        self.require_active_pub()?;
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
                        existing.hire_date == offer.start_date.unwrap_or_else(BusinessDate::today)
                            && existing.job_title == job_title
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
        let operator_name = self.require_active_pub()?.operator_name.clone();
        let actor = self.require_active_pub()?.actor();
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        self.require_reauth_pub()?;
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
        self.require_active_pub()?;
        let mut message = self.message(id)?;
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        self.require_active_pub()?;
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
        let actor = self.require_active_pub()?.actor();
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
        self.require_active_pub()?;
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
        let actor = self.require_active_pub()?.actor();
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
