import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  CalendarDays,
  CheckCircle2,
  FileText,
  Mail,
  Send,
  Wallet as WalletIcon,
} from "lucide-react";
import { command, formatDate, formatDateTime, formatIdr } from "../api";
import type {
  Application,
  Candidate,
  CandidateMessage,
  Employee,
  FeedbackReport,
  InterviewSlot,
  Offer,
  ScheduleProposal,
} from "../types";
import { ErrorBox, Field, Modal, StatusPill } from "../components/ui";
import { useT } from "../i18n";

function message(caught: unknown): string {
  if (typeof caught === "object" && caught && "message" in caught) {
    return String((caught as { message: unknown }).message);
  }
  return String(caught);
}

function downloadText(filename: string, text: string, mime: string) {
  const url = URL.createObjectURL(new Blob([text], { type: mime }));
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  window.setTimeout(() => URL.revokeObjectURL(url), 1_000);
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
}: {
  application: Application;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);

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
            </div>
          ))}
        </div>
      )}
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
  const now = new Date();
  now.setDate(now.getDate() + 2);
  now.setHours(10, 0, 0, 0);
  const [startsAt, setStartsAt] = useState(toLocalInput(now.toISOString()));
  const [duration, setDuration] = useState("60");
  const [mode, setMode] = useState<InterviewSlot["mode"]>("remote");
  const [location, setLocation] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("propose_schedule", {
        application_id: application.id,
        slots: [
          {
            starts_at: new Date(startsAt).toISOString(),
            duration_minutes: Number(duration),
            mode,
            location: location || null,
          },
        ],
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
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="schedule-form" type="submit" disabled={busy || !startsAt}>
            {busy ? t("schedule_proposing") : t("schedule_propose_slot")}
          </button>
        </>
      }
    >
      <form id="schedule-form" onSubmit={submit} className="form-grid">
        <Field label={t("schedule_starts_at")} span>
          <input
            type="datetime-local"
            value={startsAt}
            onChange={(event) => setStartsAt(event.target.value)}
            required
          />
        </Field>
        <Field label={t("schedule_duration")}>
          <input
            type="number"
            min="15"
            max="480"
            value={duration}
            onChange={(event) => setDuration(event.target.value)}
          />
        </Field>
        <Field label={t("schedule_mode")}>
          <select value={mode} onChange={(event) => setMode(event.target.value as InterviewSlot["mode"])}>
            <option value="remote">{t("schedule_remote")}</option>
            <option value="onsite">{t("schedule_onsite")}</option>
            <option value="phone">{t("schedule_phone")}</option>
          </select>
        </Field>
        {mode === "onsite" ? (
          <Field label={t("schedule_location")} span hint={t("schedule_location_hint")}>
            <input value={location} onChange={(event) => setLocation(event.target.value)} placeholder={t("schedule_location_placeholder")} />
          </Field>
        ) : null}
        {error ? <div className="span-2"><ErrorBox>{error}</ErrorBox></div> : null}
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
  onError,
}: {
  application: Application;
  jobTitle: string;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [approveOpen, setApproveOpen] = useState(false);
  const [signFor, setSignFor] = useState<Offer | null>(null);
  const [busy, setBusy] = useState(false);
  const [hired, setHired] = useState<string | null>(null);

  const offers = useQuery({
    queryKey: ["offers", application.id],
    queryFn: () => command<Offer[]>("list_offers", { application_id: application.id }),
  });

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["offers", application.id] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
      queryClient.invalidateQueries({ queryKey: ["applications"] }),
    ]);
  }

  async function act(action: () => Promise<unknown>) {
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
                  <button className="btn sm primary" disabled={busy} onClick={() => setApproveOpen(true)}>
                    {t("common_approve")}
                  </button>
                ) : null}
                {offer.status === "approved" ? (
                  <button className="btn sm" disabled={busy} onClick={() => act(() => command("send_offer", { offer_id: offer.id }))}>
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
                {offer.letter_document_id ? <span className="pill">{t("offer_letter_ready")}</span> : null}
                {offer.status === "sent" ? (
                  <>
                    <button
                      className="btn sm primary"
                      disabled={busy}
                      onClick={() => setSignFor(offer)}
                    >
                      {t("offer_sign")}
                    </button>
                    <button className="btn sm" disabled={busy} onClick={() => act(() => command("decline_offer", { offer_id: offer.id, reason: "candidate declined the offer" }))}>
                      {t("offer_decline")}
                    </button>
                  </>
                ) : null}
                {offer.status === "accepted" ? (
                  <button
                    className="btn sm primary"
                    disabled={busy}
                    onClick={() =>
                      act(async () => {
                        const employee = await command<Employee>("onboard_accepted_offer", { offer_id: offer.id });
                        setHired(employee.full_name);
                        await queryClient.invalidateQueries({ queryKey: ["employees"] });
                        await queryClient.invalidateQueries({ queryKey: ["onboarding"] });
                      })
                    }
                  >
                    {t("offer_create_employee")}
                  </button>
                ) : null}
              </div>
              {hired ? <div className="small" style={{ color: "var(--success)", marginTop: 6 }}>{t("offer_hired", { name: hired })}</div> : null}
              {signFor ? (
                <SignOfferDialog
                  offer={signFor}
                  onClose={() => setSignFor(null)}
                  onSigned={async () => {
                    setSignFor(null);
                    await refresh();
                  }}
                  onError={onError}
                />
              ) : null}
              {approveOpen ? (
                <ApproveOfferDialog
                  offer={offer}
                  onClose={() => setApproveOpen(false)}
                  onApproved={async () => {
                    setApproveOpen(false);
                    await refresh();
                  }}
                  onError={onError}
                />
              ) : null}
            </div>
          ))}
        </div>
      )}
      {open ? (
        <OfferDialog
          application={application}
          jobTitle={jobTitle}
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
  onClose,
  onCreated,
  onError,
}: {
  application: Application;
  jobTitle: string;
  onClose: () => void;
  onCreated: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const [title, setTitle] = useState(jobTitle);
  const [salary, setSalary] = useState("12000000");
  const [startDate, setStartDate] = useState("");
  const [expiresOn, setExpiresOn] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("create_offer", {
        application_id: application.id,
        position_title: title,
        salary_sen: salary ? Math.round(Number(salary) * 100) : null,
        start_date: startDate || null,
        expires_on: expiresOn || null,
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
      subtitle={t("offer_draft_subtitle")}
      onClose={onClose}
      footer={
        <>
          <button className="btn" onClick={onClose} type="button">{t("cancel")}</button>
          <button className="btn primary" form="offer-form" type="submit" disabled={busy || !title}>
            {busy ? t("common_saving") : t("offer_save_draft")}
          </button>
        </>
      }
    >
      <form id="offer-form" onSubmit={submit} className="form-grid">
        <Field label={t("offer_position")} span>
          <input value={title} onChange={(event) => setTitle(event.target.value)} required />
        </Field>
        <Field label={t("offer_salary")}>
          <input type="number" min="0" value={salary} onChange={(event) => setSalary(event.target.value)} />
        </Field>
        <Field label={t("offer_start_date")}>
          <input type="date" value={startDate} onChange={(event) => setStartDate(event.target.value)} />
        </Field>
        <Field label={t("offer_expires_on")}>
          <input type="date" value={expiresOn} onChange={(event) => setExpiresOn(event.target.value)} />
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
          <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoFocus />
        </Field>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

function SignOfferDialog({
  offer,
  onClose,
  onSigned,
  onError,
}: {
  offer: Offer;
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
}: {
  application: Application;
  candidate: Candidate;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);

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
                <button className="btn sm" style={{ marginTop: 8 }} disabled={busy} onClick={() => act(() => queueWithReauth(item.id, t))}>
                  {t("message_queue")}
                </button>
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
                      onClick={() => void navigator.clipboard.writeText(item.body)}
                    >
                      {t("message_copy")}
                    </button>
                  )}
                  <button className="btn sm" style={{ marginTop: 8, marginLeft: 6 }} disabled={busy} onClick={() => act(() => command("mark_message_sent", { message_id: item.id }))}>
                    <Send size={13} /> {t("message_mark_sent")}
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
          onClose={() => setOpen(false)}
          onDrafted={async () => {
            setOpen(false);
            await refresh();
          }}
          onError={onError}
        />
      ) : null}
    </div>
  );
}

async function queueWithReauth(messageId: string, t: ReturnType<typeof useT>): Promise<unknown> {
  const password = window.prompt(t("message_queue_prompt"));
  if (!password) throw new Error(t("message_queue_required"));
  await command("reauth", { password });
  return command("queue_message", { message_id: messageId });
}

function MessageDialog({
  application,
  candidate,
  onClose,
  onDrafted,
  onError,
}: {
  application: Application;
  candidate: Candidate;
  onClose: () => void;
  onDrafted: () => Promise<void>;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const [channel, setChannel] = useState<CandidateMessage["channel"]>("email");
  const [subject, setSubject] = useState(`Next steps for your application`);
  const [body, setBody] = useState(
    `Hi ${candidate.full_name},\n\nThank you for your time so far. We would like to invite you to the next step.\n\nBest regards,\nHR`,
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await command("draft_message", {
        candidate_id: candidate.id,
        application_id: application.id,
        kind: "interview",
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
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </Modal>
  );
}

// ---------------------------------------------------------------------------
// Feedback
// ---------------------------------------------------------------------------

export function FeedbackSection({
  application,
  onError,
}: {
  application: Application;
  onError: (error: string | null) => void;
}) {
  const t = useT();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);

  const feedback = useQuery({
    queryKey: ["feedback", application.id],
    queryFn: () => command<FeedbackReport | null>("feedback_for", { application_id: application.id }),
  });

  async function generate() {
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
        <button className="btn sm" disabled={busy} onClick={generate}>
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
