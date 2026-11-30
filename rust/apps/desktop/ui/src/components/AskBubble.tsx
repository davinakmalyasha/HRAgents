import { useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { CornerDownLeft, MessageCircle, Sparkles, X } from "lucide-react";
import { command } from "../api";
import type { AskResponse } from "../types";
import { ErrorBox } from "./ui";
import { useT } from "../i18n";

interface BubbleMessage {
  role: "operator" | "assistant";
  body: string;
  citation?: string;
}

/** Floating assistant bubble, available on every surface. It asks the same
 *  local records backend as the Ask page through a compact dock, so the
 *  operator never leaves their current record to get a cited answer. */
export function AskBubble() {
  const t = useT();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [messages, setMessages] = useState<BubbleMessage[]>([
    { role: "assistant", body: t("ask_intro") },
  ]);
  const [input, setInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);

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
      setMessages((current) => [...current, { role: "assistant", body: answer.body, citation }]);
      await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
    } catch (caught) {
      setError(
        typeof caught === "object" && caught && "message" in caught
          ? String((caught as { message: unknown }).message)
          : String(caught),
      );
    } finally {
      setBusy(false);
      requestAnimationFrame(() => scrollRef.current?.scrollTo({ top: 99999, behavior: "smooth" }));
    }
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
            {messages.map((message, index) => (
              <div key={`${message.role}-${index}`}>
                <div className={`bubble ${message.role}`}>{message.body}</div>
                {message.citation ? <div className="citation">{message.citation}</div> : null}
              </div>
            ))}
            {messages.length === 1 ? (
              <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
                <button className="btn sm" type="button" style={{ height: "auto", padding: "6px 9px" }} onClick={() => void ask(t("ask_suggestion_headcount"))}>
                  {t("ask_suggestion_headcount")}
                </button>
                <button className="btn sm" type="button" style={{ height: "auto", padding: "6px 9px" }} onClick={() => void ask(t("ask_suggestion_leave"))}>
                  {t("ask_suggestion_leave")}
                </button>
              </div>
            ) : null}
          </div>
          <form
            className="chat-input"
            onSubmit={(event) => {
              event.preventDefault();
              void ask(input);
            }}
          >
            <input
              value={input}
              onChange={(event) => setInput(event.target.value)}
              placeholder={t("ask_placeholder")}
              aria-label={t("ask_aria")}
              autoFocus
            />
            <button className="btn primary" type="submit" disabled={!input.trim() || busy} aria-label={t("ask_submit")}>
              {busy ? "…" : <CornerDownLeft size={14} />}
            </button>
          </form>
          {error ? (
            <div style={{ padding: "0 12px 12px" }}>
              <ErrorBox>{error}</ErrorBox>
            </div>
          ) : null}
        </section>
      ) : null}
    </>
  );
}
