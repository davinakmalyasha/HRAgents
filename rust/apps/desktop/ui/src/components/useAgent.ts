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

function str(value: unknown): string {
  if (value === null || value === undefined) return "";
  return String(value);
}

function num(value: unknown): number {
  const n = Number(value);
  return Number.isFinite(n) ? n : 0;
}

function bool(value: unknown): boolean {
  return value === true;
}

// Module-level store shared by the Ask page and the floating bubble: one
// thread, one in-flight send, everywhere. Hydrates once from persisted ask
// history so a reopened app (or a locked/unlocked session) shows the last
// exchanges instead of a blank slate.
const shared = {
  items: [] as AgentChatItem[],
  busy: false,
  confirming: false,
  error: null as string | null,
};
const listeners = new Set<() => void>();
let idCounter = 1;
let hydrated = false;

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
    void command<AskTurn[]>("ask_history")
      .then((turns) => {
        if (shared.items.length === 0 && turns.length > 0) {
          const restored: AgentChatItem[] = [];
          for (const turn of turns.slice(-10)) {
            restored.push({ role: "operator", body: turn.question, id: nextId() });
            restored.push({
              role: "assistant",
              body: turn.answer,
              citations: turn.citations?.map((hit) => hit.title),
              id: nextId(),
            });
          }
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
    shared.busy = true;
    shared.error = null;
    emit();
    push({ role: "operator", body: value });
    try {
      const result = await command<AgentResult>("agent_act", { question: value });
      if (result.type === "reply") {
        push({ role: "assistant", body: result.body, citations: result.citations.map((hit) => hit.title) });
      } else {
        push({ role: "assistant", proposal: result.proposal });
      }
      await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
    } catch (caught) {
      shared.error = errorText(caught);
      emit();
    } finally {
      shared.busy = false;
      emit();
    }
  }

  function restore(question: string, answer: string, citations?: string[]) {
    push({ role: "operator", body: question });
    push({ role: "assistant", body: answer, citations });
  }

  async function clear() {
    await command("ask_clear");
    shared.items = [];
    shared.error = null;
    emit();
    await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
  }

  function cancel(id: number) {
    shared.items = shared.items.map((item) => (item.id === id ? { ...item, cancelled: true } : item));
    emit();
  }

  async function confirm(item: AgentChatItem) {
    const proposal = item.proposal;
    if (!proposal || shared.confirming) return;
    shared.confirming = true;
    shared.error = null;
    emit();
    try {
      const payload = proposal.payload as Record<string, unknown>;
      const done = await runConfirm(proposal.kind, payload);
      shared.items = shared.items.map((entry) => (entry.id === item.id ? { ...entry, done } : entry));
      emit();
      await queryClient.invalidateQueries({ queryKey: ["ask-history"] });
      await queryClient.invalidateQueries();
    } catch (caught) {
      shared.error = errorText(caught);
      emit();
    } finally {
      shared.confirming = false;
      emit();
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
    confirm,
    cancel,
    push,
    restore,
    clear,
  };
}

async function runConfirm(kind: string, payload: Record<string, unknown>): Promise<string> {
  switch (kind) {
    case "record_leave": {
      await command("record_leave", {
        input: {
          employee_id: str(payload.employee_id),
          leave_type_id: str(payload.leave_type_id),
          start_date: str(payload.start_date),
          end_date: str(payload.end_date),
          days_x2: num(payload.days_x2),
          reason: str(payload.reason),
          half_day_start: bool(payload.half_day_start),
          half_day_end: bool(payload.half_day_end),
        },
      });
      return `Leave recorded: ${str(payload.employee_name)} · ${str(payload.start_date)} → ${str(payload.end_date)}.`;
    }
    case "record_checkin": {
      await command("record_checkin", {
        employee_id: str(payload.employee_id),
        date: str(payload.date),
        in_minute: num(payload.in_minute),
        out_minute: num(payload.out_minute),
        source: "manual",
        note: str(payload.note) || null,
      });
      return `Check-in recorded: ${str(payload.employee_name)} · ${str(payload.date)}.`;
    }
    case "advance_application": {
      await command("advance_application", {
        application_id: str(payload.application_id),
        stage: str(payload.to_stage),
      });
      return `Moved: ${str(payload.candidate_name)} → ${str(payload.to_stage)}.`;
    }
    case "create_job": {
      await command("create_job", { title: str(payload.title), org_unit: str(payload.org_unit) });
      return `Job created: ${str(payload.title)} · ${str(payload.org_unit)}.`;
    }
    case "decide_leave": {
      await command("decide_leave", {
        request_id: str(payload.request_id),
        approve: bool(payload.approve),
        note: str(payload.note),
      });
      return bool(payload.approve)
        ? `Leave approved: ${str(payload.employee_name)}.`
        : `Leave rejected: ${str(payload.employee_name)}.`;
    }
    case "reject_candidate": {
      await command("reject_candidate", {
        application_id: str(payload.application_id),
        reason: str(payload.reason),
      });
      return `Candidate rejected: ${str(payload.candidate_name) || str(payload.application_id)}.`;
    }
    case "create_employee": {
      await command("create_employee", {
        input: {
          employee_no: str(payload.employee_no),
          full_name: str(payload.full_name),
          job_title: str(payload.job_title),
          org_unit: str(payload.org_unit),
          hire_date: str(payload.hire_date),
          email: str(payload.email) || null,
          phone: str(payload.phone) || null,
          ptkp_status: null,
          dependents: 0,
          jkk_risk_class: null,
          bank_name: null,
          bank_account: null,
        },
      });
      return `Employee created: ${str(payload.full_name)}.`;
    }
    default:
      throw new Error(`Unsupported action: ${kind}`);
  }
}
