import { useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ClipboardList, FileText, Mic, Send, Sparkles } from "lucide-react";
import { command } from "../api";
import type {
  Application,
  InterviewQuestion,
  InterviewView,
  Rubric,
  ScorecardRating,
  TranscriptEvidence,
} from "../types";
import { ErrorBox, Field, StatusPill, errorMessage } from "../components/ui";
import { useT } from "../i18n";
import { canMutate } from "../roles";
import type { SessionView } from "../types";

function parseRubric(json: string): Rubric {
  try {
    return JSON.parse(json) as Rubric;
  } catch {
    return { id: "", name: "", merit_floor_bp: 0, sigma_limit_bp: 0, dimensions: [] };
  }
}

function parseQuestions(json: string): InterviewQuestion[] {
  try {
    const parsed = JSON.parse(json) as InterviewQuestion[];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function parseEvidence(json: string): TranscriptEvidence[] {
  try {
    const parsed = JSON.parse(json) as TranscriptEvidence[];
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

/**
 * AI-assisted interview panel. The model drafts the guide, extracts quotes,
 * and drafts the summary; the signed-in interviewer rates 1–5. Nothing here
 * sends a message or advances the stage automatically.
 */
export function InterviewSection({
  application,
  onError,
  session,
}: {
  application: Application;
  onError: (error: string | null) => void;
  session?: SessionView;
}) {
  const readOnly = !canMutate(session?.role);
  const t = useT();
  const queryClient = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [activeId, setActiveId] = useState<string | null>(null);

  const sessions = useQuery({
    queryKey: ["interviews", application.id],
    queryFn: () =>
      command<InterviewView[]>("list_interview_sessions", { application_id: application.id }),
  });

  const list = sessions.data ?? [];
  const active = list.find((view) => view.session.id === activeId) ?? list[0] ?? null;

  useEffect(() => {
    if (!activeId && list[0]) setActiveId(list[0].session.id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [list.length]);

  async function act(action: () => Promise<unknown>) {
    if (busy) return null;
    if (readOnly) { onError(t("role_readonly_note")); return null; }
    setBusy(true);
    onError(null);
    try {
      const result = await action();
      await queryClient.invalidateQueries({ queryKey: ["interviews", application.id] });
      await queryClient.invalidateQueries({ queryKey: ["today"] });
      return result;
    } catch (caught) {
      onError(errorMessage(caught));
      return null;
    } finally {
      setBusy(false);
    }
  }

  const eligible = application.stage === "interview" || application.stage === "offer";

  return (
    <div>
      <div className="row" style={{ justifyContent: "space-between", marginBottom: 8 }}>
        <div style={{ fontWeight: 620 }}>{t("interview_title")}</div>
        <button
          className="btn sm"
          disabled={busy || !eligible}
          onClick={() =>
            void act(async () => {
              const session = await command<{ id: string }>("create_interview_session", {
                application_id: application.id,
                schedule_proposal_id: null,
              });
              setActiveId(session.id);
            })
          }
        >
          <Mic size={13} /> {t("interview_start")}
        </button>
      </div>
      <div className="small muted" style={{ marginBottom: 8 }}>
        {t("interview_subtitle")}
      </div>
      {!sessions.isLoading && !sessions.error && list.length === 0 ? (
        <div className="small muted">{t("interview_none")}</div>
      ) : sessions.error ? (
        <ErrorBox>{errorMessage(sessions.error)}</ErrorBox>
      ) : sessions.isLoading ? (
        <div className="small muted">{t("loading")}</div>
      ) : active ? (
        <InterviewSessionCard key={active.session.id} view={active} busy={busy} act={act} t={t} />
      ) : null}
      {list.length > 1 ? (
        <div className="row" style={{ gap: 6, marginTop: 8, flexWrap: "wrap" }}>
          {list.map((view) => (
            <button
              key={view.session.id}
              className="btn sm"
              disabled={view.session.id === (active?.session.id ?? "")}
              onClick={() => setActiveId(view.session.id)}
            >
              {view.session.status} · {new Date(view.session.created_at).toLocaleDateString()}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}

type ActFn = (action: () => Promise<unknown>) => Promise<unknown>;

function InterviewSessionCard({
  view,
  busy,
  act,
  t,
}: {
  view: InterviewView;
  busy: boolean;
  act: ActFn;
  t: ReturnType<typeof useT>;
}) {
  const { session, aggregate } = view;
  const rubric = useMemo(() => parseRubric(session.rubric_json), [session.rubric_json]);
  const guide = useMemo(() => parseQuestions(session.guide_json), [session.guide_json]);
  const aiEvidence = useMemo(() => parseEvidence(session.evidence_json), [session.evidence_json]);

  const [guideDraft, setGuideDraft] = useState<InterviewQuestion[]>(guide);
  const [transcript, setTranscript] = useState("");
  const [consentAttested, setConsentAttested] = useState(false);
  const [ratings, setRatings] = useState<Record<string, number>>({});
  const [rationales, setRationales] = useState<Record<string, string>>({});
  const [picked, setPicked] = useState<Record<string, boolean>>({});
  const [summaryDraft, setSummaryDraft] = useState(session.summary_ai ?? "");
  const [localError, setLocalError] = useState<string | null>(null);

  useEffect(() => {
    setGuideDraft(guide);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.id, session.guide_json]);

  useEffect(() => {
    setSummaryDraft(session.summary_ai ?? session.summary_final ?? "");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.id, session.summary_ai]);

  // Switching sessions must not carry typed transcript/ratings into
  // another candidate's interview (they could be saved against the
  // wrong session).
  useEffect(() => {
    setTranscript("");
    setRatings({});
    setRationales({});
    setPicked({});
    setConsentAttested(false);
    setLocalError(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session.id]);

  const confirmed = session.status === "debrief_confirmed";
  const submitted = session.status === "submitted" || confirmed;

  function togglePicked(index: number) {
    setPicked((current) => ({ ...current, [String(index)]: !current[String(index)] }));
  }

  function pickedFor(dimensionKey: string): TranscriptEvidence[] {
    return aiEvidence
      .map((item, index) => ({ item, index }))
      .filter(({ item, index }) => item.dimension_key === dimensionKey && picked[String(index)])
      .map(({ item }) => item);
  }

  async function saveScorecard(submit: boolean) {
    if (busy) return;
    const payload: ScorecardRating[] = rubric.dimensions
      .map((dimension) => ({
        dimension_key: dimension.key,
        rating: ratings[dimension.key] ?? 0,
        rationale: rationales[dimension.key] ?? "",
        evidence: [...pickedFor(dimension.key)],
      }))
      .filter((rating) => rating.rating > 0 || !submit);
    setLocalError(null);
    await act(async () => {
      try {
        await command("save_interview_scorecard", {
          session_id: session.id,
          ratings: payload,
          submit,
        });
      } catch (caught) {
        setLocalError(errorMessage(caught));
      }
    });
  }

  const flagLabel = (flag: string) => {
    if (flag === "no_submitted_scorecards") return t("interview_flag_no_submitted_scorecards");
    if (flag === "single_rater") return t("interview_flag_single_rater");
    return flag.replaceAll("_", " ");
  };

  return (
    <div className="card card-pad grid" style={{ gap: 14 }}>
      <div className="row" style={{ justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}>
        <StatusPill tone={confirmed ? "ok" : submitted ? "info" : "neutral"} label={session.status} />
        <span className="small faint">{t("interview_ai_consent_hint")}</span>
      </div>

      {localError ? <ErrorBox>{localError}</ErrorBox> : null}

      {/* Guide */}
      <div>
        <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
          <strong>{t("interview_generate_guide")}</strong>
          <button
            className="btn sm"
            disabled={busy || confirmed}
            onClick={() => void act(() => command("generate_interview_guide", { session_id: session.id }))}
          >
            <Sparkles size={13} /> {t("interview_generate_guide")}
          </button>
          <button
            className="btn sm primary"
            disabled={busy || confirmed || guideDraft.length === 0}
            onClick={() =>
              void act(() =>
                command("confirm_interview_guide", { session_id: session.id, questions: guideDraft }),
              )
            }
          >
            <ClipboardList size={13} /> {t("interview_confirm_guide")}
          </button>
        </div>
        <div className="small muted" style={{ margin: "4px 0 8px" }}>{t("interview_guide_hint")}</div>
        {guideDraft.length === 0 ? (
          <div className="small muted">{t("interview_none")}</div>
        ) : (
          guideDraft.map((question, index) => (
            <Field key={question.key} label={`${question.dimension_key}`}>
              <textarea
                rows={2}
                value={question.question}
                disabled={confirmed}
                onChange={(event) =>
                  setGuideDraft((current) =>
                    current.map((item, i) => (i === index ? { ...item, question: event.target.value } : item)),
                  )
                }
              />
              {question.basis_quote ? (
                <div className="small faint" style={{ marginTop: 2 }}>“{question.basis_quote}”</div>
              ) : null}
            </Field>
          ))
        )}
      </div>

      {/* Transcript */}
      {!confirmed ? (
        <div>
          <Field label={t("interview_transcript")} hint={t("interview_transcript_hint")}>
            <textarea
              rows={6}
              value={transcript}
              disabled={submitted}
              placeholder={t("interview_transcript_hint")}
              onChange={(event) => setTranscript(event.target.value)}
            />
          </Field>
          <label className="row" style={{ gap: 8, alignItems: "flex-start", margin: "6px 0" }}>
            <input
              type="checkbox"
              checked={consentAttested}
              onChange={(event) => setConsentAttested(event.target.checked)}
            />
            <span className="small">{t("interview_consent_attest")}</span>
          </label>
          <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
            <button
              className="btn sm"
              disabled={busy || submitted || !consentAttested || transcript.trim().length < 20}
              onClick={() =>
                void act(() =>
                  command("save_interview_transcript", {
                    session_id: session.id,
                    transcript,
                    consent_attested: consentAttested,
                  }),
                )
              }
            >
              <FileText size={13} /> {t("interview_save_transcript")}
            </button>
            <button
              className="btn sm ghost"
              disabled={busy || !session.transcript_document_id}
              onClick={() =>
                void act(async () => {
                  const text = await command<string>("read_interview_transcript", {
                    session_id: session.id,
                  });
                  setTranscript(text);
                })
              }
            >
              <FileText size={13} /> {t("interview_load_transcript")}
            </button>
            <button
              className="btn sm"
              disabled={busy || submitted || !session.transcript_document_id}
              onClick={() => void act(() => command("extract_interview_evidence", { session_id: session.id }))}
            >
              <Sparkles size={13} /> {t("interview_extract_evidence")}
            </button>
          </div>
          {aiEvidence.length > 0 ? (
            <div style={{ marginTop: 8 }}>
              <div className="small muted" style={{ marginBottom: 4 }}>{t("interview_evidence_hint")}</div>
              {aiEvidence.map((item, index) => (
                <label key={index} className="row" style={{ gap: 8, alignItems: "flex-start" }}>
                  <input
                    type="checkbox"
                    checked={Boolean(picked[String(index)])}
                    disabled={submitted}
                    onChange={() => togglePicked(index)}
                  />
                  <span className="small">
                    <strong>{item.dimension_key}:</strong> “{item.quote}”
                  </span>
                </label>
              ))}
            </div>
          ) : null}
        </div>
      ) : null}

      {/* Human scorecard */}
      {!submitted ? (
        <div>
          <div className="small muted" style={{ marginBottom: 8 }}>{t("interview_rate_hint")}</div>
          {rubric.dimensions.map((dimension) => (
            <div key={dimension.key} style={{ marginBottom: 10 }}>
              <div className="row" style={{ gap: 10, alignItems: "center", flexWrap: "wrap" }}>
                <strong>{dimension.label}</strong>
                <div className="row" role="radiogroup" aria-label={dimension.label} style={{ gap: 4 }}>
                  {[1, 2, 3, 4, 5].map((value) => (
                    <button
                      key={value}
                      type="button"
                      role="radio"
                      aria-checked={ratings[dimension.key] === value}
                      className={ratings[dimension.key] === value ? "btn sm primary" : "btn sm"}
                      onClick={() => setRatings((current) => ({ ...current, [dimension.key]: value }))}
                    >
                      {value}
                    </button>
                  ))}
                </div>
              </div>
              <Field label={t("interview_rationale")}>
                <input
                  value={rationales[dimension.key] ?? ""}
                  onChange={(event) =>
                    setRationales((current) => ({ ...current, [dimension.key]: event.target.value }))
                  }
                />
              </Field>
            </div>
          ))}
          <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
            <button className="btn sm" disabled={busy} onClick={() => void saveScorecard(false)}>
              {t("interview_save_draft")}
            </button>
            <button className="btn sm primary" disabled={busy} onClick={() => void saveScorecard(true)}>
              <Send size={13} /> {t("interview_submit_scorecard")}
            </button>
          </div>
        </div>
      ) : null}

      {/* Aggregate */}
      <div>
        <strong>{t("interview_aggregate")}</strong>
        {aggregate.submitted_scorecards === 0 ? (
          <div className="small muted" style={{ marginTop: 4 }}>{t("interview_no_ratings")}</div>
        ) : (
          <div className="small" style={{ marginTop: 4 }}>
            {rubric.dimensions.map((dimension) => {
              const mean = aggregate.dimension_mean_centi[dimension.key];
              return (
                <div key={dimension.key}>
                  {dimension.label}: {mean === undefined ? "—" : `${(mean / 100).toFixed(2)}/5`}
                </div>
              );
            })}
            {aggregate.weighted_average_centi !== null ? (
              <div style={{ fontWeight: 620 }}>
                {(aggregate.weighted_average_centi / 100).toFixed(2)}/5
              </div>
            ) : null}
          </div>
        )}
        {aggregate.flags.length > 0 ? (
          <div className="small muted" style={{ marginTop: 4 }}>
            {t("interview_flags")}: {aggregate.flags.map(flagLabel).join(", ")}
          </div>
        ) : null}
      </div>

      {/* Submit + summary */}
      {session.status === "awaiting_ratings" ? (
        <button
          className="btn sm primary"
          disabled={busy}
          onClick={() => void act(() => command("submit_interview", { session_id: session.id }))}
        >
          <Send size={13} /> {t("interview_submit")}
        </button>
      ) : null}

      {submitted ? (
        <div>
          {confirmed ? (
            <>
              <div className="row" style={{ gap: 8, marginBottom: 6 }}>
                <StatusPill tone="ok" label={t("interview_confirmed")} />
              </div>
              <div className="small" style={{ whiteSpace: "pre-wrap" }}>{session.summary_final}</div>
            </>
          ) : (
            <>
              <Field label={t("interview_summary_draft")}>
                <textarea rows={6} value={summaryDraft} onChange={(event) => setSummaryDraft(event.target.value)} />
              </Field>
              <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                <button
                  className="btn sm"
                  disabled={busy}
                  onClick={() => void act(() => command("draft_interview_summary", { session_id: session.id }))}
                >
                  <Sparkles size={13} /> {t("interview_draft_summary")}
                </button>
                <button
                  className="btn sm primary"
                  disabled={busy || summaryDraft.trim().length < 20}
                  onClick={() =>
                    void act(() =>
                      command("confirm_interview_summary", { session_id: session.id, final_text: summaryDraft }),
                    )
                  }
                >
                  <ClipboardList size={13} /> {t("interview_confirm_summary")}
                </button>
              </div>
            </>
          )}
        </div>
      ) : null}
    </div>
  );
}
