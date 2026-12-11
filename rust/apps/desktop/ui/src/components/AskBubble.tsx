import { useRef, useState } from "react";
import { CornerDownLeft, MessageCircle, Sparkles, X } from "lucide-react";
import { ErrorBox } from "./ui";
import { ProposalCard } from "./ProposalCard";
import { MarkdownText } from "./MarkdownText";
import { useAgent } from "./useAgent";
import { useT } from "../i18n";
import { canMutate } from "../roles";
import type { SessionView } from "../types";

/** Floating assistant bubble, available on every surface. It runs the same
 *  full-LLM agent as the Ask page through a compact dock, so the operator
 *  never leaves their current record to get answers or draft actions. */
export function AskBubble({ session }: { session?: SessionView }) {
  const readOnly = !canMutate(session?.role);
  const t = useT();
  const agent = useAgent();
  const [open, setOpen] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);

  function scrollDown() {
    requestAnimationFrame(() => scrollRef.current?.scrollTo({ top: 99999, behavior: "smooth" }));
  }

  return (
    <>
      <button
        className="ask-fab"
        type="button"
        onClick={() => setOpen((shown) => !shown)}
        aria-label={open ? t("ask_bubble_close") : t("ask_bubble_open")}
        title={open ? t("ask_bubble_close") : t("ask_bubble_open")}
        aria-expanded={open}
      >
        {open ? <X size={19} /> : <MessageCircle size={19} />}
      </button>
      {open ? (
        <section className="card ask-dock" aria-label={t("ask_bubble_open")}>
          <div className="ask-dock-head">
            <Sparkles size={14} />
            <span style={{ fontWeight: 650 }}>{t("ask_bubble_title")}</span>
            <span className="sub">{t("ask_assistant_sub")}</span>
            <button
              className="btn ghost sm"
              type="button"
              style={{ marginLeft: "auto" }}
              onClick={() => setOpen(false)}
              aria-label={t("ask_bubble_close")}
            >
              <X size={14} />
            </button>
          </div>
          <div className="ask-dock-scroll" ref={scrollRef}>
            <div className="bubble assistant">{t("ask_intro")}</div>
            {agent.items.map((item) =>
              item.role === "operator" ? (
                <div key={item.id} className="bubble operator">{item.body}</div>
              ) : item.proposal ? (
                <div key={item.id}>
                  <ProposalCard
                    item={item}
                    confirming={agent.confirming}
                    onConfirm={(entry, password) => { if (readOnly) { agent.setError(t("role_readonly_note")); return; } void agent.confirm(entry, password).then(scrollDown); }}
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
            {agent.busy ? <div className="small faint">{t("agent_working")}</div> : null}
            {agent.items.length === 0 ? (
              <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
                <button className="btn sm" type="button" style={{ height: "auto", padding: "6px 9px" }} disabled={readOnly} onClick={() => { if (readOnly) { agent.setError(t("role_readonly_note")); return; } void agent.send(t("ask_suggestion_headcount")).then(scrollDown); }}>
                  {t("ask_suggestion_headcount")}
                </button>
                <button className="btn sm" type="button" style={{ height: "auto", padding: "6px 9px" }} disabled={readOnly} onClick={() => { if (readOnly) { agent.setError(t("role_readonly_note")); return; } void agent.send(t("ask_suggestion_record_leave")).then(scrollDown); }}>
                  {t("ask_suggestion_record_leave")}
                </button>
              </div>
            ) : null}
          </div>
          <form
            className="chat-input"
            onSubmit={(event) => {
              event.preventDefault();
              const data = new FormData(event.currentTarget);
              const value = String(data.get("q") ?? "");
              if (!value.trim() || agent.busy) return;
              if (readOnly) { agent.setError(t("role_readonly_note")); return; }
              event.currentTarget.reset();
              void agent.send(value).then(scrollDown);
            }}
          >
            <input
              name="q"
              placeholder={t("ask_placeholder")}
              aria-label={t("ask_aria")}
              autoComplete="off"
              autoFocus
            />
            <button className="btn primary" type="submit" disabled={agent.busy} aria-label={t("ask_submit")}>
              {agent.busy ? "…" : <CornerDownLeft size={14} />}
            </button>
          </form>
          {agent.error ? (
            <div style={{ padding: "0 12px 12px" }}>
              <ErrorBox>{agent.error}</ErrorBox>
            </div>
          ) : null}
        </section>
      ) : null}
    </>
  );
}
