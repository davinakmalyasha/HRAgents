import { useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowRight, BookOpen, CornerDownLeft, MessageSquare, ShieldCheck, Sparkles } from "lucide-react";
import { command } from "../api";
import type { AskResponse, AskTurn, PolicyDocument } from "../types";
import type { Surface as NavSurface } from "../nav";
import { ErrorBox, Field } from "../components/ui";
import { useT } from "../i18n";
import type { StringKey } from "../i18n";

interface Message {
  role: "operator" | "assistant";
  body: string;
  citation?: string;
  providerUsed?: boolean;
}

const SUGGESTIONS: { prompt: string; labelKey: StringKey }[] = [
  { prompt: "What is our headcount?", labelKey: "ask_suggestion_headcount" },
  { prompt: "Who is on leave today?", labelKey: "ask_suggestion_leave" },
  { prompt: "What is the probation period for a new hire?", labelKey: "ask_suggestion_probation" },
  { prompt: "Can we reject a candidate above the merit floor?", labelKey: "ask_suggestion_reject" },
  { prompt: "What happens when consent is withdrawn?", labelKey: "ask_suggestion_consent" },
];

export function Ask({ onNavigate }: { onNavigate: (surface: NavSurface) => void }) {
  const t = useT();
  const queryClient = useQueryClient();
  const history = useQuery({
    queryKey: ["ask-history"],
    queryFn: () => command<AskTurn[]>("ask_history"),
  });
  const retention = useQuery({
    queryKey: ["ask-retention"],
    queryFn: () => command<number | null>("setting_get", { key: "ask.retention_days" }),
  });
  const [messages, setMessages] = useState<Message[]>([
    {
      role: "assistant",
      body: t("ask_intro"),
      citation: t("ask_citation_default"),
    },
  ]);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  void onNavigate;

  async function ask(question: string) {
    const value = question.trim();
    if (!value || busy) return;
    setBusy(true);
    setError(null);
    setMessages((current) => [...current, { role: "operator", body: value }]);
    setInput("");
    try {
      const answer = await command<AskResponse>("ask_assistant", { question: value });
      const citation = answer.citations.length > 0
        ? answer.citations.map((hit) => hit.title).join(" · ")
        : t("ask_no_source");
      setMessages((current) => [
        ...current,
        { role: "assistant", body: answer.body, citation, providerUsed: answer.provider_used },
      ]);
      await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
    } catch (caught) {
      setError(typeof caught === "object" && caught && "message" in caught ? String((caught as { message: unknown }).message) : String(caught));
    } finally {
      setBusy(false);
      requestAnimationFrame(() => scrollRef.current?.scrollTo({ top: 99999, behavior: "smooth" }));
    }
  }

  async function clearHistory() {
    setBusy(true);
    try {
      await command("ask_clear");
      setMessages((current) => current.slice(0, 1));
      await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
    } catch (caught) {
      setError(typeof caught === "object" && caught && "message" in caught ? String((caught as { message: unknown }).message) : String(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_ask")}</h1>
          <p>{t("ask_subtitle")}</p>
        </div>
        <div className="page-actions">
          <span className="pill"><ShieldCheck size={11} /> {t("reports_read_only")}</span>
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
            {messages.map((message, index) => (
              <div key={`${message.role}-${index}`}>
                <div className={`bubble ${message.role}`}>{message.body}</div>
                {message.citation ? <div className="citation">{message.citation}</div> : null}
                {message.providerUsed ? (
                  <div className="citation"><Sparkles size={11} /> {t("ask_provider_note")}</div>
                ) : null}
              </div>
            ))}
            {messages.length === 1 ? (
              <div className="grid" style={{ gap: 8 }}>
                <div className="small faint">{t("ask_try_one")}</div>
                <div className="row" style={{ flexWrap: "wrap", gap: 8 }}>
                  {SUGGESTIONS.map((suggestion) => (
                    <button
                      key={suggestion.prompt}
                      className="btn sm"
                      style={{ height: "auto", padding: "7px 10px", whiteSpace: "normal", textAlign: "left" }}
                      onClick={() => ask(suggestion.prompt)}
                    >
                      {t(suggestion.labelKey)}
                    </button>
                  ))}
                </div>
              </div>
            ) : null}
          </div>
          <form
            className="chat-input"
            onSubmit={(event) => {
              event.preventDefault();
              ask(input);
            }}
          >
            <input
              value={input}
              onChange={(event) => setInput(event.target.value)}
              placeholder={t("ask_placeholder")}
              aria-label={t("ask_aria")}
            />
            <button className="btn primary" type="submit" disabled={!input.trim() || busy}>
              {busy ? t("ask_asking") : <>{t("ask_submit")} <CornerDownLeft size={13} /></>}
            </button>
          </form>
          {error ? <ErrorBox>{error}</ErrorBox> : null}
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
                  onClick={() => ask(suggestion.prompt)}
                >
                  <span className="grow">
                    <span style={{ fontWeight: 520 }}>{t(suggestion.labelKey)}</span>
                  </span>
                  <ArrowRight size={14} className="faint" />
                </button>
              ))}
            </div>
          </section>

          <PolicyLibrary />

          <section className="card">
            <div className="card-head">
              <MessageSquare size={15} />
              <h2>{t("ask_history")}</h2>
              <span className="sub">
                {t("ask_history_meta", { count: (history.data ?? []).length, days: retention.data ?? 90 })}
              </span>
              <button className="btn ghost sm" style={{ marginLeft: "auto" }} onClick={clearHistory} disabled={busy || (history.data ?? []).length === 0}>
                {t("common_clear")}
              </button>
            </div>
            {(history.data ?? []).length === 0 ? (
              <div className="card-pad small muted">{t("ask_no_history")}</div>
            ) : (
              (history.data ?? []).slice(-8).reverse().map((turn, index) => (
                <button
                  key={`${turn.asked_at}-${index}`}
                  className="list-row"
                  style={{ width: "100%", border: 0, background: "transparent", textAlign: "left", cursor: "pointer" }}
                  onClick={() => ask(turn.question)}
                >
                  <span className="grow">
                    <span style={{ fontWeight: 520, display: "block" }}>{turn.question}</span>
                    <span className="small faint">{turn.answer.slice(0, 90)}{turn.answer.length > 90 ? "…" : ""}</span>
                  </span>
                </button>
              ))
            )}
          </section>

          <section className="card card-pad">
            <div style={{ fontWeight: 620 }}>{t("ask_sees_title")}</div>
            <ul className="small muted" style={{ margin: "8px 0 0", paddingLeft: 18, lineHeight: 1.7 }}>
              <li>{t("ask_sees_policies")}</li>
              <li>{t("ask_sees_imported")}</li>
              <li>{t("ask_sees_excerpts")}</li>
              <li>{t("ask_sees_amounts")}</li>
              <li>{t("ask_sees_offline")}</li>
            </ul>
          </section>

          <div className="notice">
            <ShieldCheck size={15} />
            <div>
              {t("ask_injection")}
            </div>
          </div>
        </aside>
      </div>
    </>
  );
}

function PolicyLibrary() {
  const t = useT();
  const queryClient = useQueryClient();
  const [slug, setSlug] = useState("");
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [error, setError] = useState<string | null>(null);
  const docs = useQuery({ queryKey: ["policy-docs"], queryFn: () => command<PolicyDocument[]>("list_policy_documents") });

  async function save(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    try {
      await command("save_policy_document", { doc: { slug, title, body, effective_from: null, owner: "HR" } });
      setSlug(""); setTitle(""); setBody("");
      await queryClient.invalidateQueries({ queryKey: ["policy-docs"] });
    } catch (caught) {
      setError(typeof caught === "object" && caught && "message" in caught ? String((caught as { message: unknown }).message) : String(caught));
    }
  }

  async function remove(existing: string) {
    try {
      await command("delete_policy_document", { slug: existing });
      await queryClient.invalidateQueries({ queryKey: ["policy-docs"] });
    } catch (caught) {
      setError(typeof caught === "object" && caught && "message" in caught ? String((caught as { message: unknown }).message) : String(caught));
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
            <button className="btn sm" onClick={() => remove(d.slug)}>{t("common_delete")}</button>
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
    </section>
  );
}
