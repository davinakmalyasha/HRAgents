//! Tauri commands for hiring workflows: scheduling, offers, messaging,
//! feedback, psychotest provider settings, candidate-interview invites,
//! job-board feeds, and the candidate packet export.

use super::{AppState, CmdResult, parse_id, with_service, with_service_blocking};
use hragents_core::hiring::Application;
use hragents_core::hiring_comms::{
    CandidateMessage, FeedbackReport, InterviewSlot, MessageChannel, MessageKind, MessageTemplate,
    Offer, ScheduleProposal,
};
use hragents_core::ids::{
    ApplicationId, CandidateId, MessageId, MessageTemplateId, OfferId, ScheduleId,
};
use hragents_core::time::BusinessDate;
use hragents_ipc::{
    CandidateInterviewInput, CandidateInterviewInviteView, CandidateInterviewView,
    CandidatePacketExport, JobBoardExportInput, JobBoardExportView, PsychProviderConfigInput,
    PsychProviderConfigView, SaveMessageTemplateInput,
};
use tauri::State;

#[tauri::command(rename_all = "snake_case")]
pub fn export_job_board_feed(
    state: State<'_, AppState>,
    board_kind: String,
    company_name: String,
    apply_base_url: String,
    source_tag: String,
) -> CmdResult<JobBoardExportView> {
    with_service(&state, |service| {
        service.export_job_board_feed(JobBoardExportInput {
            board_kind,
            company_name,
            apply_base_url,
            source_tag,
        })
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn export_candidate_packet(
    state: State<'_, AppState>,
    candidate_id: String,
) -> CmdResult<CandidatePacketExport> {
    let candidate_id: CandidateId = parse_id(&candidate_id)?;
    with_service(&state, |service| {
        service.export_candidate_packet(candidate_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn propose_schedule(
    state: State<'_, AppState>,
    application_id: String,
    slots: Vec<InterviewSlot>,
) -> CmdResult<ScheduleProposal> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.propose_schedule(application_id, slots)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn confirm_schedule(
    state: State<'_, AppState>,
    proposal_id: String,
    index: usize,
) -> CmdResult<ScheduleProposal> {
    let proposal_id: ScheduleId = parse_id(&proposal_id)?;
    with_service(&state, |service| {
        service.confirm_schedule(proposal_id, index)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn decline_schedule(
    state: State<'_, AppState>,
    proposal_id: String,
    reason: String,
) -> CmdResult<ScheduleProposal> {
    let proposal_id: ScheduleId = parse_id(&proposal_id)?;
    with_service(&state, |service| {
        service.decline_schedule(proposal_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_schedule_proposals(
    state: State<'_, AppState>,
    application_id: Option<String>,
) -> CmdResult<Vec<ScheduleProposal>> {
    let application_id = application_id
        .as_deref()
        .map(parse_id::<ApplicationId>)
        .transpose()?;
    with_service(&state, |service| {
        service.list_schedule_proposals(application_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_offer(
    state: State<'_, AppState>,
    application_id: String,
    position_title: String,
    salary_sen: Option<i64>,
    start_date: Option<BusinessDate>,
    expires_on: Option<BusinessDate>,
    note: Option<String>,
) -> CmdResult<Offer> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.create_offer_with_note(
            application_id,
            &position_title,
            salary_sen,
            start_date,
            expires_on,
            note,
        )
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn approve_offer(state: State<'_, AppState>, offer_id: String) -> CmdResult<Offer> {
    let offer_id: OfferId = parse_id(&offer_id)?;
    with_service(&state, |service| service.approve_offer(offer_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn send_offer(state: State<'_, AppState>, offer_id: String) -> CmdResult<Offer> {
    let offer_id: OfferId = parse_id(&offer_id)?;
    with_service(&state, |service| service.send_offer(offer_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn generate_offer_letter(
    state: State<'_, AppState>,
    offer_id: String,
) -> CmdResult<hragents_core::people::Document> {
    let offer_id: OfferId = parse_id(&offer_id)?;
    with_service(&state, |service| service.generate_offer_letter(offer_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn sign_and_accept_offer(
    state: State<'_, AppState>,
    offer_id: String,
    signer_name: String,
    consent: bool,
) -> CmdResult<Offer> {
    let offer_id: OfferId = parse_id(&offer_id)?;
    with_service(&state, |service| {
        service.sign_and_accept_offer(offer_id, &signer_name, consent)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn onboard_accepted_offer(
    state: State<'_, AppState>,
    offer_id: String,
) -> CmdResult<hragents_core::people::Employee> {
    let offer_id: OfferId = parse_id(&offer_id)?;
    with_service(&state, |service| service.onboard_accepted_offer(offer_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn decline_offer(
    state: State<'_, AppState>,
    offer_id: String,
    reason: String,
) -> CmdResult<Offer> {
    let offer_id: OfferId = parse_id(&offer_id)?;
    with_service(&state, |service| service.decline_offer(offer_id, &reason))
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_offers(
    state: State<'_, AppState>,
    application_id: Option<String>,
) -> CmdResult<Vec<Offer>> {
    let application_id = application_id
        .as_deref()
        .map(parse_id::<ApplicationId>)
        .transpose()?;
    with_service(&state, |service| service.list_offers(application_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn draft_message(
    state: State<'_, AppState>,
    candidate_id: String,
    application_id: Option<String>,
    kind: MessageKind,
    channel: MessageChannel,
    subject: Option<String>,
    body: String,
) -> CmdResult<CandidateMessage> {
    let candidate_id: CandidateId = parse_id(&candidate_id)?;
    let application_id = application_id
        .as_deref()
        .map(parse_id::<ApplicationId>)
        .transpose()?;
    with_service(&state, |service| {
        service.draft_message(candidate_id, application_id, kind, channel, subject, &body)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn autofill_candidate_profile(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<hragents_core::hiring::Candidate> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.autofill_candidate_profile(application_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn draft_dck_reminder(
    state: State<'_, AppState>,
    application_id: String,
    channel: MessageChannel,
) -> CmdResult<CandidateMessage> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.draft_dck_reminder(application_id, channel)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_message_templates(state: State<'_, AppState>) -> CmdResult<Vec<MessageTemplate>> {
    with_service(&state, |service| service.list_message_templates())
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_message_template(
    state: State<'_, AppState>,
    input: SaveMessageTemplateInput,
) -> CmdResult<MessageTemplate> {
    with_service(&state, |service| service.save_message_template(input))
}

#[tauri::command(rename_all = "snake_case")]
pub fn delete_message_template(state: State<'_, AppState>, template_id: String) -> CmdResult<()> {
    let template_id: MessageTemplateId = parse_id(&template_id)?;
    with_service(&state, |service| {
        service.delete_message_template(template_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn queue_message(
    state: State<'_, AppState>,
    message_id: String,
) -> CmdResult<CandidateMessage> {
    let message_id: MessageId = parse_id(&message_id)?;
    with_service(&state, |service| service.queue_message(message_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn mark_message_sent(
    state: State<'_, AppState>,
    message_id: String,
) -> CmdResult<CandidateMessage> {
    let message_id: MessageId = parse_id(&message_id)?;
    with_service(&state, |service| service.mark_message_sent(message_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn cancel_message(
    state: State<'_, AppState>,
    message_id: String,
    reason: String,
) -> CmdResult<CandidateMessage> {
    let message_id: MessageId = parse_id(&message_id)?;
    with_service(&state, |service| {
        service.cancel_message(message_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn record_inbound_reply(
    state: State<'_, AppState>,
    candidate_id: String,
    application_id: Option<String>,
    body: String,
) -> CmdResult<CandidateMessage> {
    let candidate_id: CandidateId = parse_id(&candidate_id)?;
    let application_id = application_id
        .as_deref()
        .map(parse_id::<ApplicationId>)
        .transpose()?;
    with_service(&state, |service| {
        service.record_inbound_reply(candidate_id, application_id, &body)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_messages(
    state: State<'_, AppState>,
    application_id: Option<String>,
) -> CmdResult<Vec<CandidateMessage>> {
    let application_id = application_id
        .as_deref()
        .map(parse_id::<ApplicationId>)
        .transpose()?;
    with_service(&state, |service| service.list_messages(application_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn generate_feedback(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<FeedbackReport> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| service.generate_feedback(application_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn feedback_for(
    state: State<'_, AppState>,
    application_id: String,
) -> CmdResult<Option<FeedbackReport>> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| service.feedback_for(application_id))
}

#[tauri::command(rename_all = "snake_case")]
pub fn withdraw_application(
    state: State<'_, AppState>,
    application_id: String,
    reason: String,
) -> CmdResult<Application> {
    let application_id: ApplicationId = parse_id(&application_id)?;
    with_service(&state, |service| {
        service.withdraw_application(application_id, &reason)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn psych_provider_config(state: State<'_, AppState>) -> CmdResult<PsychProviderConfigView> {
    with_service(&state, |service| service.psych_provider_config())
}

#[tauri::command(rename_all = "snake_case")]
pub fn save_psych_provider_config(
    state: State<'_, AppState>,
    input: PsychProviderConfigInput,
) -> CmdResult<PsychProviderConfigView> {
    with_service(&state, |service| service.save_psych_provider_config(input))
}

#[tauri::command(rename_all = "snake_case")]
pub fn create_candidate_interview(
    state: State<'_, AppState>,
    input: CandidateInterviewInput,
) -> CmdResult<CandidateInterviewView> {
    with_service(&state, |service| service.create_candidate_interview(input))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn approve_candidate_interview(
    state: State<'_, AppState>,
    session_id: String,
) -> CmdResult<CandidateInterviewView> {
    with_service_blocking(&state, move |service| {
        service.approve_candidate_interview(&session_id)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub fn send_candidate_interview(
    state: State<'_, AppState>,
    session_id: String,
) -> CmdResult<CandidateInterviewInviteView> {
    with_service(&state, |service| {
        service.send_candidate_interview(&session_id)
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn list_candidate_interviews(
    state: State<'_, AppState>,
    application_id: Option<String>,
) -> CmdResult<Vec<CandidateInterviewView>> {
    with_service(&state, |service| {
        service.list_candidate_interviews(application_id.as_deref())
    })
}

#[tauri::command(rename_all = "snake_case")]
pub fn mark_candidate_interview_reviewed(
    state: State<'_, AppState>,
    session_id: String,
) -> CmdResult<CandidateInterviewView> {
    with_service(&state, |service| {
        service.mark_candidate_interview_reviewed(&session_id)
    })
}
