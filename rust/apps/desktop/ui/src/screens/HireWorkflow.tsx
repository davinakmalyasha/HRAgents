import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  CalendarDays,
  CheckCircle2,
  ClipboardCopy,
  Download,
  FileText,
  Mail,
  MessageCircle,
  Plus,
  Send,
  Wallet as WalletIcon,
  XCircle,
} from "lucide-react";
import { loadDocumentBytes } from "./Documents";
import { businessToday, command, downloadBase64, downloadText, formatDate, formatDateTime, formatIdr } from "../api";
import type {
  Application,
  ApprovalRequest,
  Assessment,
  Candidate,
  CandidateInterviewInput,
  CandidateInterviewInviteView,
  CandidateInterviewView,
  CandidateMessage,
  CandidatePacketExport,
  DckReport,
  Document,
  Employee,
  FadReport,
  FeedbackReport,
  FinalReviewInput,
  InterviewSlot,
  JobBoardExportView,
  MessageTemplate,
  MessagingConfigView,
  Offer,
  RecommendationView,
  RecordAssessmentInput,
  ScheduleProposal,
} from "../types";
import { ConfirmDialog, ErrorBox, Field, Modal, ReasonDialog, StatusPill, errorMessage, PasswordField, useToast } from "../components/ui";
import { useT } from "../i18n";
import { useStatusLabel } from "../status";

/** Candidate consent for an application, shared under the same
 *  ["candidate", id] key the offer panel already uses. Most hiring
 *  mutations refuse unless consent is granted, so panels gate on this
 *  instead of mounting an enabled form that always fails. */
function useCandidateForApplication(application: Application) {
  return useQuery({
    queryKey: ["candidate", application.candidate_id],
    queryFn: () => command<Candidate>("candidate", { candidate_id: application.candidate_id }),
  });
}

function message(caught: unknown): string {
  return errorMessage(caught);
}

function toLocalInput(instant: string): string {
  const date = new Date(instant);
  if (Number.isNaN(date.getTime())) return "";
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

// ---------------------------------------------------------------------------
// Scheduling
// ---------------------------------------------------------------------------

export function ScheduleSection({
  application,
  onError,
  openSignal = 0,
  readOnly = false,
}: {
  application: Application;
  onError: (error: string | null) => void;
  readOnly?: boolean;
  openSignal?: number;
}) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [declineFor, setDeclineFor] = useState<ScheduleProposal | null>(null);
  const candidateQuery = useCandidateForApplication(application);
  const consentGranted = candidateQuery.data?.consent === "granted";

  // The "Schedule" button in the application header opens this dialog.
  useEffect(() => {
    if (openSignal > 0) setOpen(true);
  }, [openSignal]);

  const proposals = useQuery({
    queryKey: ["schedules", application.id],
    queryFn: () =>
      command<ScheduleProposal[]>("list_schedule_proposals", {
        application_id: application.id,
      }),
  });

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["schedules", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  async function act(action: () => Promise<unknown>) {
    if (readOnly) { onError(t("role_readonly_note")); return; }
    if (busy) return;
    setBusy(true);
    onError(null);
    try {
      await action();
      await refresh();
      toast.ok(t("ui_action_done"));
    } catch (caught) {
      onError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const list = proposals.data ?? [];
  const consentTitle = t("hire_consent_status", { status: candidateQuery.data?.consent ?? "pending" });

  return (
    <div aria-busy={busy || proposals.isLoading}>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("schedule_interviews")} <span className="pill">{list.length}</span>
        </div>
        <button
          className="btn sm"
          disabled={busy || readOnly || !consentGranted}
          title={readOnly ? t("role_readonly_note") : !consentGranted ? consentTitle : undefined}
          onClick={() => setOpen(true)}
        >
          <CalendarDays size={13} /> {t("schedule_propose")}
        </button>
      </div>
      {proposals.isLoading ? (
        <div className="small muted" aria-busy="true">{t("common_loading")}</div>
      ) : proposals.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(proposals.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void proposals.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : list.length === 0 ? (
        <div className="small muted">{t("schedule_none")}</div>
      ) : (
        <div className="grid" style={{ gap: 8 }}>
          {list.map((proposal) => (
            <div className="card card-pad" key={proposal.id}>
              <div className="row" style={{ justifyContent: "space-between" }}>
                <StatusPill
                  tone={
                    proposal.status === "confirmed"
                      ? "ok"
                      : proposal.status === "proposed"
                        ? "info"
                        : "neutral"
                  }
                  label={proposal.status}
                />
                <span className="small faint">{formatDateTime(proposal.created_at)}</span>
              </div>
              <div className="grid" style={{ gap: 6, marginTop: 8 }}>
                {proposal.slots.map((slot, index) => (
                  <div className="row small" key={`${proposal.id}-${index}`} style={{ gap: 8 }}>
                    <span style={{ fontWeight: 550 }}>
                      {formatDateTime(slot.starts_at)} · {slot.duration_minutes} min · {slot.mode}
                      {slot.location ? ` · ${slot.location}` : ""}
                    </span>
                    {proposal.status === "proposed" ? (
                      <button
                        className="btn sm"
                        disabled={busy || readOnly || !consentGranted}
                        title={!consentGranted ? consentTitle : undefined}
                        onClick={() =>
                          act(() => command("confirm_schedule", { proposal_id: proposal.id, index }))
                        }
                      >
                        {t("schedule_confirm_slot")}
                      </button>
                    ) : null}
                    {proposal.status === "confirmed" && proposal.confirmed_index === index ? (
                      <>
                        <StatusPill tone="ok" label={t("schedule_confirmed")} />
                        <button
                          className="btn sm"
                          disabled={busy}
                          onClick={() =>
                            act(async () => {
                              const ics = await command<string>("interview_ics", { proposal_id: proposal.id });
                              downloadText(`interview-${proposal.id.slice(0, 8)}.ics`, ics, "text/calendar");
                            })
                          }
                        >
                          <CalendarDays size={13} /> {t("schedule_calendar")}
                        </button>
                      </>
                    ) : null}
                  </div>
                ))}
              </div>
              {proposal.status === "proposed" ? (
                <div className="row" style={{ marginTop: 8 }}>
                  <button className="btn sm" disabled={busy} onClick={() => setDeclineFor(proposal)}>
                    {t("schedule_decline")}
                  </button>
                </div>
              ) : null}
            </div>
          ))}
        </div>
      )}
      {declineFor ? (
        <ReasonDialog
          title={t("schedule_decline_title")}
          confirmLabel={t("schedule_decline")}
          danger
          minLength={5}
          onClose={() => setDeclineFor(null)}
          onSubmit={async (reason) => {
            await command("decline_schedule", { proposal_id: declineFor.id, reason });
            await refresh();
            toast.ok(t("ui_action_done"));
          }}
        />
      ) : null}
      {open ? (
        <ScheduleDialog
          application={application}
          onClose={() => setOpen(false)}
          onProposed={async () => {
            setOpen(false);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      <div style={{ marginTop: 18, paddingTop: 14, borderTop: "1px solid var(--line)" }}>
        <CandidateInterviewSection
          application={application}
          readOnly={readOnly}
          onError={onError}
        />
      </div>
    </div>
  );
}

function ScheduleDialog({
  application,
  onClose,
  onProposed,
  onError,
}: {
  application: Application;
  onClose: () => void;
  onProposed: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const defaultStart = (offsetDays: number) => {
    // Anchor to the business calendar (Asia/Jakarta), not the host
    // clock: a UTC host would otherwise propose yesterday-evening slots.
    const [year, month, day] = businessToday().split("-").map(Number);
    const date = new Date(year, month - 1, day + offsetDays, 10, 0, 0);
    return toLocalInput(date.toISOString());
  };
  type SlotDraft = { startsAt: string; duration: string; mode: InterviewSlot["mode"]; location: string };
  const [slots, setSlots] = useState<SlotDraft[]>([
    { startsAt: defaultStart(2), duration: "60", mode: "remote", location: "" },
  ]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function updateSlot(index: number, patch: Partial<SlotDraft>) {
    setSlots((current) => current.map((slot, i) => (i === index ? { ...slot, ...patch } : slot)));
  }

  const durationInvalid = slots.some((slot) => {
    const minutes = Number(slot.duration);
    return !Number.isFinite(minutes) || minutes < 15 || minutes > 480;
  });
  const locationMissing = slots.some((slot) => slot.mode === "onsite" && !slot.location.trim());

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const valid = slots.filter((slot) => slot.startsAt);
      if (valid.length === 0) throw new Error(t("schedule_at_least_one"));
      if (durationInvalid) throw new Error(`${t("schedule_duration")}: 15–480`);
      if (locationMissing) throw new Error(t("schedule_location_hint"));
      await command("propose_schedule", {
        application_id: application.id,
        slots: valid.map((slot) => ({
          starts_at: new Date(slot.startsAt).toISOString(),
          duration_minutes: Number(slot.duration),
          mode: slot.mode,
          location: slot.mode === "onsite" ? slot.location || null : null,
        })),
      });
      await onProposed();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("schedule_dialog_title")}
      subtitle={t("schedule_dialog_subtitle")}
      onClose={() => { if (!busy) onClose(); }}
      wide
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>{t("cancel")}</button>
          <button className="btn primary" form="schedule-form" type="submit" disabled={busy || durationInvalid || locationMissing || slots.some((slot) => !slot.startsAt)}>
            {busy ? t("schedule_proposing") : t("schedule_propose_slot")}
          </button>
        </>
      }
    >
      <form id="schedule-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        {slots.map((slot, index) => (
          <div key={index} className="card card-pad" style={{ display: "grid", gap: 10 }}>
            <div className="row" style={{ justifyContent: "space-between" }}>
              <span className="small faint">{t("schedule_option", { n: index + 1 })}</span>
              {slots.length > 1 ? (
                <button
                  className="btn ghost sm"
                  type="button"
                  disabled={busy}
                  onClick={() => setSlots((current) => current.filter((_, i) => i !== index))}
                >
                  {t("schedule_remove_option")}
                </button>
              ) : null}
            </div>
            <div className="form-grid">
              <Field label={t("schedule_starts_at")} span>
                <input
                  type="datetime-local"
                  value={slot.startsAt}
                  onChange={(event) => updateSlot(index, { startsAt: event.target.value })}
                  disabled={busy}
                  required
                />
              </Field>
              <Field label={t("schedule_duration")}>
                <input
                  type="number"
                  min="15"
                  max="480"
                  value={slot.duration}
                  disabled={busy}
                  onChange={(event) => updateSlot(index, { duration: event.target.value })}
                />
              </Field>
              <Field label={t("schedule_mode")}>
                <select value={slot.mode} disabled={busy} onChange={(event) => updateSlot(index, { mode: event.target.value as InterviewSlot["mode"] })}>
                  <option value="remote">{t("schedule_remote")}</option>
                  <option value="onsite">{t("schedule_onsite")}</option>
                  <option value="phone">{t("schedule_phone")}</option>
                </select>
              </Field>
              {slot.mode === "onsite" ? (
                <Field label={t("schedule_location")} span hint={t("schedule_location_hint")}>
                  <input value={slot.location} disabled={busy} onChange={(event) => updateSlot(index, { location: event.target.value })} placeholder={t("schedule_location_placeholder")} />
                </Field>
              ) : null}
            </div>
          </div>
        ))}
        <div>
          <button
            className="btn sm"
            type="button"
            disabled={busy || slots.length >= 5}
            onClick={() =>
              setSlots((current) => [
                ...current,
                { startsAt: defaultStart(2 + current.length), duration: "60", mode: "remote", location: "" },
              ])
            }
          >
            {t("schedule_add_option")}
          </button>
        </div>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

// ---------------------------------------------------------------------------
// Offers
// ---------------------------------------------------------------------------

export function OfferSection({
  application,
  jobTitle,
  jobMeta = "",
  jobStatus,
  onError,
  readOnly = false,
}: {
  application: Application;
  jobTitle: string;
  jobMeta?: string;
  jobStatus?: string;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const toast = useToast();
  const statusLabel = useStatusLabel();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [approveFor, setApproveFor] = useState<Offer | null>(null);
  const [signFor, setSignFor] = useState<Offer | null>(null);
  const [declineFor, setDeclineFor] = useState<Offer | null>(null);
  const [onboardFor, setOnboardFor] = useState<Offer | null>(null);
  const [sendFor, setSendFor] = useState<Offer | null>(null);
  const [busy, setBusy] = useState(false);
  const [hired, setHired] = useState<{ offerId: string; name: string } | null>(null);

  const offers = useQuery({
    queryKey: ["offers", application.id],
    queryFn: () => command<Offer[]>("list_offers", { application_id: application.id }),
  });

  const candidateQuery = useQuery({
    queryKey: ["candidate", application.candidate_id],
    queryFn: () => command<Candidate>("candidate", { candidate_id: application.candidate_id }),
  });
  const candidateName = candidateQuery.data?.full_name ?? "";
  // D4E gate mirror: the backend refuses a draft unless the latest
  // (newest-first) final review passed. Same query key the final-review
  // panel uses, so recording a review refreshes this gate for free.
  const assessments = useQuery({
    queryKey: ["assessments", application.id],
    queryFn: () => command<Assessment[]>("assessments_for", { application_id: application.id }),
  });
  const d4ePassed =
    (assessments.data ?? []).find((item) => item.kind === "final_review")?.passed_standard === true;
  const consentGranted = candidateQuery.data?.consent === "granted";

  async function downloadLetterFor(offer: Offer) {
    if (!offer.letter_document_id) return;
    const docs = await command<Document[]>("list_documents", {
      owner_type: "candidate",
      owner_id: application.candidate_id,
    });
    const doc = docs.find((item) => item.id === offer.letter_document_id);
    if (!doc) throw new Error(t("offer_letter_not_found"));
    const bytes = await loadDocumentBytes(doc);
    const blob = new Blob([bytes.slice().buffer as ArrayBuffer], { type: doc.mime_type });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = doc.filename;
    anchor.click();
    window.setTimeout(() => URL.revokeObjectURL(url), 5000);
  }

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["offers", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
      queryClient.invalidateQueries({ queryKey: ["applications"] }),
    ]);
  }

  async function act(action: () => Promise<unknown>, announce = true) {
    if (readOnly) { onError(t("role_readonly_note")); return; }
    if (busy) return;
    setBusy(true);
    onError(null);
    try {
      await action();
      await refresh();
      if (announce) toast.ok(t("ui_action_done"));
    } catch (caught) {
      onError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const list = offers.data ?? [];
  const activeOffer = list.find((offer) =>
    ["draft", "approved", "sent"].includes(offer.status),
  );
  // First blocker wins, in backend-check order (stage → job open →
  // active offer → consent → passing D4E), so the explanation names the
  // earliest thing the operator must fix.
  const newOfferBlock: string | undefined = readOnly
    ? t("role_readonly_note")
    : application.stage !== "offer"
      ? t("offer_move_first")
      : jobStatus !== undefined && jobStatus !== "open"
        ? `${t("hire_job_status_label")}: ${statusLabel(jobStatus)}`
        : activeOffer
          ? `${t("offer_title")} · ${statusLabel(activeOffer.status)}`
          : !consentGranted
            ? t("hire_consent_status", { status: candidateQuery.data?.consent ?? "pending" })
            : !d4ePassed
              ? `${t("hire_final_title")} · ${t("hire_pass")}`
              : undefined;

  return (
    <div aria-busy={busy || offers.isLoading}>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("offer_title")} <span className="pill">{list.length}</span>
        </div>
        <button
          className="btn sm"
          disabled={busy || newOfferBlock !== undefined || assessments.isLoading}
          title={newOfferBlock}
          onClick={() => setOpen(true)}
        >
          <WalletIcon size={13} /> {t("offer_new")}
        </button>
      </div>
      {newOfferBlock && application.stage === "offer" && !readOnly ? (
        <div className="small muted" style={{ marginBottom: 8 }}>{newOfferBlock}</div>
      ) : null}
      {offers.isLoading ? (
        <div className="small muted" aria-busy="true">{t("common_loading")}</div>
      ) : offers.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(offers.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void offers.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : list.length === 0 ? (
        <div className="small muted">{t("offer_none")}</div>
      ) : (
        <div className="grid" style={{ gap: 8 }}>
          {list.map((offer) => (
            <div className="card card-pad" key={offer.id}>
              <div className="row" style={{ justifyContent: "space-between" }}>
                <div style={{ fontWeight: 600 }}>
                  {offer.position_title || jobTitle}{" "}
                  {offer.salary_sen != null ? `· ${formatIdr(offer.salary_sen)}` : ""}
                </div>
                <StatusPill
                  tone={
                    offer.status === "accepted"
                      ? "ok"
                      : offer.status === "draft"
                        ? "warn"
                        : offer.status === "declined" || offer.status === "expired"
                          ? "bad"
                          : "info"
                  }
                  label={offer.status}
                />
              </div>
              <div className="small muted" style={{ marginTop: 4 }}>
                {offer.start_date ? t("offer_starts", { date: formatDate(offer.start_date) }) : t("offer_no_start")}
                {offer.expires_on ? ` · ${t("offer_expires", { date: formatDate(offer.expires_on) })}` : ""}
              </div>
              <div className="row" style={{ gap: 6, marginTop: 8 }}>
                {offer.status === "draft" ? (
                  <button className="btn sm primary" disabled={busy} onClick={() => setApproveFor(offer)}>
                    {t("common_approve")}
                  </button>
                ) : null}
                {offer.status === "approved" ? (
                  <button
                    className="btn sm"
                    disabled={busy || (offer.expires_on != null && offer.expires_on < businessToday())}
                    title={offer.expires_on != null && offer.expires_on < businessToday() ? `${t("offer_expires", { date: formatDate(offer.expires_on) })} · ${t("status_expired")}` : undefined}
                    onClick={() => setSendFor(offer)}
                  >
                    {t("offer_mark_sent")}
                  </button>
                ) : null}
                {offer.status === "approved" ? (
                  <button
                    className="btn sm"
                    disabled={busy}
                    onClick={() => act(() => command("generate_offer_letter", { offer_id: offer.id }))}
                  >
                    {offer.letter_document_id ? t("offer_regenerate_letter") : t("offer_generate_letter")}
                  </button>
                ) : null}
                {offer.letter_document_id ? (
                  <>
                    <span className="pill">{t("offer_letter_ready")}</span>
                    <button className="btn sm" disabled={busy} onClick={() => act(() => downloadLetterFor(offer), false)}>
                      <Download size={13} /> {t("offer_download_letter")}
                    </button>
                  </>
                ) : null}
                {offer.status === "sent" ? (
                  <>
                    <button
                      className="btn sm primary"
                      disabled={busy || !offer.letter_document_id || (offer.expires_on != null && offer.expires_on < businessToday())}
                      title={!offer.letter_document_id ? t("offer_sign_needs_letter") : offer.expires_on != null && offer.expires_on < businessToday() ? `${t("offer_expires", { date: formatDate(offer.expires_on) })} · ${t("status_expired")}` : undefined}
                      onClick={() => setSignFor(offer)}
                    >
                      {t("offer_sign")}
                    </button>
                    <button className="btn sm" disabled={busy} onClick={() => setDeclineFor(offer)}>
                      {t("offer_decline")}
                    </button>
                  </>
                ) : null}
                {offer.status === "accepted" ? (
                  <button
                    className="btn sm primary"
                    disabled={busy}
                    onClick={() => setOnboardFor(offer)}
                  >
                    {t("offer_create_employee")}
                  </button>
                ) : null}
              </div>
              {hired?.offerId === offer.id ? <div className="small" style={{ color: "var(--accent)", marginTop: 6 }}>{t("offer_hired", { name: hired.name })}</div> : null}
            </div>
          ))}
        </div>
      )}
      {signFor ? (
        <SignOfferDialog
          offer={signFor}
          candidateName={candidateName}
          onClose={() => setSignFor(null)}
          onSigned={async () => {
            setSignFor(null);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {approveFor ? (
        <ApproveOfferDialog
          offer={approveFor}
          onClose={() => setApproveFor(null)}
          onApproved={async () => {
            setApproveFor(null);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {declineFor ? (
        <ReasonDialog
          title={t("offer_decline_title")}
          body={t("offer_decline_body", { name: declineFor.position_title || jobTitle })}
          confirmLabel={t("offer_decline")}
          danger
          minLength={5}
          onClose={() => setDeclineFor(null)}
          onSubmit={async (reason) => {
            await command("decline_offer", { offer_id: declineFor.id, reason });
            await refresh();
            toast.ok(t("ui_action_done"));
          }}
        />
      ) : null}
      {sendFor ? (
        <ConfirmDialog
          title={t("offer_send_title")}
          body={t("offer_send_body", { name: sendFor.position_title || jobTitle })}
          confirmLabel={t("offer_mark_sent")}
          busy={busy}
          onClose={() => setSendFor(null)}
          onConfirm={() => {
            const offer = sendFor;
            setSendFor(null);
            void act(async () => {
              await command("send_offer", { offer_id: offer.id });
            });
          }}
        />
      ) : null}
      {onboardFor ? (
        <ConfirmDialog
          title={t("offer_onboard_title")}
          body={t("offer_onboard_body", { name: onboardFor.position_title || jobTitle })}
          confirmLabel={t("offer_create_employee")}
          busy={busy}
          onClose={() => setOnboardFor(null)}
          onConfirm={() => {
            const offer = onboardFor;
            setOnboardFor(null);
            void act(async () => {
              const employee = await command<Employee>("onboard_accepted_offer", { offer_id: offer.id });
              setHired({ offerId: offer.id, name: employee.full_name });
              await queryClient.invalidateQueries({ queryKey: ["employees"] });
              await queryClient.invalidateQueries({ queryKey: ["onboarding"] });
            });
          }}
        />
      ) : null}
      {open ? (
        <OfferDialog
          application={application}
          jobTitle={jobTitle}
          jobMeta={jobMeta}
          candidateName={candidateName}
          onClose={() => setOpen(false)}
          onCreated={async () => {
            setOpen(false);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
    </div>
  );
}
function OfferDialog({
  application,
  jobTitle,
  jobMeta = "",
  candidateName = "",
  onClose,
  onCreated,
  onError,
}: {
  application: Application;
  jobTitle: string;
  jobMeta?: string;
  candidateName?: string;
  onClose: () => void;
  onCreated: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const [title, setTitle] = useState(jobTitle);
  const [salary, setSalary] = useState("");
  const [startDate, setStartDate] = useState("");
  const [expiresOn, setExpiresOn] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const salarySen = salary.trim() === "" ? null : Math.round(Number(salary) * 100);
  const salaryInvalid =
    salary.trim() !== "" && (!Number.isFinite(Number(salary)) || Number(salary) < 0);
  const datesInvalid = Boolean(startDate && expiresOn && expiresOn < startDate);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("create_offer", {
        application_id: application.id,
        position_title: title,
        salary_sen: salarySen,
        start_date: startDate || null,
        expires_on: expiresOn || null,
        note: note.trim() || null,
      });
      await onCreated();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("offer_draft_title")}
      subtitle={
        candidateName
          ? `${candidateName}${jobMeta ? ` · ${jobMeta}` : ""}`
          : t("offer_draft_subtitle")
      }
      onClose={() => { if (!busy) onClose(); }}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>{t("cancel")}</button>
          <button className="btn primary" form="offer-form" type="submit" disabled={busy || !title || salaryInvalid || datesInvalid}>
            {busy ? t("common_saving") : t("offer_save_draft")}
          </button>
        </>
      }
    >
      <form id="offer-form" onSubmit={submit} className="form-grid">
        <Field label={t("offer_position")} span>
          <input value={title} onChange={(event) => setTitle(event.target.value)} required />
        </Field>
        <Field label={t("offer_salary")} hint={salaryInvalid ? t("offer_salary_invalid") : salarySen && salarySen > 0 ? t("offer_salary_echo", { amount: formatIdr(salarySen) }) : undefined}>
          <input type="number" min="0" value={salary} onChange={(event) => setSalary(event.target.value)} placeholder="12000000" />
        </Field>
        <Field label={t("offer_start_date")}>
          <input type="date" value={startDate} onChange={(event) => setStartDate(event.target.value)} />
        </Field>
        <Field label={t("offer_expires_on")} hint={datesInvalid ? t("offer_dates_invalid") : undefined}>
          <input type="date" value={expiresOn} onChange={(event) => setExpiresOn(event.target.value)} />
        </Field>
        {salary.trim() === "" ? (
          <div className="notice span-2">
            <WalletIcon size={15} />
            <div>{t("offer_salary_missing_hint")}</div>
          </div>
        ) : null}
        <Field label={t("offer_note")} hint={t("offer_note_hint")} span>
          <textarea value={note} onChange={(event) => setNote(event.target.value)} maxLength={1000} style={{ minHeight: 72 }} />
        </Field>
        {error ? <div className="span-2"><ErrorBox>{error}</ErrorBox></div> : null}
      </form>
    </Modal>
  );
}

function ApproveOfferDialog({
  offer,
  onClose,
  onApproved,
  onError,
}: {
  offer: Offer;
  onClose: () => void;
  onApproved: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      await command("approve_offer", { offer_id: offer.id });
      await onApproved();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("offer_approve_title")}
      subtitle={`${offer.position_title}${offer.salary_sen != null ? ` · ${formatIdr(offer.salary_sen)}` : ""}`}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="approve-offer-form" type="submit" disabled={busy || !password}>
            {busy ? t("offer_approving") : t("common_approve")}
          </button>
        </>
      }
    >
      <form id="approve-offer-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <CheckCircle2 size={15} />
          <div>{t("offer_approve_notice")}</div>
        </div>
        <Field label={t("offboarding_confirm_password")}>
          <PasswordField value={password} onChange={setPassword} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function SignOfferDialog({
  offer,
  candidateName = "",
  onClose,
  onSigned,
  onError,
}: {
  offer: Offer;
  candidateName?: string;
  onClose: () => void;
  onSigned: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const [name, setName] = useState("");
  const [consent, setConsent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Backend parity: the typed name is normalized and must equal the
  // recorded candidate name exactly. Mirror that here so a mismatch is
  // caught inline instead of after a refused submission round-trip.
  const normalizeName = (value: string) =>
    value.split(/\s+/).filter(Boolean).join(" ").toLowerCase();
  const nameMismatch = candidateName !== "" && normalizeName(name) !== normalizeName(candidateName);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (busy || nameMismatch) return;
    setBusy(true);
    setError(null);
    try {
      await command("sign_and_accept_offer", {
        offer_id: offer.id,
        signer_name: name,
        consent,
      });
      await onSigned();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("offer_sign_title")}
      subtitle={`${offer.position_title}${offer.salary_sen != null ? ` · ${formatIdr(offer.salary_sen)}` : ""}`}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="sign-offer-form" type="submit" disabled={busy || !consent || !name.trim() || !candidateName || nameMismatch}>
            {busy ? t("hire_recording") : t("offer_record_acceptance")}
          </button>
        </>
      }
    >
      <form id="sign-offer-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="notice">
          <FileText size={15} />
          <div>
            {t("offer_sign_notice")}
          </div>
        </div>
        <Field
          label={t("offer_legal_name")}
          error={nameMismatch ? `${t("offer_legal_name")} · ${t("status_mismatch")}` : undefined}
        >
          <input value={name} onChange={(event) => setName(event.target.value)} autoFocus required />
        </Field>
        {candidateName ? (
          <div className="small muted">{t("offer_sign_exact_name", { name: candidateName })}</div>
        ) : null}
        <label className="row small" style={{ gap: 8 }}>
          <input type="checkbox" checked={consent} onChange={(event) => setConsent(event.target.checked)} />
          {t("offer_consent")}
        </label>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

// ---------------------------------------------------------------------------
// Messaging
// ---------------------------------------------------------------------------

export function MessageSection({
  application,
  candidate,
  onError,
  openSignal = 0,
  readOnly = false,
}: {
  application: Application;
  candidate: Candidate;
  onError: (error: string | null) => void;
  readOnly?: boolean;
  openSignal?: number;
}) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [replyOpen, setReplyOpen] = useState(false);
  const [queueFor, setQueueFor] = useState<CandidateMessage | null>(null);
  const [cancelFor, setCancelFor] = useState<CandidateMessage | null>(null);
  const [whatsAppFor, setWhatsAppFor] = useState<CandidateMessage | null>(null);
  const [busy, setBusy] = useState(false);

  // The "Draft message" button in the application header opens this dialog.
  useEffect(() => {
    if (openSignal > 0) setOpen(true);
  }, [openSignal]);

  const messages = useQuery({
    queryKey: ["messages", application.id],
    queryFn: () => command<CandidateMessage[]>("list_messages", { application_id: application.id }),
  });
  // WhatsApp send mirrors the gateway backend: only WhatsApp-channel
  // outbound messages to a consenting candidate with a phone, and only
  // when the gateway is enabled with its provider token configured.
  // Same ["messaging-config"] key Settings writes, so saving there
  // updates this gate without a reload.
  const messagingConfig = useQuery({
    queryKey: ["messaging-config"],
    queryFn: () => command<MessagingConfigView>("messaging_config"),
  });
  const gateway = messagingConfig.data;
  const gatewayReady = Boolean(
    gateway?.config.enabled &&
      (gateway.config.provider === "meta" ? gateway.meta_configured : gateway.twilio_configured),
  );

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["messages", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  async function act(action: () => Promise<unknown>) {
    if (readOnly) { onError(t("role_readonly_note")); return; }
    if (busy) return;
    setBusy(true);
    onError(null);
    try {
      await action();
      await refresh();
    } catch (caught) {
      onError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const list = messages.data ?? [];
  const consentGranted = candidate.consent === "granted";
  const consentTitle = t("hire_consent_status", { status: candidate.consent });
  const canSendWhatsApp = (item: CandidateMessage) =>
    item.direction === "outbound" &&
    item.channel === "whatsapp" &&
    consentGranted &&
    gatewayReady &&
    Boolean(candidate.phone && candidate.phone.trim());

  return (
    <div aria-busy={busy || messages.isLoading}>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("message_title")} <span className="pill">{list.length}</span>
        </div>
        <button
          className="btn sm"
          disabled={busy || readOnly || !consentGranted}
          title={readOnly ? t("role_readonly_note") : !consentGranted ? consentTitle : undefined}
          onClick={() => setOpen(true)}
        >
          <Mail size={13} /> {t("message_draft")}
        </button>
        <button
          className="btn sm"
          disabled={busy || readOnly}
          title={readOnly ? t("role_readonly_note") : undefined}
          onClick={() => setReplyOpen(true)}
        >
          {t("message_record_reply")}
        </button>
      </div>
      {messages.isLoading ? (
        <div className="small muted" aria-busy="true">{t("common_loading")}</div>
      ) : messages.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(messages.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void messages.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : list.length === 0 ? (
        <div className="small muted">
          {t("message_none")}
        </div>
      ) : (
        <div className="grid" style={{ gap: 8 }}>
          {list.map((item) => (
            <div className="card card-pad" key={item.id}>
              <div className="row" style={{ justifyContent: "space-between" }}>
                <div style={{ fontWeight: 600 }}>
                  {item.direction === "inbound" ? t("message_reply") : `→ ${item.kind}`}
                  <span className="small faint" style={{ marginLeft: 6 }}>{item.channel}</span>
                </div>
                <StatusPill
                  tone={item.status === "sent" ? "ok" : item.status === "queued" ? "info" : "neutral"}
                  label={`${item.direction} · ${item.status}`}
                />
              </div>
              {item.subject ? <div style={{ fontWeight: 550, marginTop: 4 }}>{item.subject}</div> : null}
              <div className="small" style={{ marginTop: 4, whiteSpace: "pre-wrap" }}>{item.body}</div>
              <div className="small faint" style={{ marginTop: 4 }}>{formatDateTime(item.created_at)}</div>
              {item.status === "draft" ? (
                <>
                  <button className="btn sm" style={{ marginTop: 8 }} disabled={busy} onClick={() => setQueueFor(item)}>
                    {t("message_queue")}
                  </button>
                  <button className="btn ghost sm" style={{ marginTop: 8, marginLeft: 6 }} disabled={busy} onClick={() => setCancelFor(item)}>
                    {t("message_cancel")}
                  </button>
                  {candidate.email && candidate.email.trim() ? (
                    <button
                      className="btn sm"
                      style={{ marginTop: 8, marginLeft: 6 }}
                      disabled={busy || !consentGranted}
                      title={!consentGranted ? consentTitle : undefined}
                      onClick={() =>
                        act(async () => {
                          await command("send_candidate_message_email", { message_id: item.id });
                          toast.ok(t("message_send_email_sent"));
                        })
                      }
                    >
                      <Mail size={13} /> {t("message_send_email")}
                    </button>
                  ) : null}
                  {canSendWhatsApp(item) ? (
                    <button
                      className="btn sm"
                      style={{ marginTop: 8, marginLeft: 6 }}
                      disabled={busy}
                      onClick={() => setWhatsAppFor(item)}
                    >
                      <MessageCircle size={13} /> {t("message_send_whatsapp")}
                    </button>
                  ) : null}
                </>
              ) : null}
              {item.status === "queued" ? (
                <>
                  {item.channel === "email" ? (
                    <button
                      className="btn sm"
                      style={{ marginTop: 8 }}
                      disabled={busy}
                      onClick={() =>
                        act(async () => {
                          const url = await command<string>("message_mailto", { message_id: item.id });
                          window.location.href = url;
                        })
                      }
                    >
                      <Mail size={13} /> {t("message_open_mail")}
                    </button>
                  ) : (
                    <button
                      className="btn sm"
                      style={{ marginTop: 8 }}
                      disabled={busy}
                      onClick={() => {
                        navigator.clipboard
                          .writeText(item.body)
                          .then(() => toast.ok(t("ui_copied")))
                          .catch((caught) => toast.error(errorMessage(caught)));
                      }}
                    >
                      {t("message_copy")}
                    </button>
                  )}
                  <button className="btn sm" style={{ marginTop: 8, marginLeft: 6 }} disabled={busy} onClick={() =>
                    act(async () => {
                      await command("mark_message_sent", { message_id: item.id });
                      toast.ok(t("ui_action_done"));
                    })
                  }>
                    <Send size={13} /> {t("message_mark_sent")}
                  </button>
                  {candidate.email && candidate.email.trim() ? (
                    <button
                      className="btn sm"
                      style={{ marginTop: 8, marginLeft: 6 }}
                      disabled={busy || !consentGranted}
                      title={!consentGranted ? consentTitle : undefined}
                      onClick={() =>
                        act(async () => {
                          await command("send_candidate_message_email", { message_id: item.id });
                          toast.ok(t("message_send_email_sent"));
                        })
                      }
                    >
                      <Mail size={13} /> {t("message_send_email")}
                    </button>
                  ) : null}
                  {canSendWhatsApp(item) ? (
                    <button
                      className="btn sm"
                      style={{ marginTop: 8, marginLeft: 6 }}
                      disabled={busy}
                      onClick={() => setWhatsAppFor(item)}
                    >
                      <MessageCircle size={13} /> {t("message_send_whatsapp")}
                    </button>
                  ) : null}
                  <button className="btn ghost sm" style={{ marginTop: 8, marginLeft: 6 }} disabled={busy} onClick={() => setCancelFor(item)}>
                    {t("message_cancel")}
                  </button>
                </>
              ) : null}
            </div>
          ))}
        </div>
      )}
      {open ? (
        <MessageDialog
          application={application}
          candidate={candidate}
          readOnly={readOnly}
          onClose={() => setOpen(false)}
          onDrafted={async () => {
            setOpen(false);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {replyOpen ? (
        <RecordReplyDialog
          candidate={candidate}
          application={application}
          onClose={() => setReplyOpen(false)}
          onRecorded={async () => {
            setReplyOpen(false);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {queueFor ? (
        <QueueMessageDialog
          message={queueFor}
          onClose={() => setQueueFor(null)}
          onQueued={async () => {
            setQueueFor(null);
            toast.ok(t("ui_action_done"));
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
      {whatsAppFor ? (
        <SendWhatsAppDialog
          message={whatsAppFor}
          onClose={() => setWhatsAppFor(null)}
          onSent={async () => {
            setWhatsAppFor(null);
            toast.ok(t("message_send_whatsapp_sent"));
            await refresh();
          }}
          onError={(text) => toast.error(text)}
        />
      ) : null}
      {cancelFor ? (
        <ReasonDialog
          title={t("message_cancel_title")}
          confirmLabel={t("message_cancel")}
          danger
          minLength={5}
          onClose={() => setCancelFor(null)}
          onSubmit={async (reason) => {
            await command("cancel_message", { message_id: cancelFor.id, reason });
            await refresh();
            toast.ok(t("ui_action_done"));
          }}
        />
      ) : null}
    </div>
  );
}

function SendWhatsAppDialog({
  message,
  onClose,
  onSent,
  onError,
}: {
  message: CandidateMessage;
  onClose: () => void;
  onSent: () => Promise<void>;
  onError: (error: string) => void;
}) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Config-load gate: the send form must not mount (or accept a
  // password) until the messaging gateway config has resolved and
  // shows an enabled gateway with its provider token configured —
  // the backend refuses the send otherwise.
  const config = useQuery({
    queryKey: ["messaging-config"],
    queryFn: () => command<MessagingConfigView>("messaging_config"),
  });
  const gateway = config.data;
  const tokenConfigured = gateway
    ? gateway.config.provider === "meta"
      ? gateway.meta_configured
      : gateway.twilio_configured
    : false;
  const gatewayReady = Boolean(gateway?.config.enabled && tokenConfigured);
  const gatewayBlock = !gateway
    ? null
    : !gateway.config.enabled
      ? `${t("msg_enabled")} · ${t("status_closed")}`
      : !tokenConfigured
        ? t(gateway.config.provider === "meta" ? "msg_meta_token_missing" : "msg_twilio_token_missing")
        : null;

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (busy || !gatewayReady) return;
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      await command("send_candidate_message_messaging", {
        message_id: message.id,
        channel: "whatsapp",
      });
      await onSent();
    } catch (caught) {
      const text = errorMessage(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("message_send_whatsapp_title")}
      subtitle={message.subject ?? t("message_title")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button" disabled={busy}>
            {t("cancel")}
          </button>
          {gatewayReady ? (
            <button
              className="btn primary"
              form="send-whatsapp-form"
              type="submit"
              disabled={busy || !password}
            >
              {busy ? t("common_saving") : t("message_send_whatsapp")}
            </button>
          ) : null}
        </>
      }
    >
      {config.isLoading ? (
        <div className="small muted" aria-busy="true">{t("common_loading")}</div>
      ) : config.isError ? (
        <div className="grid" style={{ gap: 8 }}>
          <ErrorBox>{errorMessage(config.error)}</ErrorBox>
          <div>
            <button className="btn sm" type="button" onClick={() => void config.refetch()}>
              {t("retry")}
            </button>
          </div>
        </div>
      ) : !gatewayReady ? (
        <div className="notice">
          <AlertTriangle size={15} />
          <div>{gatewayBlock ?? t("msg_title")}</div>
        </div>
      ) : (
        <form id="send-whatsapp-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
          <div className="small muted" style={{ whiteSpace: "pre-wrap" }}>
            {message.body}
          </div>
          <Field label={t("offboarding_confirm_password")} hint={t("message_send_whatsapp_hint")}>
            <PasswordField
              value={password}
              onChange={setPassword}
              autoFocus
              autoComplete="current-password"
            />
          </Field>
          {error ? <ErrorBox>{error}</ErrorBox> : null}
        </form>
      )}
    </Modal>
  );
}

function QueueMessageDialog({
  message,
  onClose,
  onQueued,
  onError,
}: {
  message: CandidateMessage;
  onClose: () => void;
  onQueued: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("reauth", { password });
      await command("queue_message", { message_id: message.id });
      await onQueued();
    } catch (caught) {
      const text = errorMessage(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("message_queue_title")}
      subtitle={message.subject ?? t("message_title")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="queue-message-form" type="submit" disabled={busy || !password}>
            {busy ? t("common_saving") : t("message_queue")}
          </button>
        </>
      }
    >
      <form id="queue-message-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="small muted" style={{ whiteSpace: "pre-wrap" }}>{message.body}</div>
        <Field label={t("offboarding_confirm_password")} hint={t("message_queue_hint")}>
          <PasswordField value={password} onChange={setPassword} autoFocus autoComplete="current-password" />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function RecordReplyDialog({
  candidate,
  application,
  onClose,
  onRecorded,
  onError,
}: {
  candidate: Candidate;
  application: Application;
  onClose: () => void;
  onRecorded: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("record_inbound_reply", {
        candidate_id: candidate.id,
        application_id: application.id,
        body: body.trim(),
      });
      await onRecorded();
    } catch (caught) {
      const text = errorMessage(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("message_record_reply_title")}
      subtitle={t("message_record_reply_sub", { name: candidate.full_name })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="record-reply-form" type="submit" disabled={busy || body.trim().length < 2}>
            {busy ? t("common_saving") : t("message_record_reply")}
          </button>
        </>
      }
    >
      <form id="record-reply-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("message_reply_body")} hint={t("message_reply_hint")}>
          <textarea value={body} onChange={(event) => setBody(event.target.value)} rows={5} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function MessageDialog({
  application,
  candidate,
  onClose,
  onDrafted,
  onError,
  readOnly = false,
}: {
  application: Application;
  candidate: Candidate;
  onClose: () => void;
  onDrafted: () => Promise<void>;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [channel, setChannel] = useState<CandidateMessage["channel"]>("email");
  const [kind, setKind] = useState<CandidateMessage["kind"]>("interview");
  const [subject, setSubject] = useState(() => t("message_template_subject"));
  const [body, setBody] = useState(() => t("message_template_body", { name: candidate.full_name }));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [pickedTemplate, setPickedTemplate] = useState("");
  const [templateName, setTemplateName] = useState("");
  const [savingTemplate, setSavingTemplate] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [templateNote, setTemplateNote] = useState<string | null>(null);

  const templates = useQuery({
    queryKey: ["message-templates"],
    queryFn: () => command<MessageTemplate[]>("list_message_templates"),
  });

  function fill(text: string): string {
    return text.replaceAll("{candidate_name}", candidate.full_name).replaceAll("{name}", candidate.full_name);
  }

  function applyTemplate(id: string) {
    setPickedTemplate(id);
    setTemplateNote(null);
    const template = (templates.data ?? []).find((item) => item.id === id);
    if (!template) return;
    setKind(template.kind);
    setChannel(template.channel);
    setSubject(fill(template.subject ?? ""));
    setBody(fill(template.body));
  }

  async function saveAsTemplate() {
    setSavingTemplate(true);
    setTemplateNote(null);
    try {
      const saved = await command<MessageTemplate>("save_message_template", {
        input: {
          name: templateName.trim(),
          kind,
          channel,
          subject: channel === "email" ? subject : null,
          body,
        },
      });
      await queryClient.invalidateQueries({ queryKey: ["message-templates"] });
      setPickedTemplate(saved.id);
      setTemplateName("");
      setTemplateNote(t("message_template_saved"));
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setSavingTemplate(false);
    }
  }

  async function deleteTemplate() {
    setConfirmDelete(false);
    try {
      await command("delete_message_template", { template_id: pickedTemplate });
      await queryClient.invalidateQueries({ queryKey: ["message-templates"] });
      setPickedTemplate("");
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    }
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("draft_message", {
        candidate_id: candidate.id,
        application_id: application.id,
        kind,
        channel,
        subject: channel === "email" ? subject : null,
        body,
      });
      await onDrafted();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("message_dialog_title")}
      subtitle={t("message_dialog_subtitle")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="message-form" type="submit" disabled={busy || body.trim().length < 10}>
            {busy ? t("common_saving") : t("offer_save_draft")}
          </button>
        </>
      }
    >
      <form id="message-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <Field label={t("message_template_pick")} hint={t("message_template_hint")}>
          <div style={{ display: "flex", gap: 8 }}>
            <select value={pickedTemplate} onChange={(event) => applyTemplate(event.target.value)} style={{ flex: 1 }}>
              <option value="">{t("message_template_none")}</option>
              {(templates.data ?? []).map((template) => (
                <option key={template.id} value={template.id}>{template.name}</option>
              ))}
            </select>
            {!readOnly && pickedTemplate ? (
              <button className="btn ghost sm" type="button" onClick={() => setConfirmDelete(true)}>
                {t("message_template_delete")}
              </button>
            ) : null}
          </div>
        </Field>
        <Field label={t("message_kind")}>
          <select value={kind} onChange={(event) => setKind(event.target.value as CandidateMessage["kind"])}>
            <option value="interview">{t("message_kind_interview")}</option>
            <option value="offer">{t("message_kind_offer")}</option>
            <option value="rejection">{t("message_kind_rejection")}</option>
            <option value="update">{t("message_kind_update")}</option>
          </select>
        </Field>
        <Field label={t("message_channel")}>
          <select value={channel} onChange={(event) => setChannel(event.target.value as CandidateMessage["channel"])}>
            <option value="email">{t("message_email")}</option>
            <option value="whatsapp">{t("message_whatsapp")}</option>
            <option value="phone">{t("message_phone_note")}</option>
            <option value="note">{t("message_internal_note")}</option>
          </select>
        </Field>
        {channel === "email" ? (
          <Field label={t("message_subject")}>
            <input value={subject} onChange={(event) => setSubject(event.target.value)} />
          </Field>
        ) : null}
        <Field label={t("message_body")} hint={t("message_body_hint")}>
          <textarea value={body} onChange={(event) => setBody(event.target.value)} style={{ minHeight: 140 }} />
        </Field>
        {!readOnly ? (
          <div style={{ display: "flex", gap: 8, alignItems: "end" }}>
            <div style={{ flex: 1 }}>
              <Field label={t("message_template_name")}>
                <input value={templateName} onChange={(event) => setTemplateName(event.target.value)} />
              </Field>
            </div>
            <button
              className="btn sm"
              type="button"
              disabled={savingTemplate || templateName.trim().length < 2 || body.trim().length < 10}
              onClick={saveAsTemplate}
            >
              {savingTemplate ? t("common_saving") : t("message_template_save_as")}
            </button>
          </div>
        ) : null}
        {templateNote ? <p className="small muted">{templateNote}</p> : null}
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
      {confirmDelete ? (
        <ConfirmDialog
          title={t("message_template_delete")}
          body={t("message_template_delete_confirm")}
          confirmLabel={t("message_template_delete")}
          danger
          onClose={() => setConfirmDelete(false)}
          onConfirm={deleteTemplate}
        />
      ) : null}
    </Modal>
  );
}

// ---------------------------------------------------------------------------
// Feedback
// ---------------------------------------------------------------------------

export function FeedbackSection({
  application,
  onError,
  readOnly = false,
}: {
  application: Application;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);

  const feedback = useQuery({
    queryKey: ["feedback", application.id],
    queryFn: () => command<FeedbackReport | null>("feedback_for", { application_id: application.id }),
  });

  async function generate() {
    if (readOnly) { onError(t("role_readonly_note")); return; }
    setBusy(true);
    onError(null);
    try {
      await command("generate_feedback", { application_id: application.id });
      await queryClient.invalidateQueries({ queryKey: ["feedback", application.id] });
      await queryClient.invalidateQueries({ queryKey: ["today"] });
    } catch (caught) {
      onError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  const report = feedback.data;

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>{t("feedback_title")}</div>
        <button className="btn sm" disabled={busy || readOnly} onClick={generate}>
          <FileText size={13} /> {report ? t("feedback_regenerate") : t("feedback_generate")} {t("feedback_from_eval")}
        </button>
      </div>
      {!report ? (
        <div className="small muted">
          {t("feedback_none")}
        </div>
      ) : (
        <div className="card card-pad">
          <div style={{ fontWeight: 600 }}>{report.candidate_name} · {report.job_title}</div>
          <div className="small" style={{ marginTop: 6, whiteSpace: "pre-wrap" }}>{report.summary}</div>
          {report.strengths.length > 0 ? (
            <div className="small" style={{ marginTop: 8 }}>
              <strong>{t("feedback_strengths")}</strong> {report.strengths.join(", ")}
            </div>
          ) : null}
          {report.growth_areas.length > 0 ? (
            <div className="small" style={{ marginTop: 4 }}>
              <strong>{t("feedback_growth")}</strong> {report.growth_areas.join(", ")}
            </div>
          ) : null}
          <div className="small faint" style={{ marginTop: 6 }}>
            {t("feedback_generated", { date: formatDateTime(report.created_at) })}
          </div>
        </div>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Expanded hiring workflow: FAD / DCK / psikotes / recommendation /
// talent pool / DAA pending approvals / D4E final review
// ---------------------------------------------------------------------------

function useAssessments(applicationId: string) {
  return useQuery({
    queryKey: ["assessments", applicationId],
    queryFn: () => command<Assessment[]>("assessments_for", { application_id: applicationId }),
  });
}

export function FadSection({
  application,
  onError,
  readOnly = false,
}: {
  application: Application;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [confirmOpen, setConfirmOpen] = useState(false);
  const fad = useQuery({
    queryKey: ["fad-report", application.id],
    queryFn: () => command<FadReport>("fad_report", { application_id: application.id }),
  });
  const report = fad.data;

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["fad-report", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["applications"] }),
      queryClient.invalidateQueries({ queryKey: ["recommendation", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
      queryClient.invalidateQueries({ queryKey: ["approvals"] }),
    ]);
  }

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>{t("hire_fad_title")}</div>
        {report?.configured ? (
          <StatusPill
            tone={report.eligible ? "ok" : report.complete ? "bad" : "warn"}
            label={
              report.eligible
                ? t("hire_fad_eligible")
                : report.complete
                  ? t("hire_fad_not_eligible")
                  : t("hire_fad_incomplete")
            }
          />
        ) : null}
      </div>
      {fad.isLoading ? (
        <div className="small muted">{t("common_loading")}</div>
      ) : fad.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(fad.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void fad.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : report && !report.configured ? (
        <div className="small muted">{t("hire_fad_not_configured")}</div>
      ) : report ? (
        <div className="grid" style={{ gap: 6 }}>
          {report.checks.map((check) => (
            <div className="row small" key={check.key} style={{ gap: 8 }}>
              {check.passed ? (
                <CheckCircle2 size={14} style={{ color: "var(--success)", flex: "0 0 auto" }} aria-hidden />
              ) : (
                <XCircle size={14} style={{ color: "var(--danger)", flex: "0 0 auto" }} aria-hidden />
              )}
              <span style={{ fontWeight: 550 }}>{check.label}</span>
              <StatusPill tone={check.passed ? "ok" : "bad"} label={check.passed ? t("hire_pass") : t("hire_fail")} />
              <span className="muted">{check.detail}</span>
            </div>
          ))}
          {report.configured && !report.eligible && !report.complete ? (
            <div className="small muted" style={{ marginTop: 6 }}>{t("hire_fad_incomplete_note")}</div>
          ) : null}
          {report.configured && !report.eligible && !["rejected", "hired", "withdrawn"].includes(application.stage) ? (
            <div style={{ marginTop: 6 }}>
              <button
                className="btn sm danger"
                type="button"
                disabled={readOnly}
                title={readOnly ? t("role_readonly_note") : undefined}
                onClick={() => setConfirmOpen(true)}
              >
                {t("hire_fad_confirm_reject")}
              </button>
            </div>
          ) : null}
        </div>
      ) : null}
      {confirmOpen ? (
        <ReasonDialog
          title={t("hire_fad_reject_title")}
          body={t("hire_fad_reject_body")}
          confirmLabel={t("hire_fad_confirm_reject")}
          danger
          requirePassword
          minLength={10}
          onClose={() => setConfirmOpen(false)}
          onSubmit={async (reason, password) => {
            if (readOnly) { onError(t("role_readonly_note")); return; }
            await command("reauth", { password });
            await command("confirm_fad_reject", { application_id: application.id, reason });
            setConfirmOpen(false);
            await refresh();
          }}
        />
      ) : null}
    </div>
  );
}

export function DckSection({
  application,
  readOnly = false,
}: {
  application: Application;
  readOnly?: boolean;
}) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dck = useQuery({
    queryKey: ["dck-report", application.id],
    queryFn: () => command<DckReport>("dck_report", { application_id: application.id }),
  });
  const report = dck.data;

  async function autofill() {
    if (readOnly) return;
    setBusy(true);
    setError(null);
    try {
      await command("autofill_candidate_profile", { application_id: application.id });
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["dck-report", application.id] }),
        queryClient.invalidateQueries({ queryKey: ["fad-report", application.id] }),
      ]);
      toast.ok(t("ui_action_done"));
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function draftReminder() {
    if (readOnly) return;
    setBusy(true);
    setError(null);
    try {
      await command("draft_dck_reminder", {
        application_id: application.id,
        channel: "whatsapp",
      });
      await queryClient.invalidateQueries({ queryKey: ["messages", application.id] });
      toast.ok(t("hire_dck_reminder_done"));
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>{t("hire_dck_title")}</div>
        {report ? (
          <StatusPill
            tone={report.complete ? "ok" : "warn"}
            label={report.complete ? t("hire_dck_complete") : t("hire_dck_incomplete")}
          />
        ) : null}
      </div>
      <div className="row" style={{ gap: 8, marginBottom: 8 }}>
        <button
          className="btn sm"
          type="button"
          disabled={busy || readOnly}
          title={readOnly ? t("role_readonly_note") : undefined}
          onClick={() => void autofill()}
        >
          {t("hire_dck_autofill")}
        </button>
        {report && !report.complete ? (
          <button
            className="btn sm"
            type="button"
            disabled={busy || readOnly}
            title={readOnly ? t("role_readonly_note") : undefined}
            onClick={() => void draftReminder()}
          >
            {t("hire_dck_reminder")}
          </button>
        ) : null}
      </div>
      {error ? <ErrorBox>{error}</ErrorBox> : null}
      {dck.isLoading ? (
        <div className="small muted">{t("common_loading")}</div>
      ) : dck.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(dck.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void dck.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : report && report.fields.length > 0 ? (
        <div className="grid" style={{ gap: 6 }}>
          {report.fields.map((field) => (
            <div className="row small" key={field.key} style={{ gap: 8 }}>
              {field.present ? (
                <CheckCircle2 size={14} style={{ color: "var(--success)", flex: "0 0 auto" }} aria-hidden />
              ) : (
                <XCircle size={14} style={{ color: "var(--danger)", flex: "0 0 auto" }} aria-hidden />
              )}
              <span style={{ fontWeight: 550 }}>{field.label}</span>
              <StatusPill
                tone={field.present ? "ok" : "bad"}
                label={field.present ? t("hire_present") : t("hire_missing")}
              />
            </div>
          ))}
        </div>
      ) : (
        <div className="small muted">{t("empty")}</div>
      )}
    </div>
  );
}

export function CandidatePacketSection({
  application,
  readOnly = false,
}: {
  application: Application;
  readOnly?: boolean;
}) {
  const t = useT();
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function download() {
    if (busy || readOnly) return;
    setBusy(true);
    setError(null);
    try {
      const packet = await command<CandidatePacketExport>("export_candidate_packet", {
        candidate_id: application.candidate_id,
      });
      downloadBase64(packet.filename, packet.base64, "application/zip");
      toast.ok(t("hire_packet_done", { count: packet.file_count }));
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div aria-busy={busy}>
      <div style={{ fontWeight: 620, marginBottom: 8 }}>{t("hire_packet_title")}</div>
      <div className="small muted" style={{ marginBottom: 8 }}>
        {t("hire_packet_desc")}
      </div>
      <div className="row" style={{ gap: 8 }}>
        <button
          className="btn sm"
          type="button"
          disabled={busy || readOnly}
          title={readOnly ? t("role_readonly_note") : undefined}
          onClick={() => void download()}
        >
          <Download size={13} /> {t("hire_packet_download")}
        </button>
        {readOnly ? <span className="small muted">{t("role_readonly_note")}</span> : null}
      </div>
      {error ? <ErrorBox>{error}</ErrorBox> : null}
    </div>
  );
}

export function PsikotesSection({
  application,
  onError,
  readOnly = false,
}: {
  application: Application;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const assessments = useAssessments(application.id);
  const [source, setSource] = useState("web_simulation");
  const [bucket, setBucket] = useState("");
  const [aptitude, setAptitude] = useState("");
  const [passed, setPassed] = useState("");
  const [externalRef, setExternalRef] = useState("");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [overrideFor, setOverrideFor] = useState<Assessment | null>(null);

  const list = (assessments.data ?? []).filter((item) => item.kind === "psikotes");
  const aptitudeInvalid =
    aptitude.trim() !== "" &&
    (!Number.isFinite(Number(aptitude)) || Number(aptitude) < 0 || Number(aptitude) > 100);

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["assessments", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["recommendation", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (readOnly) { onError(t("role_readonly_note")); return; }
    setBusy(true);
    setError(null);
    onError(null);
    try {
      const input: RecordAssessmentInput = {
        application_id: application.id,
        kind: "psikotes",
        source,
        external_ref: externalRef.trim() || null,
        dominant_bucket: bucket || null,
        aptitude_bp: aptitude.trim() === "" ? null : Math.round(Number(aptitude) * 100),
        passed_standard: passed === "" ? null : passed === "true",
        note: note.trim() || null,
      };
      await command<Assessment>("record_assessment", { input });
      setAptitude("");
      setExternalRef("");
      setNote("");
      await refresh();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  function sourceLabel(value: string): string {
    if (value === "web_simulation") return t("hire_psikotes_source_web");
    if (value === "external_provider") return t("hire_psikotes_source_external");
    if (value === "hr_manual") return t("hire_psikotes_source_hr");
    return value;
  }

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("hire_psikotes_title")} <span className="pill">{list.length}</span>
        </div>
      </div>
      {assessments.isLoading ? (
        <div className="small muted">{t("common_loading")}</div>
      ) : assessments.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(assessments.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void assessments.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : list.length === 0 ? (
        <div className="small muted">{t("hire_psikotes_none")}</div>
      ) : (
        <div className="grid" style={{ gap: 8 }}>
          {list.map((item) => {
            const effectivePassed = item.passed_standard === true || item.override_passed;
            return (
              <div className="card card-pad" key={item.id}>
                <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
                  <div style={{ fontWeight: 600 }}>
                    {sourceLabel(item.source)}
                    {item.dominant_bucket ? <span className="small faint" style={{ marginLeft: 6 }}>DISC {item.dominant_bucket}</span> : null}
                    {item.aptitude_bp != null ? (
                      <span className="small muted" style={{ marginLeft: 6 }}>{(item.aptitude_bp / 100).toFixed(1)}%</span>
                    ) : null}
                  </div>
                  <StatusPill
                    tone={effectivePassed ? "ok" : item.passed_standard === false ? "bad" : "neutral"}
                    label={
                      effectivePassed
                        ? t("hire_pass")
                        : item.passed_standard === false
                          ? t("hire_fail")
                          : t("hire_psikotes_unset")
                    }
                  />
                </div>
                {item.external_ref ? <div className="small muted mono" style={{ marginTop: 4 }}>{item.external_ref}</div> : null}
                {item.note ? <div className="small" style={{ marginTop: 4 }}>{item.note}</div> : null}
                {item.override_passed ? (
                  <div className="small" style={{ marginTop: 4, color: "var(--success)" }}>
                    {t("hire_psikotes_overridden")}
                    {item.override_reason ? ` — ${item.override_reason}` : ""}
                  </div>
                ) : null}
                <div className="small faint" style={{ marginTop: 4 }}>{formatDateTime(item.created_at)}</div>
                {item.passed_standard === false && !item.override_passed ? (
                  <div style={{ marginTop: 8 }}>
                    <button
                      className="btn sm"
                      type="button"
                      disabled={busy || readOnly}
                      title={readOnly ? t("role_readonly_note") : undefined}
                      onClick={() => setOverrideFor(item)}
                    >
                      {t("hire_psikotes_override")}
                    </button>
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      )}
      <form onSubmit={submit} className="form-grid" style={{ marginTop: 12 }}>
        <Field label={t("common_source")}>
          <select value={source} onChange={(event) => setSource(event.target.value)} disabled={readOnly}>
            <option value="web_simulation">{t("hire_psikotes_source_web")}</option>
            <option value="external_provider">{t("hire_psikotes_source_external")}</option>
            <option value="hr_manual">{t("hire_psikotes_source_hr")}</option>
          </select>
        </Field>
        <Field label={t("hire_psikotes_bucket")}>
          <select value={bucket} onChange={(event) => setBucket(event.target.value)} disabled={readOnly}>
            <option value="">{t("common_not_set")}</option>
            <option value="D">D</option>
            <option value="I">I</option>
            <option value="S">S</option>
            <option value="C">C</option>
          </select>
        </Field>
        <Field label={t("hire_psikotes_aptitude")}>
          <input
            type="number"
            min="0"
            max="100"
            step="any"
            value={aptitude}
            onChange={(event) => setAptitude(event.target.value)}
            disabled={readOnly}
          />
        </Field>
        <Field label={t("hire_psikotes_passed")}>
          <select value={passed} onChange={(event) => setPassed(event.target.value)} disabled={readOnly}>
            <option value="">{t("hire_psikotes_unset")}</option>
            <option value="true">{t("hire_pass")}</option>
            <option value="false">{t("hire_fail")}</option>
          </select>
        </Field>
        <Field label={t("hire_psikotes_external_ref")}>
          <input value={externalRef} onChange={(event) => setExternalRef(event.target.value)} disabled={readOnly} />
        </Field>
        <Field label={t("common_note")}>
          <input value={note} onChange={(event) => setNote(event.target.value)} disabled={readOnly} />
        </Field>
        {error ? <div className="span-2"><ErrorBox>{error}</ErrorBox></div> : null}
        <div className="span-2 row">
          <button
            className="btn sm primary"
            type="submit"
            disabled={busy || readOnly || aptitudeInvalid}
            title={readOnly ? t("role_readonly_note") : undefined}
          >
            {busy ? t("common_saving") : t("hire_psikotes_record")}
          </button>
        </div>
      </form>
      {overrideFor ? (
        <ReasonDialog
          title={t("hire_psikotes_override_title")}
          body={t("hire_psikotes_override_body")}
          confirmLabel={t("hire_psikotes_override")}
          requirePassword
          minLength={10}
          onClose={() => setOverrideFor(null)}
          onSubmit={async (reason, password) => {
            if (readOnly) { onError(t("role_readonly_note")); return; }
            await command("reauth", { password });
            await command("override_assessment", { assessment_id: overrideFor.id, reason });
            setOverrideFor(null);
            await refresh();
          }}
        />
      ) : null}
    </div>
  );
}

export function RecommendationSection({ application }: { application: Application }) {
  const t = useT();
  const recommendation = useQuery({
    queryKey: ["recommendation", application.id],
    queryFn: () => command<RecommendationView>("recommendation", { application_id: application.id }),
  });
  const view = recommendation.data;

  function reasonLabel(code: string): string {
    if (code === "fad_not_met") return t("hire_rec_reason_fad");
    if (code === "psikotes_failed") return t("hire_rec_reason_psikotes");
    if (code === "psikotes_pending") return t("hire_rec_reason_psikotes_pending");
    if (code === "no_evidence") return t("hire_rec_reason_no_evidence");
    return code.replaceAll("_", " ");
  }

  const tone = view?.band === "recommend" ? "ok" : view?.band === "consider" ? "warn" : "bad";
  const label = view
    ? view.band === "recommend"
      ? t("hire_rec_recommend")
      : view.band === "consider"
        ? t("hire_rec_consider")
        : t("hire_rec_not_recommend")
    : t("hire_recommendation_title");

  return (
    <div style={{ flex: "1 1 280px" }}>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>{t("hire_recommendation_title")}</div>
        {view ? <StatusPill tone={tone} label={label} /> : null}
      </div>
      {recommendation.isLoading ? (
        <div className="small muted">{t("common_loading")}</div>
      ) : recommendation.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(recommendation.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void recommendation.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : view ? (
        <div className="grid" style={{ gap: 6 }}>
          <div className="small">
            {view.combined_bp != null
              ? t("hire_rec_combined", { score: `${(view.combined_bp / 100).toFixed(1)}%` })
              : t("hire_rec_no_score")}
          </div>
          {view.reasons.length > 0 ? (
            <div className="grid" style={{ gap: 4 }}>
              {view.reasons.map((reason) => (
                <div className="row small muted" key={reason} style={{ gap: 6 }}>
                  <AlertTriangle size={13} style={{ color: "var(--warning)", flex: "0 0 auto" }} aria-hidden />
                  <span>{reasonLabel(reason)}</span>
                </div>
              ))}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

export function TalentPoolControl({
  application,
  onError,
  readOnly = false,
}: {
  application: Application;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);

  async function toggle() {
    if (readOnly) { onError(t("role_readonly_note")); return; }
    setBusy(true);
    onError(null);
    try {
      await command("set_talent_pool", {
        application_id: application.id,
        enabled: !application.talent_pool,
        note: null,
      });
      toast.ok(t("ui_action_done"));
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["applications"] }),
        queryClient.invalidateQueries({ queryKey: ["today"] }),
      ]);
    } catch (caught) {
      onError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div style={{ flex: "0 1 auto" }}>
      <div className="row" style={{ gap: 8, alignItems: "center" }}>
        {application.talent_pool ? <StatusPill tone="info" label={t("hire_talent_pool_badge")} /> : null}
        <button
          className="btn sm"
          type="button"
          disabled={busy || readOnly}
          title={readOnly ? t("role_readonly_note") : undefined}
          onClick={toggle}
        >
          {application.talent_pool ? t("hire_talent_pool_remove") : t("hire_talent_pool_add")}
        </button>
      </div>
    </div>
  );
}

export function PendingApprovalsSection({
  application,
  onError,
  readOnly = false,
}: {
  application: Application;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [decideFor, setDecideFor] = useState<{ approval: ApprovalRequest; approve: boolean } | null>(null);

  const pending = useQuery({
    queryKey: ["pending-approvals", application.id],
    queryFn: () =>
      command<ApprovalRequest[]>("pending_approvals_for_application", {
        application_id: application.id,
      }),
  });
  const list = pending.data ?? [];

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["pending-approvals", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
      queryClient.invalidateQueries({ queryKey: ["approvals"] }),
      queryClient.invalidateQueries({ queryKey: ["applications"] }),
    ]);
  }

  async function requestUserInterview() {
    if (readOnly) { onError(t("role_readonly_note")); return; }
    setBusy(true);
    onError(null);
    try {
      await command("request_user_interview", { application_id: application.id, note: null });
      toast.ok(t("hire_daa_requested"));
      await refresh();
    } catch (caught) {
      onError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("hire_pending_title")} <span className="pill">{list.length}</span>
        </div>
        <button
          className="btn sm"
          type="button"
          disabled={busy || readOnly}
          title={readOnly ? t("role_readonly_note") : undefined}
          onClick={requestUserInterview}
        >
          {t("hire_daa_request")}
        </button>
      </div>
      {pending.isLoading ? (
        <div className="small muted">{t("common_loading")}</div>
      ) : pending.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(pending.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void pending.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : list.length === 0 ? (
        <div className="small muted">{t("hire_pending_none")}</div>
      ) : (
        <div className="grid" style={{ gap: 8 }}>
          {list.map((approval) => (
            <div className="card card-pad" key={approval.id}>
              <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
                <div style={{ fontWeight: 600 }}>{approval.title}</div>
                <span className="small faint">{approval.kind.replaceAll("_", " ")}</span>
              </div>
              {approval.summary ? <div className="small muted" style={{ marginTop: 4 }}>{approval.summary}</div> : null}
              <div className="row" style={{ gap: 6, marginTop: 8 }}>
                <button
                  className="btn sm primary"
                  type="button"
                  disabled={busy || readOnly}
                  title={readOnly ? t("role_readonly_note") : undefined}
                  onClick={() => setDecideFor({ approval, approve: true })}
                >
                  {t("common_approve")}
                </button>
                <button
                  className="btn sm danger"
                  type="button"
                  disabled={busy || readOnly}
                  title={readOnly ? t("role_readonly_note") : undefined}
                  onClick={() => setDecideFor({ approval, approve: false })}
                >
                  {t("common_reject")}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
      {decideFor ? (
        <ReasonDialog
          title={decideFor.approve ? t("hire_approval_approve_title") : t("hire_approval_reject_title")}
          body={t("hire_approval_decide_body")}
          confirmLabel={decideFor.approve ? t("common_approve") : t("common_reject")}
          danger={!decideFor.approve}
          requirePassword
          minLength={10}
          onClose={() => setDecideFor(null)}
          onSubmit={async (reason, password) => {
            if (readOnly) { onError(t("role_readonly_note")); return; }
            await command("reauth", { password });
            await command("decide_approval", {
              approval_id: decideFor.approval.id,
              approve: decideFor.approve,
              note: reason,
            });
            setDecideFor(null);
            await refresh();
          }}
        />
      ) : null}
    </div>
  );
}

interface FinalReviewPayload {
  documents_verified?: boolean;
  evaluation_reviewed?: boolean;
  user_approved?: boolean;
}

function parseFinalReviewPayload(raw: string | null | undefined): FinalReviewPayload | null {
  if (!raw) return null;
  try {
    const parsed = JSON.parse(raw) as FinalReviewPayload;
    return parsed && typeof parsed === "object" ? parsed : null;
  } catch {
    return null;
  }
}

export function FinalReviewSection({
  application,
  onError,
  readOnly = false,
}: {
  application: Application;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const assessments = useAssessments(application.id);
  const [documentsVerified, setDocumentsVerified] = useState(false);
  const [evaluationReviewed, setEvaluationReviewed] = useState(false);
  const [userApproved, setUserApproved] = useState(false);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const list = (assessments.data ?? []).filter((item) => item.kind === "final_review");

  const [confirmOpen, setConfirmOpen] = useState(false);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    if (readOnly) { onError(t("role_readonly_note")); return; }
    // Backend requires fresh reauth: collect the password first.
    setConfirmOpen(true);
  }

  async function record(password: string) {
    setBusy(true);
    setError(null);
    onError(null);
    try {
      await command("reauth", { password });
      const input: FinalReviewInput = {
        application_id: application.id,
        documents_verified: documentsVerified,
        evaluation_reviewed: evaluationReviewed,
        user_approved: userApproved,
        note: note.trim() || null,
      };
      await command<Assessment>("record_final_review", { input });
      setDocumentsVerified(false);
      setEvaluationReviewed(false);
      setUserApproved(false);
      setNote("");
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["assessments", application.id] }),
        queryClient.invalidateQueries({ queryKey: ["recommendation", application.id] }),
        queryClient.invalidateQueries({ queryKey: ["today"] }),
      ]);
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  function checkRow(done: boolean | undefined, label: string) {
    return (
      <div className="row small" style={{ gap: 8 }}>
        {done ? (
          <CheckCircle2 size={14} style={{ color: "var(--success)", flex: "0 0 auto" }} aria-hidden />
        ) : (
          <XCircle size={14} style={{ color: "var(--danger)", flex: "0 0 auto" }} aria-hidden />
        )}
        <span>{label}</span>
      </div>
    );
  }

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("hire_final_title")} <span className="pill">{list.length}</span>
        </div>
      </div>
      {assessments.isLoading ? (
        <div className="small muted">{t("common_loading")}</div>
      ) : assessments.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(assessments.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void assessments.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : list.length === 0 ? (
        <div className="small muted">{t("hire_final_none")}</div>
      ) : (
        <div className="grid" style={{ gap: 8 }}>
          {list.map((item) => {
            const payload = parseFinalReviewPayload(item.payload_json);
            return (
              <div className="card card-pad" key={item.id}>
                {payload ? (
                  <div className="grid" style={{ gap: 4 }}>
                    {checkRow(payload.documents_verified, t("hire_final_docs"))}
                    {checkRow(payload.evaluation_reviewed, t("hire_final_eval"))}
                    {checkRow(payload.user_approved, t("hire_final_user"))}
                  </div>
                ) : (
                  <div className="row small" style={{ gap: 8 }}>
                    <StatusPill
                      tone={item.passed_standard ? "ok" : "bad"}
                      label={item.passed_standard ? t("hire_pass") : t("hire_fail")}
                    />
                  </div>
                )}
                {item.note ? <div className="small" style={{ marginTop: 6 }}>{item.note}</div> : null}
                <div className="small faint" style={{ marginTop: 4 }}>{formatDateTime(item.created_at)}</div>
              </div>
            );
          })}
        </div>
      )}
      <form onSubmit={submit} className="grid" style={{ gap: 10, marginTop: 12 }}>
        <label className="row small" style={{ gap: 8 }}>
          <input
            type="checkbox"
            checked={documentsVerified}
            onChange={(event) => setDocumentsVerified(event.target.checked)}
            disabled={readOnly}
          />
          {t("hire_final_docs")}
        </label>
        <label className="row small" style={{ gap: 8 }}>
          <input
            type="checkbox"
            checked={evaluationReviewed}
            onChange={(event) => setEvaluationReviewed(event.target.checked)}
            disabled={readOnly}
          />
          {t("hire_final_eval")}
        </label>
        <label className="row small" style={{ gap: 8 }}>
          <input
            type="checkbox"
            checked={userApproved}
            onChange={(event) => setUserApproved(event.target.checked)}
            disabled={readOnly}
          />
          {t("hire_final_user")}
        </label>
        <Field label={t("common_note")}>
          <input value={note} onChange={(event) => setNote(event.target.value)} disabled={readOnly} />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        <div className="row">
          <button
            className="btn sm primary"
            type="submit"
            disabled={busy || readOnly}
            title={readOnly ? t("role_readonly_note") : undefined}
          >
            {busy ? t("common_saving") : t("hire_final_record")}
          </button>
        </div>
      </form>
      {confirmOpen ? (
        <ReasonDialog
          title={t("hire_final_title")}
          confirmLabel={t("hire_final_record")}
          requirePassword
          minLength={1}
          onClose={() => setConfirmOpen(false)}
          onSubmit={async (_reason, password) => {
            if (readOnly) { onError(t("role_readonly_note")); return; }
            await record(password);
            setConfirmOpen(false);
          }}
        />
      ) : null}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Job-board syndication export
// ---------------------------------------------------------------------------

export function JobBoardExportSection({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const [open, setOpen] = useState(false);

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>{t("board_title")}</div>
        <button
          className="btn sm"
          type="button"
          disabled={readOnly}
          title={readOnly ? t("role_readonly_note") : undefined}
          onClick={() => setOpen(true)}
        >
          {t("board_export_button")}
        </button>
      </div>
      <div className="small muted">{t("board_sub")}</div>
      {open ? <JobBoardExportDialog onClose={() => setOpen(false)} /> : null}
    </div>
  );
}

function JobBoardExportDialog({ onClose }: { onClose: () => void }) {
  const t = useT();
  const toast = useToast();
  const [boardKind, setBoardKind] = useState("indeed_xml");
  const [companyName, setCompanyName] = useState("");
  const [applyBaseUrl, setApplyBaseUrl] = useState("");
  const [sourceTag, setSourceTag] = useState("hragents");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<JobBoardExportView | null>(null);

  async function generate(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const view = await command<JobBoardExportView>("export_job_board_feed", {
        board_kind: boardKind,
        company_name: companyName.trim(),
        apply_base_url: applyBaseUrl.trim(),
        source_tag: sourceTag.trim(),
      });
      setResult(view);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  async function copyPayload() {
    if (!result) return;
    try {
      await navigator.clipboard.writeText(result.payload);
      toast.ok(t("board_copied"));
    } catch (caught) {
      toast.error(errorMessage(caught));
    }
  }

  return (
    <Modal
      title={t("board_modal_title")}
      subtitle={t("board_modal_sub")}
      onClose={onClose}
      wide
      footer={
        <button className="btn" type="button" onClick={onClose}>
          {t("close")}
        </button>
      }
    >
      <form className="grid" style={{ gap: 10 }} onSubmit={generate}>
        <div className="form-grid">
          <Field label={t("board_kind")}>
            <select value={boardKind} onChange={(event) => setBoardKind(event.target.value)}>
              <option value="indeed_xml">{t("board_kind_indeed_xml")}</option>
              <option value="generic_json">{t("board_kind_generic_json")}</option>
              <option value="rss">{t("board_kind_rss")}</option>
              <option value="json_ld">{t("board_kind_json_ld")}</option>
            </select>
          </Field>
          <Field label={t("board_company_name")}>
            <input
              value={companyName}
              onChange={(event) => setCompanyName(event.target.value)}
              required
            />
          </Field>
          <Field label={t("board_apply_base_url")}>
            <input
              value={applyBaseUrl}
              onChange={(event) => setApplyBaseUrl(event.target.value)}
              placeholder="https://jobs.example.com"
              required
            />
          </Field>
          <Field label={t("board_source_tag")}>
            <input
              value={sourceTag}
              onChange={(event) => setSourceTag(event.target.value)}
              required
            />
          </Field>
        </div>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        <div className="row" style={{ gap: 8 }}>
          <button
            className="btn primary"
            type="submit"
            disabled={
              busy ||
              !companyName.trim() ||
              !applyBaseUrl.trim() ||
              !sourceTag.trim()
            }
          >
            {busy ? t("board_exporting") : t("board_export_button")}
          </button>
        </div>
      </form>
      {result ? (
        <div className="grid" style={{ gap: 8, marginTop: 12 }}>
          <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
            <span className="pill">{t("board_result_count", { count: result.count })}</span>
            <span className="small faint">
              {result.format} · {result.source_tag} · {formatDateTime(result.generated_at)}
            </span>
          </div>
          <div className="row" style={{ gap: 6, alignItems: "flex-start" }}>
            <textarea
              readOnly
              value={result.payload}
              aria-label={t("board_payload")}
              className="mono"
              style={{ minHeight: 220, flex: 1 }}
            />
            <button className="btn sm" type="button" onClick={() => void copyPayload()}>
              <ClipboardCopy size={13} /> {t("board_copy")}
            </button>
          </div>
        </div>
      ) : null}
    </Modal>
  );
}

// ---------------------------------------------------------------------------
// Candidate asynchronous interview
// ---------------------------------------------------------------------------

interface InterviewDraftQuestion {
  id: string;
  text: string;
  rubric_hint: string;
}

function defaultInterviewQuestions(): InterviewDraftQuestion[] {
  return [
    { id: "q1", text: "", rubric_hint: "" },
    { id: "q2", text: "", rubric_hint: "" },
    { id: "q3", text: "", rubric_hint: "" },
  ];
}

function ReauthActionDialog({
  title,
  subtitle,
  confirmLabel,
  onClose,
  onSubmit,
}: {
  title: string;
  subtitle?: string;
  confirmLabel: string;
  onClose: () => void;
  onSubmit: (password: string) => Promise<void>;
}) {
  const t = useT();
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await onSubmit(password);
    } catch (caught) {
      setError(message(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={title}
      subtitle={subtitle}
      onClose={onClose}
      footer={
        <>
          <button className="btn" type="button" onClick={onClose} disabled={busy}>
            {t("cancel")}
          </button>
          <button
            className="btn primary"
            form="cint-reauth-form"
            type="submit"
            disabled={busy || !password}
          >
            {busy ? t("common_saving") : confirmLabel}
          </button>
        </>
      }
    >
      <form id="cint-reauth-form" className="grid" style={{ gap: 12 }} onSubmit={submit}>
        <Field label={t("offboarding_confirm_password")}>
          <PasswordField
            value={password}
            onChange={setPassword}
            autoFocus
            autoComplete="current-password"
          />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

export function CandidateInterviewSection({
  application,
  readOnly = false,
  onError,
}: {
  application: Application;
  readOnly?: boolean;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [createBusy, setCreateBusy] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const [questions, setQuestions] = useState<InterviewDraftQuestion[]>(defaultInterviewQuestions);
  const [approveFor, setApproveFor] = useState<CandidateInterviewView | null>(null);
  const [reviewBusyId, setReviewBusyId] = useState<string | null>(null);
  const [invite, setInvite] = useState<CandidateInterviewInviteView | null>(null);

  const interviews = useQuery({
    queryKey: ["candidate-interviews", application.id],
    queryFn: () =>
      command<CandidateInterviewView[]>("list_candidate_interviews", {
        application_id: application.id,
      }),
  });
  const list = interviews.data ?? [];

  async function refresh() {
    await queryClient.invalidateQueries({ queryKey: ["candidate-interviews", application.id] });
  }

  async function createDraft(event: React.FormEvent) {
    event.preventDefault();
    if (readOnly) {
      onError(t("role_readonly_note"));
      return;
    }
    setCreateBusy(true);
    setCreateError(null);
    onError(null);
    try {
      const input: CandidateInterviewInput = {
        application_id: application.id,
        questions: questions.map((item) => ({
          id: item.id,
          text: item.text.trim(),
          rubric_hint: item.rubric_hint.trim(),
        })),
        valid_for_hours: 168,
      };
      await command<CandidateInterviewView>("create_candidate_interview", { input });
      setCreateOpen(false);
      setQuestions(defaultInterviewQuestions());
      toast.ok(t("cint_created_toast"));
      await refresh();
    } catch (caught) {
      const text = message(caught);
      setCreateError(text);
      onError(text);
    } finally {
      setCreateBusy(false);
    }
  }

  async function sendInterview(session: CandidateInterviewView) {
    if (readOnly) {
      onError(t("role_readonly_note"));
      return;
    }
    setBusy(true);
    setError(null);
    onError(null);
    try {
      const result = await command<CandidateInterviewInviteView>("send_candidate_interview", {
        session_id: session.id,
      });
      setInvite(result);
      toast.ok(t("cint_sent_toast"));
      await refresh();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  async function markReviewed(session: CandidateInterviewView) {
    if (readOnly) {
      onError(t("role_readonly_note"));
      return;
    }
    setReviewBusyId(session.id);
    setError(null);
    onError(null);
    try {
      await command<CandidateInterviewView>("mark_candidate_interview_reviewed", {
        session_id: session.id,
      });
      toast.ok(t("cint_reviewed_toast"));
      await refresh();
    } catch (caught) {
      const text = message(caught);
      setError(text);
      onError(text);
    } finally {
      setReviewBusyId(null);
    }
  }

  async function copyValue(value: string) {
    try {
      await navigator.clipboard.writeText(value);
      toast.ok(t("ui_copied"));
    } catch (caught) {
      toast.error(errorMessage(caught));
    }
  }

  function stateLabel(state: CandidateInterviewView["state"]): string {
    if (state === "draft") return t("cint_state_draft");
    if (state === "sent") return t("cint_state_sent");
    if (state === "opened") return t("cint_state_opened");
    if (state === "in_progress") return t("cint_state_in_progress");
    if (state === "submitted") return t("cint_state_submitted");
    return t("cint_state_reviewed");
  }

  function stateTone(state: CandidateInterviewView["state"]): "ok" | "info" | "warn" | "neutral" {
    if (state === "reviewed") return "ok";
    if (state === "submitted") return "info";
    if (state === "draft") return "warn";
    if (state === "sent" || state === "opened" || state === "in_progress") return "info";
    return "neutral";
  }

  const questionsValid = questions.every((item) => item.text.trim().length > 0);

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("cint_title")} <span className="pill">{list.length}</span>
        </div>
        <button
          className="btn sm"
          type="button"
          disabled={busy || readOnly}
          title={readOnly ? t("role_readonly_note") : undefined}
          onClick={() => {
            setQuestions(defaultInterviewQuestions());
            setCreateError(null);
            setCreateOpen(true);
          }}
        >
          <Plus size={13} /> {t("cint_new")}
        </button>
      </div>
      {error ? <ErrorBox>{error}</ErrorBox> : null}
      {invite ? (
        <div className="notice" role="status" style={{ marginBottom: 10 }}>
          <AlertTriangle size={15} />
          <div className="grid" style={{ gap: 6, flex: 1, minWidth: 0 }}>
            <div style={{ fontWeight: 600 }}>{t("cint_invite_once_title")}</div>
            <div className="small">{t("cint_invite_once_warning")}</div>
            <div className="row" style={{ gap: 6 }}>
              <input
                readOnly
                value={invite.invite_path}
                className="mono"
                aria-label={t("cint_invite_path")}
                style={{ flex: 1, minWidth: 0 }}
              />
              <button
                className="btn sm"
                type="button"
                onClick={() => void copyValue(invite.invite_path)}
              >
                <ClipboardCopy size={13} /> {t("cint_copy")}
              </button>
            </div>
            <div className="row" style={{ gap: 6 }}>
              <input
                readOnly
                value={invite.invite_token}
                className="mono"
                aria-label={t("cint_invite_token")}
                style={{ flex: 1, minWidth: 0 }}
              />
              <button
                className="btn sm"
                type="button"
                onClick={() => void copyValue(invite.invite_token)}
              >
                <ClipboardCopy size={13} /> {t("cint_copy")}
              </button>
            </div>
          </div>
        </div>
      ) : null}
      {interviews.isLoading ? (
        <div className="small muted">{t("common_loading")}</div>
      ) : interviews.isError ? (
        <div className="row small" style={{ gap: 6 }}>
          <span style={{ color: "var(--danger)" }}>{message(interviews.error)}</span>
          <button className="btn ghost sm" type="button" onClick={() => void interviews.refetch()}>
            {t("retry")}
          </button>
        </div>
      ) : list.length === 0 ? (
        <div className="small muted">{t("cint_none")}</div>
      ) : (
        <div className="grid" style={{ gap: 8 }}>
          {list.map((session) => (
            <div className="card card-pad" key={session.id}>
              <div className="row" style={{ justifyContent: "space-between", gap: 8 }}>
                <div className="row" style={{ gap: 6, flexWrap: "wrap" }}>
                  <StatusPill tone={stateTone(session.state)} label={stateLabel(session.state)} />
                  {session.expired ? (
                    <StatusPill tone="bad" label={t("cint_expired")} />
                  ) : null}
                </div>
                <span className="small faint">
                  {t("cint_question_count", { count: session.questions.length })}
                  {session.expires_at != null
                    ? ` · ${t("cint_expires", {
                        date: formatDate(new Date(session.expires_at * 1000).toISOString()),
                      })}`
                    : ""}
                </span>
              </div>
              {session.approved_by ? (
                <div className="small muted" style={{ marginTop: 4 }}>
                  {t("cint_approved_by", { name: session.approved_by })}
                </div>
              ) : null}
              {session.answers.length > 0 ? (
                <div className="grid" style={{ gap: 6, marginTop: 8 }}>
                  <div className="small" style={{ fontWeight: 600 }}>
                    {t("cint_answers_title")}
                  </div>
                  {session.answers.map((answer) => {
                    const question = session.questions.find(
                      (item) => item.id === answer.question_id,
                    );
                    return (
                      <div className="small" key={answer.question_id}>
                        <div style={{ fontWeight: 550 }}>
                          {question?.text ?? answer.question_id}
                        </div>
                        <div className="muted" style={{ whiteSpace: "pre-wrap" }}>
                          {answer.text}
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : null}
              <div className="row" style={{ gap: 6, marginTop: 8, flexWrap: "wrap" }}>
                {session.state === "draft" && !session.approved_by ? (
                  <button
                    className="btn sm"
                    type="button"
                    disabled={busy || readOnly}
                    title={readOnly ? t("role_readonly_note") : undefined}
                    onClick={() => setApproveFor(session)}
                  >
                    {t("cint_approve")}
                  </button>
                ) : null}
                {session.state === "draft" && session.approved_by ? (
                  <button
                    className="btn sm primary"
                    type="button"
                    disabled={busy || readOnly}
                    title={readOnly ? t("role_readonly_note") : undefined}
                    onClick={() => void sendInterview(session)}
                  >
                    {busy ? t("cint_sending") : t("cint_send")}
                  </button>
                ) : null}
                {session.state === "submitted" ? (
                  <button
                    className="btn sm primary"
                    type="button"
                    disabled={reviewBusyId === session.id || readOnly}
                    title={readOnly ? t("role_readonly_note") : undefined}
                    onClick={() => void markReviewed(session)}
                  >
                    {t("cint_mark_reviewed")}
                  </button>
                ) : null}
              </div>
            </div>
          ))}
        </div>
      )}
      {createOpen ? (
        <Modal
          title={t("cint_new_title")}
          subtitle={t("cint_new_hint")}
          onClose={() => setCreateOpen(false)}
          footer={
            <>
              <button className="btn" type="button" onClick={() => setCreateOpen(false)}>
                {t("cancel")}
              </button>
              <button
                className="btn primary"
                type="submit"
                form="cint-create-form"
                disabled={createBusy || readOnly || !questionsValid}
              >
                {createBusy ? t("common_saving") : t("cint_create")}
              </button>
            </>
          }
        >
          <form id="cint-create-form" onSubmit={createDraft} className="grid" style={{ gap: 10 }}>
            {questions.map((question, index) => (
              <div className="card card-pad" key={question.id}>
                <div className="row" style={{ gap: 8, alignItems: "center", marginBottom: 6 }}>
                  <span className="pill">{question.id}</span>
                  <span className="small muted">
                    {t("cint_question_label", { index: index + 1 })}
                  </span>
                </div>
                <Field label={t("cint_question_text")}>
                  <textarea
                    value={question.text}
                    onChange={(event) =>
                      setQuestions((rows) =>
                        rows.map((row, at) =>
                          at === index ? { ...row, text: event.target.value } : row,
                        ),
                      )
                    }
                    rows={2}
                    required
                  />
                </Field>
                <Field label={t("cint_rubric_hint")}>
                  <input
                    value={question.rubric_hint}
                    onChange={(event) =>
                      setQuestions((rows) =>
                        rows.map((row, at) =>
                          at === index ? { ...row, rubric_hint: event.target.value } : row,
                        ),
                      )
                    }
                  />
                </Field>
              </div>
            ))}
            {createError ? <ErrorBox>{createError}</ErrorBox> : null}
          </form>
        </Modal>
      ) : null}
      {approveFor ? (
        <ReauthActionDialog
          title={t("cint_approve_title")}
          subtitle={t("cint_approve_sub")}
          confirmLabel={t("cint_approve")}
          onClose={() => setApproveFor(null)}
          onSubmit={async (password) => {
            await command("reauth", { password });
            await command<CandidateInterviewView>("approve_candidate_interview", {
              session_id: approveFor.id,
            });
            setApproveFor(null);
            toast.ok(t("cint_approved_toast"));
            await refresh();
          }}
        />
      ) : null}
    </div>
  );
}
