import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { command } from "../api";
import type { AgentProposalView, AgentResult, AskTurn } from "../types";

export interface AgentChatItem {
  id: number;
  role: "operator" | "assistant";
  body?: string;
  citations?: string[];
  proposal?: AgentProposalView;
  done?: string;
  cancelled?: boolean;
}

// Module-level store shared by the Ask page and the floating bubble: one
// thread, one in-flight send, everywhere. Hydrates once from persisted ask
// history so a reopened app (or a locked/unlocked session) shows the last
// exchanges instead of a blank slate.
const shared = {
  items: [] as AgentChatItem[],
  busy: false,
  confirming: false,
  confirmingId: null as number | null,
  operationId: null as string | null,
  error: null as string | null,
};
const listeners = new Set<() => void>();
let idCounter = 1;
let hydrated = false;
/** Incremented on every teardown/clear. Async completions capture the
 *  generation at dispatch and drop their results when it has moved, so an
 *  in-flight send/confirm/hydrate from a previous operator can never
 *  write into the next operator's thread (or flip its busy flags). */
let generation = 0;

function nextId(): number {
  return idCounter++;
}

function emit() {
  listeners.forEach((listener) => listener());
}

function errorText(caught: unknown): string {
  return typeof caught === "object" && caught && "message" in caught
    ? String((caught as { message: unknown }).message)
    : String(caught);
}

/** Drop the whole in-memory thread. Called on lock/logout so one
 *  operator's Ask conversation (including proposal cards with HR
 *  payloads) can never bleed into the next operator's session. The
 *  next mount re-hydrates from persisted history for whoever signed in. */
export function resetAgentStore(): void {
  generation += 1;
  shared.items = [];
  shared.busy = false;
  shared.confirming = false;
  shared.confirmingId = null;
  shared.operationId = null;
  shared.error = null;
  hydrated = false;
  emit();
}

/** The assistant item for a persisted turn, carrying proposal state
 *  (pending card / executed done line / cancelled) exactly as stored. */
function assistantItemFromTurn(turn: AskTurn): AgentChatItem {
  const persisted = turn.proposal ?? null;
  const citations = turn.citations?.map((hit) => hit.title);
  if (persisted && persisted.status === "pending") {
    return {
      role: "assistant",
      proposal: {
        kind: persisted.kind,
        title: persisted.title,
        summary: persisted.summary,
        payload: persisted.payload,
        missing: persisted.missing,
        requires_reauth: persisted.requires_reauth,
        proposal_id: persisted.id,
      },
      id: nextId(),
    };
  }
  if (persisted && persisted.status === "executed") {
    return {
      role: "assistant",
      body: turn.answer,
      citations,
      done: persisted.resolution ?? persisted.title,
      id: nextId(),
    };
  }
  if (persisted && persisted.status === "cancelled") {
    return {
      role: "assistant",
      body: turn.answer,
      proposal: {
        kind: persisted.kind,
        title: persisted.title,
        summary: persisted.summary,
        payload: persisted.payload,
        missing: persisted.missing,
        requires_reauth: persisted.requires_reauth,
        proposal_id: persisted.id,
      },
      cancelled: true,
      id: nextId(),
    };
  }
  return { role: "assistant", body: turn.answer, citations, id: nextId() };
}

/** Shared agent conversation for the Ask page and the floating bubble, so
 *  memory (persisted history) is identical on every surface. Restoring a
 *  history turn replays the stored exchange locally — it never re-bills a
 *  live LLM call. */
export function useAgent() {
  const queryClient = useQueryClient();
  const [, force] = useState(0);

  useEffect(() => {
    const listener = () => force((value) => value + 1);
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }, []);

  if (!hydrated) {
    hydrated = true;
    const gen = generation;
    void command<AskTurn[]>("ask_history")
      .then((turns) => {
        if (gen !== generation) return;
        if (shared.items.length === 0 && turns.length > 0) {
          const restored: AgentChatItem[] = [];
          // Show the last 10 turns, plus EVERY turn carrying a still-pending
          // proposal however old: dropping those cards would strand actions
          // the operator never confirmed or cancelled.
          const windowStart = Math.max(0, turns.length - 10);
          turns.forEach((turn, index) => {
            const pending = turn.proposal?.status === "pending";
            if (index < windowStart && !pending) return;
            restored.push({ role: "operator", body: turn.question, id: nextId() });
            restored.push(assistantItemFromTurn(turn));
          });
          shared.items = restored;
          emit();
        }
      })
      .catch(() => undefined);
  }

  function push(item: Omit<AgentChatItem, "id">) {
    const id = nextId();
    shared.items = [...shared.items, { ...item, id }];
    emit();
    return id;
  }

  async function send(question: string) {
    const value = question.trim();
    if (!value || shared.busy) return;
    const gen = generation;
    const operationId =
      typeof crypto !== "undefined" && "randomUUID" in crypto
        ? crypto.randomUUID()
        : `agent-${Date.now()}-${Math.random().toString(36).slice(2)}`;
    shared.busy = true;
    shared.operationId = operationId;
    shared.error = null;
    emit();
    push({ role: "operator", body: value });
    try {
      const result = await command<AgentResult>("agent_act", {
        question: value,
        operation_id: operationId,
      });
      if (gen !== generation) return;
      if (result.type === "reply") {
        push({ role: "assistant", body: result.body, citations: result.citations.map((hit) => hit.title) });
      } else {
        push({ role: "assistant", proposal: result.proposal });
      }
      await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
    } catch (caught) {
      if (gen !== generation) return;
      shared.error = errorText(caught);
      emit();
    } finally {
      if (gen === generation) {
        shared.busy = false;
        shared.operationId = null;
        emit();
      }
    }
  }

  /** Cooperative cancel of the in-flight turn: the shell stops spending
   *  provider calls at the next between-call check. */
  function cancelTurn() {
    const operationId = shared.operationId;
    if (!operationId) return;
    void command("cancel_operation", { operation_id: operationId }).catch((caught) => {
      shared.error = errorText(caught);
      emit();
    });
  }

  function restore(turn: AskTurn) {
    // Clicking a history row must not append phantom copies of a turn
    // that is already on screen (the thread would diverge from the
    // persisted truth on every click). Identity is the question plus,
    // for proposal turns, the persisted proposal id.
    const proposalId = turn.proposal?.id;
    const alreadyShown = shared.items.some(
      (item, index) =>
        item.role === "operator" &&
        item.body === turn.question &&
        shared.items[index + 1]?.role === "assistant" &&
        (proposalId
          ? shared.items[index + 1]?.proposal?.proposal_id === proposalId
          : shared.items[index + 1]?.body === turn.answer),
    );
    if (alreadyShown) return;
    push({ role: "operator", body: turn.question });
    const assistant = assistantItemFromTurn(turn);
    shared.items = [...shared.items, assistant];
    emit();
  }

  async function clear() {
    generation += 1;
    await command("ask_clear");
    shared.items = [];
    shared.error = null;
    emit();
    await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
  }

  function cancel(id: number) {
    // Never cancel underneath an in-flight confirm of the same card: the
    // execution outcome must win deterministically, not race the flag.
    if (shared.confirmingId === id) return;
    const gen = generation;
    const item = shared.items.find((entry) => entry.id === id);
    shared.items = shared.items.map((entry) => (entry.id === id ? { ...entry, cancelled: true } : entry));
    emit();
    // Persist the dismissal when the proposal has a durable record, so
    // the card does not resurrect as pending after a restart. On failure
    // revert the optimistic flag: the proposal is still pending server-side.
    const proposalId = item?.proposal?.proposal_id;
    if (proposalId) {
      void command("ask_proposal_cancel", { proposal_id: proposalId }).catch((caught) => {
        if (gen !== generation) return;
        shared.items = shared.items.map((entry) =>
          entry.id === id && !entry.done ? { ...entry, cancelled: false } : entry,
        );
        shared.error = errorText(caught);
        emit();
      });
    }
  }

  async function confirm(item: AgentChatItem, password?: string) {
    const proposal = item.proposal;
    if (!proposal || shared.confirming) return;
    const gen = generation;
    shared.confirming = true;
    shared.confirmingId = item.id;
    shared.error = null;
    emit();
    try {
      const done = await executeProposal(proposal.kind, proposal.payload, password, proposal.proposal_id);
      if (gen !== generation) return;
      // A cancel that landed meanwhile wins over the done line.
      shared.items = shared.items.map((entry) =>
        entry.id === item.id && !entry.cancelled ? { ...entry, done } : entry,
      );
      emit();
      await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
      await queryClient.invalidateQueries();
    } catch (caught) {
      if (gen !== generation) return;
      shared.error = errorText(caught);
      emit();
    } finally {
      if (gen === generation) {
        shared.confirming = false;
        shared.confirmingId = null;
        emit();
      }
    }
  }

  return {
    items: shared.items,
    busy: shared.busy,
    confirming: shared.confirming,
    error: shared.error,
    setError: (error: string | null) => {
      shared.error = error;
      emit();
    },
    send,
    cancelTurn,
    confirm,
    cancel,
    push,
    restore,
    clear,
  };
}

/** Execute a confirmed proposal server-side. The backend re-validates the
 *  canonical payload and runs the existing gated service method — the
 *  renderer never maps proposal fields to commands itself, so a tampered
 *  payload cannot reach a differently-shaped command. The password (when a
 *  reauth kind needs one) is entered locally in the card and passed straight
 *  to this command; it never transits the model. */
export async function executeProposal(
  kind: string,
  payload: unknown,
  password?: string,
  proposalId?: string | null,
): Promise<string> {
  return command<string>("agent_execute_proposal", {
    kind,
    payload,
    password: password?.trim() ? password : null,
    // Execution is bound server-side to this persisted record; the
    // kind/payload ride along for the preview mock and older shells only.
    proposal_id: proposalId ?? null,
  });
}
