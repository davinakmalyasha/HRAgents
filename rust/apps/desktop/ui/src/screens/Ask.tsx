import { useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { CornerDownLeft, MessageSquare } from "lucide-react";
import { command, formatDateTime } from "../api";
import type { AskTurn } from "../types";
import type { Surface as NavSurface } from "../nav";
import { ConfirmDialog, ErrorBox, errorMessage } from "../components/ui";
import { ProposalCard } from "../components/ProposalCard";
import { MarkdownText } from "../components/MarkdownText";
import { useAgent } from "../components/useAgent";
import { useT } from "../i18n";
import { canMutate } from "../roles";
import type { SessionView } from "../types";
import type { StringKey } from "../i18n";

const SUGGESTIONS: { prompt: string; labelKey: StringKey }[] = [
  { prompt: "What is our headcount?", labelKey: "ask_suggestion_headcount" },
  { prompt: "Who is on leave today?", labelKey: "ask_suggestion_leave" },
  { prompt: "Record 3 days of annual leave for an employee starting next Monday (ask me for the name if needed)", labelKey: "ask_suggestion_record_leave" },
  { prompt: "Is payroll ready?", labelKey: "ask_suggestion_payroll" },
  { prompt: "What happens when consent is withdrawn?", labelKey: "ask_suggestion_consent" },
];

/** Plain-text rendering of a stored turn for the history preview: markdown
 *  markers are stripped (the answer body itself renders as markdown in the
 *  chat) and whitespace is collapsed so the CSS line-clamp owns truncation. */
function plainPreviewText(value: string): string {
  return value
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]*)\]\[[^\]]*\]/g, "$1")
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/```[a-zA-Z0-9_-]*\s?/g, " ")
    .replace(/`/g, "")
    .replace(/<\/?[a-zA-Z][^>]*>/g, " ")
    .replace(/\*\*\*([^*]+)\*\*\*/g, "$1")
    .replace(/___([^_]+)___/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/__([^_]+)__/g, "$1")
    .replace(/(^|[\s(])\*([^*\s][^*]*)\*(?=$|[\s).,!?:;])/g, "$1$2")
    .replace(/(^|[\s(])_([^_\s][^_]*?)_(?=$|[\s).,!?:;])/g, "$1$2")
    .replace(/~~([^~]+)~~/g, "$1")
    .replace(/^\s{0,3}#{1,6}\s+/gm, "")
    .replace(/^\s*>\s?/gm, "")
    .replace(/^\s*(?:[-*+]\s+|\d+[.)]\s+)/gm, "")
    .replace(/^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/gm, " ")
    .replace(/\s+/g, " ")
    .trim();
}

export function Ask({ onNavigate, session }: { onNavigate: (surface: NavSurface) => void; session?: SessionView }) {
  const readOnly = !canMutate(session?.role);
  const t = useT();
  const agent = useAgent();
  const [clearOpen, setClearOpen] = useState(false);
  const [clearing, setClearing] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const history = useQuery({
    queryKey: ["ask-history"],
    queryFn: () => command<AskTurn[]>("ask_history"),
  });
  const retention = useQuery({
    queryKey: ["ask-retention"],
    queryFn: () => command<number | null>("setting_get", { key: "ask.retention_days" }),
  });

  function scrollDown() {
    requestAnimationFrame(() => scrollRef.current?.scrollTo({ top: 99999, behavior: "smooth" }));
  }

  return (
    <>
      <div className="grid ask-layout">
        <section className="card chat ask-chat">
          <div className="card-head">
            <MessageSquare size={15} />
            <h2>{t("ask_assistant_title")}</h2>
            <span className="sub">{t("ask_assistant_sub")}</span>
          </div>
          <div className="chat-scroll" ref={scrollRef}>
            <div className="bubble assistant">{t("ask_intro")}</div>
            {agent.items.map((item) =>
              item.role === "operator" ? (
                <div key={item.id} className="bubble operator">{item.body}</div>
              ) : item.proposal ? (
                <div key={item.id}>
                  <ProposalCard
                    item={item}
                    confirming={agent.confirming}
                    onConfirm={(entry, password) => { void agent.confirm(entry, password).then(scrollDown); }}
                    onCancel={(entry) => agent.cancel(entry.id)}
                  />
                </div>
              ) : (
                <div key={item.id}>
                  <div className="bubble assistant"><MarkdownText text={item.body ?? ""} /></div>
                  {(item.citations ?? []).length > 0 ? (
                    <div className="citation">{item.citations!.join(" · ")}</div>
                  ) : null}
                </div>
              ),
            )}
            {agent.busy ? <div className="small faint" role="status" aria-live="polite">{t("agent_working")}</div> : null}
            {agent.items.length === 0 ? (
              <div className="grid" style={{ gap: 8 }}>
                <div className="small faint">{t("ask_try_one")}</div>
                <div className="row" style={{ flexWrap: "wrap", gap: 8 }}>
                  {SUGGESTIONS.map((suggestion) => (
                    <button
                      key={suggestion.prompt}
                      className="btn sm"
                      style={{ height: "auto", padding: "7px 10px", whiteSpace: "normal", textAlign: "left" }}
                      onClick={() => { if (readOnly) { agent.setError(t("role_readonly_note")); return; } void agent.send(suggestion.prompt).then(scrollDown); }}
                    >
                      {t(suggestion.labelKey)}
                    </button>
                  ))}
                </div>
              </div>
            ) : null}
          </div>
          <AgentInput
            onSend={(value) => { if (readOnly) { agent.setError(t("role_readonly_note")); return; } void agent.send(value).then(scrollDown); }}
            busy={agent.busy}
            onCancel={() => agent.cancelTurn()}
          />
          {agent.error ? (
            <div className="grid" style={{ gap: 8 }}>
              <ErrorBox>{agent.error}</ErrorBox>
              {agent.error.includes("E_PROVIDER_NOT_CONFIGURED") || agent.error.includes("Settings") ? (
                <button className="btn sm" type="button" onClick={() => onNavigate("settings")}>
                  {t("ask_open_settings")}
                </button>
              ) : null}
            </div>
          ) : null}
        </section>

        <aside className="ask-aside">
          <section className="card ask-history-card">
            <div className="card-head ask-history-head">
              <h2>{t("ask_history")}</h2>
              <span className="sub ask-history-count">
                {"· "}{t("ask_history_meta", { count: (history.data ?? []).length, days: retention.data ?? 90 })}
              </span>
              {(history.data ?? []).length > 0 ? (
                <button type="button" className="btn ghost sm ask-history-clear" onClick={() => setClearOpen(true)}>
                  {t("ask_clear_history")}
                </button>
              ) : null}
            </div>
            {clearOpen ? (
              <ConfirmDialog
                title={t("ask_clear_history_title")}
                body={t("ask_clear_history_body")}
                confirmLabel={t("ask_clear_history")}
                danger
                busy={clearing}
                onClose={() => setClearOpen(false)}
                onConfirm={() => {
                  setClearing(true);
                  void agent
                    .clear()
                    .then(() => {
                      setClearing(false);
                      setClearOpen(false);
                    })
                    .catch((caught) => {
                      // Stay open and surface the failure: closing as if
                      // it worked while history survived is a lie.
                      setClearing(false);
                      agent.setError(errorMessage(caught));
                    });
                }}
              />
            ) : null}
            {history.isError ? (
              <div className="card-pad">
                <ErrorBox>
                  {errorMessage(history.error)}{" "}
                  <button className="btn sm" type="button" onClick={() => void history.refetch()}>
                    {t("retry")}
                  </button>
                </ErrorBox>
              </div>
            ) : (history.data ?? []).length === 0 ? (
              <div className="card-pad small muted">{t("ask_no_history")}</div>
            ) : (
              <div className="ask-history-list">
                {(history.data ?? []).slice(-8).reverse().map((turn, index) => {
                  const preview = plainPreviewText(turn.answer);
                  return (
                    <button
                      type="button"
                      key={`${turn.asked_at}-${index}`}
                      className="ask-history-row"
                      onClick={() => {
                        agent.restore(turn);
                        scrollDown();
                      }}
                    >
                      <span className="ask-history-question">{plainPreviewText(turn.question)}</span>
                      {preview ? <span className="ask-history-preview muted">{preview}</span> : null}
                      {turn.asked_at ? (
                        <span className="ask-history-when faint">{formatDateTime(turn.asked_at)}</span>
                      ) : null}
                    </button>
                  );
                })}
              </div>
            )}
          </section>
        </aside>
      </div>
    </>
  );
}

export function AgentInput({
  onSend,
  busy,
  onCancel,
}: {
  onSend: (value: string) => void;
  busy: boolean;
  onCancel?: () => void;
}) {
  const t = useT();
  return (
    <form
      className="chat-input"
      onSubmit={(event) => {
        event.preventDefault();
        const data = new FormData(event.currentTarget);
        const value = String(data.get("q") ?? "");
        if (!value.trim() || busy) return;
        event.currentTarget.reset();
        onSend(value);
      }}
    >
      <input name="q" placeholder={t("ask_placeholder")} aria-label={t("ask_aria")} autoComplete="off" />
      <button className="btn primary" type="submit" disabled={busy}>
        {busy ? t("agent_working") : <>{t("ask_submit")} <CornerDownLeft size={13} /></>}
      </button>
      {busy && onCancel ? (
        <button className="btn ghost" type="button" onClick={onCancel}>
          {t("cancel")}
        </button>
      ) : null}
    </form>
  );
}
