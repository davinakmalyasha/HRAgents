import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  CalendarDays,
  CheckCircle2,
  Download,
  FileText,
  Mail,
  Send,
  Wallet as WalletIcon,
} from "lucide-react";
import { loadDocumentBytes } from "./Documents";
import { businessToday, command, downloadText, formatDate, formatDateTime, formatIdr } from "../api";
import type {
  Application,
  Candidate,
  CandidateMessage,
  Document,
  Employee,
  FeedbackReport,
  InterviewSlot,
  MessageTemplate,
  Offer,
  ScheduleProposal,
} from "../types";
import { ConfirmDialog, ErrorBox, Field, Modal, ReasonDialog, StatusPill, errorMessage, PasswordField, useToast } from "../components/ui";
import { useT } from "../i18n";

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
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [declineFor, setDeclineFor] = useState<ScheduleProposal | null>(null);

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

  const list = proposals.data ?? [];

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("schedule_interviews")} <span className="pill">{list.length}</span>
        </div>
        <button className="btn sm" disabled={busy} onClick={() => setOpen(true)}>
          <CalendarDays size={13} /> {t("schedule_propose")}
        </button>
      </div>
      {list.length === 0 ? (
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
                        disabled={busy}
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

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const valid = slots.filter((slot) => slot.startsAt);
      if (valid.length === 0) throw new Error(t("schedule_at_least_one"));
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
      onClose={onClose}
      wide
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="schedule-form" type="submit" disabled={busy || slots.some((slot) => !slot.startsAt)}>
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
                  required
                />
              </Field>
              <Field label={t("schedule_duration")}>
                <input
                  type="number"
                  min="15"
                  max="480"
                  value={slot.duration}
                  onChange={(event) => updateSlot(index, { duration: event.target.value })}
                />
              </Field>
              <Field label={t("schedule_mode")}>
                <select value={slot.mode} onChange={(event) => updateSlot(index, { mode: event.target.value as InterviewSlot["mode"] })}>
                  <option value="remote">{t("schedule_remote")}</option>
                  <option value="onsite">{t("schedule_onsite")}</option>
                  <option value="phone">{t("schedule_phone")}</option>
                </select>
              </Field>
              {slot.mode === "onsite" ? (
                <Field label={t("schedule_location")} span hint={t("schedule_location_hint")}>
                  <input value={slot.location} onChange={(event) => updateSlot(index, { location: event.target.value })} placeholder={t("schedule_location_placeholder")} />
                </Field>
              ) : null}
            </div>
          </div>
        ))}
        <div>
          <button
            className="btn sm"
            type="button"
            disabled={slots.length >= 5}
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
  onError,
  readOnly = false,
}: {
  application: Application;
  jobTitle: string;
  jobMeta?: string;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const toast = useToast();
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

  async function act(action: () => Promise<unknown>) {
    if (readOnly) { onError(t("role_readonly_note")); return; }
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

  const list = offers.data ?? [];

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("offer_title")} <span className="pill">{list.length}</span>
        </div>
        <button
          className="btn sm"
          disabled={busy || application.stage !== "offer"}
          title={application.stage === "offer" ? undefined : t("offer_move_first")}
          onClick={() => setOpen(true)}
        >
          <WalletIcon size={13} /> {t("offer_new")}
        </button>
      </div>
      {list.length === 0 ? (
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
                  <button className="btn sm" disabled={busy} onClick={() => setSendFor(offer)}>
                    {t("offer_mark_sent")}
                  </button>
                ) : null}
                {offer.status === "approved" || offer.status === "sent" ? (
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
                    <button className="btn sm" disabled={busy} onClick={() => act(() => downloadLetterFor(offer))}>
                      <Download size={13} /> {t("offer_download_letter")}
                    </button>
                  </>
                ) : null}
                {offer.status === "sent" ? (
                  <>
                    <button
                      className="btn sm primary"
                      disabled={busy}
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
              toast.ok(t("ui_action_done"));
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
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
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

  async function submit(event: React.FormEvent) {
    event.preventDefault();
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
          <button className="btn primary" form="sign-offer-form" type="submit" disabled={busy || !consent || !name.trim()}>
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
        <Field label={t("offer_legal_name")}>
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
  const [busy, setBusy] = useState(false);

  // The "Draft message" button in the application header opens this dialog.
  useEffect(() => {
    if (openSignal > 0) setOpen(true);
  }, [openSignal]);

  const messages = useQuery({
    queryKey: ["messages", application.id],
    queryFn: () => command<CandidateMessage[]>("list_messages", { application_id: application.id }),
  });

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["messages", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  async function act(action: () => Promise<unknown>) {
    if (readOnly) { onError(t("role_readonly_note")); return; }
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

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>
          {t("message_title")} <span className="pill">{list.length}</span>
        </div>
        <button className="btn sm" disabled={busy} onClick={() => setOpen(true)}>
          <Mail size={13} /> {t("message_draft")}
        </button>
        <button className="btn sm" disabled={busy} onClick={() => setReplyOpen(true)}>
          {t("message_record_reply")}
        </button>
      </div>
      {list.length === 0 ? (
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
            await refresh();
          }}
          onError={onError}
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
          }}
        />
      ) : null}
    </div>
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
