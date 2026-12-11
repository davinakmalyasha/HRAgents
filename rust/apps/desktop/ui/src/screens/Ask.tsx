import { useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowRight, BookOpen, CornerDownLeft, MessageSquare } from "lucide-react";
import { command } from "../api";
import type { AskTurn, PolicyDocument } from "../types";
import type { Surface as NavSurface } from "../nav";
import { ConfirmDialog, ErrorBox, Field, errorMessage } from "../components/ui";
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
      <div className="page-head">
        <div>
          <h1>{t("nav_ask")}</h1>
          <p>{t("ask_subtitle")}</p>
        </div>
      </div>

      <div className="grid two-col">
        <section className="card chat">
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

        <aside className="grid" style={{ alignContent: "start" }}>
          <section className="card">
            <div className="card-head">
              <BookOpen size={15} />
              <h2>{t("ask_suggested")}</h2>
            </div>
            <div style={{ padding: 10 }}>
              {SUGGESTIONS.map((suggestion) => (
                <button
                  key={suggestion.prompt}
                  className="list-row"
                  style={{ width: "100%", border: 0, background: "transparent", textAlign: "left", cursor: "pointer", borderRadius: 8 }}
                  onClick={() => { if (readOnly) { agent.setError(t("role_readonly_note")); return; } void agent.send(suggestion.prompt).then(scrollDown); }}
                >
                  <span className="grow">
                    <span style={{ fontWeight: 520 }}>{t(suggestion.labelKey)}</span>
                  </span>
                  <ArrowRight size={14} className="faint" />
                </button>
              ))}
            </div>
          </section>

          <PolicyLibrary readOnly={readOnly} />

          <section className="card">
            <div className="card-head">
              <MessageSquare size={15} />
              <h2>{t("ask_history")}</h2>
              <span className="sub">
                {t("ask_history_meta", { count: (history.data ?? []).length, days: retention.data ?? 90 })}
              </span>
              {(history.data ?? []).length > 0 ? (
                <button className="btn ghost sm" style={{ marginLeft: "auto" }} onClick={() => setClearOpen(true)}>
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
              (history.data ?? []).slice(-8).reverse().map((turn, index) => (
                <button
                  key={`${turn.asked_at}-${index}`}
                  className="list-row"
                  style={{ width: "100%", border: 0, background: "transparent", textAlign: "left", cursor: "pointer" }}
                  onClick={() => {
                    agent.restore(turn);
                    scrollDown();
                  }}
                >
                  <span className="grow">
                    <span style={{ fontWeight: 520, display: "block" }}>{turn.question}</span>
                    <span className="small faint">{turn.answer.slice(0, 90)}{turn.answer.length > 90 ? "…" : ""}</span>
                  </span>
                </button>
              ))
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

function PolicyLibrary({ readOnly = false }: { readOnly?: boolean }) {
  const t = useT();
  const [slug, setSlug] = useState("");
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [deleteFor, setDeleteFor] = useState<PolicyDocument | null>(null);
  const docs = useQuery({ queryKey: ["policy-docs"], queryFn: () => command<PolicyDocument[]>("list_policy_documents") });

  async function save(e: React.FormEvent) {
    if (readOnly) return;
    e.preventDefault();
    setError(null);
    try {
      await command("save_policy_document", { doc: { slug, title, body, effective_from: null, owner: "HR" } });
      setSlug(""); setTitle(""); setBody("");
      await docs.refetch();
    } catch (caught) {
      setError(errorMessage(caught));
    }
  }

  async function remove(existing: string) {
    if (readOnly) return;
    try {
      await command("delete_policy_document", { slug: existing });
      await docs.refetch();
    } catch (caught) {
      setError(errorMessage(caught));
    }
  }

  return (
    <section className="card card-pad">
      <div style={{ fontWeight: 620 }}>{t("ask_policy_title", { count: (docs.data ?? []).length })}</div>
      <div className="small muted" style={{ marginTop: 4 }}>{t("ask_policy_hint")}</div>
      <div className="grid" style={{ gap: 6, marginTop: 8 }}>
        {(docs.data ?? []).map((d) => (
          <div key={d.slug} className="row small" style={{ justifyContent: "space-between", gap: 8 }}>
            <span><strong>{d.title}</strong> <span className="faint">· {d.slug}</span></span>
            <button className="btn sm" onClick={() => setDeleteFor(d)}>{t("common_delete")}</button>
          </div>
        ))}
        {(docs.data ?? []).length === 0 ? <div className="small faint">{t("ask_policy_empty")}</div> : null}
      </div>
      <form onSubmit={save} className="grid" style={{ gap: 8, marginTop: 10 }}>
        <Field label={t("ask_policy_slug")}><input value={slug} onChange={(e) => setSlug(e.target.value)} placeholder="cuti-tahunan" required /></Field>
        <Field label={t("ask_policy_title_label")}><input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Cuti tahunan" required /></Field>
        <Field label={t("ask_policy_body")}><textarea value={body} onChange={(e) => setBody(e.target.value)} placeholder="Karyawan mendapat 12 hari cuti…" style={{ minHeight: 80 }} required /></Field>
        <button className="btn primary sm" type="submit" disabled={!slug.trim() || !title.trim() || body.trim().length < 10}>{t("ask_policy_save")}</button>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
      {deleteFor ? (
        <ConfirmDialog
          title={t("ask_policy_delete_title")}
          body={t("ask_policy_delete_body", { title: deleteFor.title })}
          confirmLabel={t("common_delete")}
          danger
          onClose={() => setDeleteFor(null)}
          onConfirm={() => {
            const doc = deleteFor;
            setDeleteFor(null);
            void remove(doc.slug);
          }}
        />
      ) : null}
    </section>
  );
}
