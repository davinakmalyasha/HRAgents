import { useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowRight, BookOpen, CornerDownLeft, MessageSquare, ShieldCheck, Sparkles } from "lucide-react";
import { command } from "../api";
import type { AskResponse, AskTurn, PolicyDocument } from "../types";
import type { Surface as NavSurface } from "../nav";
import { ErrorBox, Field } from "../components/ui";

interface Message {
  role: "operator" | "assistant";
  body: string;
  citation?: string;
  providerUsed?: boolean;
}

const SUGGESTIONS = [
  "What is the probation period for a new hire?",
  "Can we reject a candidate above the merit floor?",
  "What does payroll need before sign-off?",
  "What happens when consent is withdrawn?",
];

export function Ask({ onNavigate }: { onNavigate: (surface: NavSurface) => void }) {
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
      body:
        "Ask about policy, leave, probation, payroll readiness, or a decision. I answer from the local policy corpus and cite the source. I never decide, send, or change a record on my own.",
      citation: "Local policy corpus · 5 documents indexed",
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
        : "No matching source in the local corpus";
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
          <h1>Ask</h1>
          <p>Policy answers with citations, scoped to this company's local documents.</p>
        </div>
        <div className="page-actions">
          <span className="pill"><ShieldCheck size={11} /> read-only</span>
        </div>
      </div>

      <div className="grid two-col">
        <section className="card chat">
          <div className="card-head">
            <MessageSquare size={15} />
            <h2>Policy assistant</h2>
            <span className="sub">cites, never decides</span>
          </div>
          <div className="chat-scroll" ref={scrollRef}>
            {messages.map((message, index) => (
              <div key={`${message.role}-${index}`}>
                <div className={`bubble ${message.role}`}>{message.body}</div>
                {message.citation ? <div className="citation">{message.citation}</div> : null}
                {message.providerUsed ? (
                  <div className="citation"><Sparkles size={11} /> phrased with the configured provider · citations unchanged</div>
                ) : null}
              </div>
            ))}
            {messages.length === 1 ? (
              <div className="grid" style={{ gap: 8 }}>
                <div className="small faint">Try one of these</div>
                <div className="row" style={{ flexWrap: "wrap", gap: 8 }}>
                  {SUGGESTIONS.map((suggestion) => (
                    <button
                      key={suggestion}
                      className="btn sm"
                      style={{ height: "auto", padding: "7px 10px", whiteSpace: "normal", textAlign: "left" }}
                      onClick={() => ask(suggestion)}
                    >
                      {suggestion}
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
              placeholder="Ask about leave, probation, payroll, or a decision…"
              aria-label="Ask a policy question"
            />
            <button className="btn primary" type="submit" disabled={!input.trim() || busy}>
              {busy ? "Asking…" : <>Ask <CornerDownLeft size={13} /></>}
            </button>
          </form>
          {error ? <ErrorBox>{error}</ErrorBox> : null}
        </section>

        <aside className="grid" style={{ alignContent: "start" }}>
          <section className="card">
            <div className="card-head">
              <BookOpen size={15} />
              <h2>Suggested questions</h2>
            </div>
            <div style={{ padding: 10 }}>
              {SUGGESTIONS.map((suggestion) => (
                <button
                  key={suggestion}
                  className="list-row"
                  style={{ width: "100%", border: 0, background: "transparent", textAlign: "left", cursor: "pointer", borderRadius: 8 }}
                  onClick={() => ask(suggestion)}
                >
                  <span className="grow">
                    <span style={{ fontWeight: 520 }}>{suggestion}</span>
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
              <h2>History</h2>
              <span className="sub">
                {(history.data ?? []).length} turn(s) · {retention.data ?? 90}-day retention
              </span>
              <button className="btn ghost sm" style={{ marginLeft: "auto" }} onClick={clearHistory} disabled={busy || (history.data ?? []).length === 0}>
                Clear
              </button>
            </div>
            {(history.data ?? []).length === 0 ? (
              <div className="card-pad small muted">No saved turns yet. Questions persist across restarts.</div>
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
            <div style={{ fontWeight: 620 }}>What Ask can see</div>
            <ul className="small muted" style={{ margin: "8px 0 0", paddingLeft: 18, lineHeight: 1.7 }}>
              <li>Policy rules built into this company's local corpus, with citations.</li>
              <li>Your imported policies below — same citations, same refuse-to-guess rule.</li>
              <li>Counts and balances returned by a read-only tool.</li>
              <li>No payroll amounts beyond what your session can already open.</li>
              <li>Offline by default; a configured provider may rephrase the answer — citations never change.</li>
            </ul>
          </section>

          <div className="notice">
            <ShieldCheck size={15} />
            <div>
              Prompt injection from a CV is treated as data. The assistant has no command surface and
              cannot approve, reject, erase, or export.
            </div>
          </div>
        </aside>
      </div>
    </>
  );
}

function PolicyLibrary() {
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
      <div style={{ fontWeight: 620 }}>Company policies · {(docs.data ?? []).length}</div>
      <div className="small muted" style={{ marginTop: 4 }}>Imported text is searchable with citations. Same refuse-to-guess rule.</div>
      <div className="grid" style={{ gap: 6, marginTop: 8 }}>
        {(docs.data ?? []).map((d) => (
          <div key={d.slug} className="row small" style={{ justifyContent: "space-between", gap: 8 }}>
            <span><strong>{d.title}</strong> <span className="faint">· {d.slug}</span></span>
            <button className="btn sm" onClick={() => remove(d.slug)}>Delete</button>
          </div>
        ))}
        {(docs.data ?? []).length === 0 ? <div className="small faint">No imported policies yet. Add cuti, probation, or payroll rules.</div> : null}
      </div>
      <form onSubmit={save} className="grid" style={{ gap: 8, marginTop: 10 }}>
        <Field label="Slug"><input value={slug} onChange={(e) => setSlug(e.target.value)} placeholder="cuti-tahunan" required /></Field>
        <Field label="Title"><input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Cuti tahunan" required /></Field>
        <Field label="Body"><textarea value={body} onChange={(e) => setBody(e.target.value)} placeholder="Karyawan mendapat 12 hari cuti…" style={{ minHeight: 80 }} required /></Field>
        <button className="btn primary sm" type="submit" disabled={!slug.trim() || !title.trim() || body.trim().length < 10}>Save policy</button>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
      </form>
    </section>
  );
}
