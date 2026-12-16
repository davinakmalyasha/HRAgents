import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";

vi.mock("./api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./api")>();
  return { ...actual, command: vi.fn() };
});

import { command } from "./api";
import { executeProposal, resetAgentStore, useAgent, type AgentChatItem } from "./components/useAgent";
import { ProposalCard } from "./components/ProposalCard";
import { MarkdownText } from "./components/MarkdownText";
import { LanguageProvider, ThemeProvider } from "./i18n";
import type { AgentProposalView } from "./types";

const mocked = vi.mocked(command);

Object.defineProperty(window, "matchMedia", {
  writable: true,
  value: vi.fn().mockReturnValue({
    matches: false,
    media: "",
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }),
});

beforeEach(() => {
  mocked.mockReset();
  mocked.mockImplementation((name: string) =>
    Promise.resolve(name === "ask_history" ? [] : "Done by server."),
  );
});

function wrap(node: ReactNode) {
  return render(
    <ThemeProvider>
      <LanguageProvider>{node}</LanguageProvider>
    </ThemeProvider>,
  );
}

function itemWith(proposal: AgentProposalView): AgentChatItem {
  return { id: 42, role: "assistant", proposal };
}

describe("executeProposal (server-side confirm)", () => {
  it("sends exactly one agent_execute_proposal command with the password", async () => {
    mocked.mockResolvedValue("Job created: X · Product.");
    const done = await executeProposal("create_job", { title: "X", org_unit: "Product" }, "pw123");
    expect(done).toContain("Job created");
    expect(mocked).toHaveBeenCalledTimes(1);
    expect(mocked).toHaveBeenCalledWith("agent_execute_proposal", {
      kind: "create_job",
      payload: { title: "X", org_unit: "Product" },
      password: "pw123",
      proposal_id: null,
    });
  });

  it("threads the persisted proposal_id so execution is claim-bound", async () => {
    mocked.mockResolvedValue("Done.");
    await executeProposal("create_job", { title: "X", org_unit: "Product" }, "pw123", "AP-42");
    expect(mocked).toHaveBeenCalledWith("agent_execute_proposal", {
      kind: "create_job",
      payload: { title: "X", org_unit: "Product" },
      password: "pw123",
      proposal_id: "AP-42",
    });
  });

  it("sends a null password for non-reauth kinds", async () => {
    mocked.mockResolvedValue("Done.");
    await executeProposal("create_job", { title: "X", org_unit: "Product" });
    expect(mocked).toHaveBeenCalledWith("agent_execute_proposal", {
      kind: "create_job",
      payload: { title: "X", org_unit: "Product" },
      password: null,
      proposal_id: null,
    });
  });

  it("never maps kinds to legacy direct commands", async () => {
    mocked.mockResolvedValue("Done.");
    await executeProposal("reject_candidate", { application_id: "a1", reason: "long enough reason" }, "pw");
    const names = mocked.mock.calls.map(([name]) => name);
    expect(names).toEqual(["agent_execute_proposal"]);
  });
});

describe("ProposalCard", () => {
  const leaveProposal: AgentProposalView = {
    kind: "record_leave",
    title: "Record leave",
    summary: "Annual leave for Ayu.",
    payload: {
      employee_id: "e1",
      employee_name: "Ayu Lestari",
      leave_type_name: "Annual leave",
      start_date: "2026-03-02",
      end_date: "2026-03-04",
      days_x2: 6,
      reason: "Family matter",
    },
    missing: [],
  };

  it("renders resolved rows and a confirm button", () => {
    wrap(<ProposalCard item={itemWith(leaveProposal)} confirming={false} onConfirm={() => {}} onCancel={() => {}} />);
    expect(screen.getByText("Ayu Lestari")).toBeTruthy();
    expect(screen.getByText(/2026-03-02/)).toBeTruthy();
    expect(screen.getByRole("button", { name: /Confirm and do it/ })).toBeTruthy();
  });

  it("hides confirm while fields are still missing and names them", () => {
    wrap(
      <ProposalCard
        item={itemWith({ ...leaveProposal, missing: ["employee", "consent"] })}
        confirming={false}
        onConfirm={() => {}}
        onCancel={() => {}}
      />,
    );
    expect(screen.queryByRole("button", { name: /Confirm and do it/ })).toBeNull();
    expect(screen.getByText(/employee/)).toBeTruthy();
    expect(screen.getByText(/granted consent/)).toBeTruthy();
  });

  it("shows leave dates on decide_leave instead of the request id", () => {
    wrap(
      <ProposalCard
        item={itemWith({
          kind: "decide_leave",
          title: "Decide leave",
          summary: "Approve it.",
          payload: {
            request_id: "req-123",
            employee_name: "Ayu Lestari",
            start_date: "2026-03-02",
            end_date: "2026-03-04",
            days_x2: 6,
            approve: true,
            note: "",
          },
          missing: [],
        })}
        confirming={false}
        onConfirm={() => {}}
        onCancel={() => {}}
      />,
    );
    expect(screen.getByText(/2026-03-02/)).toBeTruthy();
  });

  it("collects a fresh password locally for reauth kinds and keeps it until the outcome is known", () => {
    const onConfirm = vi.fn();
    wrap(
      <ProposalCard
        item={itemWith({
          kind: "reject_candidate",
          title: "Reject candidate",
          summary: "Needs a fresh password.",
          payload: { application_id: "a1", candidate_name: "Dimas", reason: "Not a fit for this round" },
          missing: [],
          requires_reauth: true,
        })}
        confirming={false}
        onConfirm={onConfirm}
        onCancel={() => {}}
      />,
    );
    const input = screen.getByLabelText("Your password") as HTMLInputElement;
    const button = screen.getByRole("button", { name: /Confirm and do it/ }) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    fireEvent.change(input, { target: { value: "secret phrase" } });
    expect(button.disabled).toBe(false);
    fireEvent.click(button);
    expect(onConfirm).toHaveBeenCalledTimes(1);
    expect(onConfirm.mock.calls[0][1]).toBe("secret phrase");
    // Retained on failure paths so a typo does not force a full retype;
    // the card unmounts (state dies with it) once execution succeeds.
    expect(input.value).toBe("secret phrase");
  });

  it("renders the done state without buttons", () => {
    const done: AgentChatItem = { id: 7, role: "assistant", proposal: leaveProposal, done: "Leave recorded: Ayu Lestari." };
    wrap(<ProposalCard item={done} confirming={false} onConfirm={() => {}} onCancel={() => {}} />);
    expect(screen.getByText(/Leave recorded: Ayu Lestari/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Confirm and do it/ })).toBeNull();
  });

  it("cancel calls onCancel with the item", () => {
    const onCancel = vi.fn();
    wrap(<ProposalCard item={itemWith(leaveProposal)} confirming={false} onConfirm={() => {}} onCancel={onCancel} />);
    fireEvent.click(screen.getByRole("button", { name: /Cancel/ }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});

describe("MarkdownText (agent reply rendering)", () => {
  it("renders **bold** as emphasis, not literal markers", () => {
    const { container } = wrap(<MarkdownText text="You have **0 candidates** in screening." />);
    const strong = container.querySelector("strong");
    expect(strong?.textContent).toBe("0 candidates");
    expect(container.textContent).not.toContain("**");
  });

  it("renders lists and headings", () => {
    const { container } = wrap(<MarkdownText text={"## Summary\n\n- one\n- two"} />);
    expect(container.querySelector("h2")?.textContent).toBe("Summary");
    expect(container.querySelectorAll("li").length).toBe(2);
  });

  it("drops raw HTML instead of injecting it", () => {
    const { container } = wrap(
      <MarkdownText text={'Hello <script>alert(1)</script> <img src=x onerror=alert(1)> world'} />,
    );
    expect(container.querySelector("script")).toBeNull();
    expect(container.querySelector("img")).toBeNull();
    expect(container.textContent).toContain("Hello");
  });

  it("sanitises dangerous link protocols", () => {
    const { container } = wrap(<MarkdownText text="[click](javascript:alert(1))" />);
    const anchor = container.querySelector("a");
    expect(anchor?.getAttribute("href") ?? "").not.toContain("javascript:");
  });

  it("renders a GFM table as a real table in a scrollable wrapper, not pipe text", () => {
    const text = [
      "| Employee | Dec status | Issue |",
      "| --- | --- | --- |",
      "| Andi | Unpaid | Slip belum terbit |",
      "| Budi | Paid | None |",
    ].join("\n");
    const { container } = wrap(<MarkdownText text={text} />);
    const table = container.querySelector(".md-table-wrap table");
    expect(table).not.toBeNull();
    expect([...container.querySelectorAll("th")].map((cell) => cell.textContent)).toEqual([
      "Employee",
      "Dec status",
      "Issue",
    ]);
    const cells = [...container.querySelectorAll("td")].map((cell) => cell.textContent);
    expect(cells).toContain("Andi");
    expect(cells).toContain("Unpaid");
    expect(cells).toContain("Slip belum terbit");
    expect(cells).toContain("Budi");
    expect(container.textContent).not.toContain("|");
    expect(container.textContent).not.toContain("---");
  });

  it("renders the compact one-line glued table variant as a table", () => {
    const { container } = wrap(
      <MarkdownText
        text="| Employee | Dec status | Issue | |---|---|---| | Andi | Unpaid | Slip belum terbit | | Budi | Paid | None |"
      />,
    );
    expect(container.querySelector(".md-table-wrap table")).not.toBeNull();
    expect([...container.querySelectorAll("th")].map((cell) => cell.textContent)).toEqual([
      "Employee",
      "Dec status",
      "Issue",
    ]);
    const cells = [...container.querySelectorAll("td")].map((cell) => cell.textContent);
    expect(cells).toEqual(["Andi", "Unpaid", "Slip belum terbit", "Budi", "Paid", "None"]);
    expect(container.textContent).not.toContain("|");
    expect(container.textContent).not.toContain("---");
  });

  it("still drops script and sanitises javascript: links next to a table", () => {
    const text = [
      "| Employee | Dec status |",
      "| --- | --- |",
      "| Andi | Unpaid |",
      "",
      "<script>alert(1)</script> [click](javascript:alert(1))",
    ].join("\n");
    const { container } = wrap(<MarkdownText text={text} />);
    expect(container.querySelector("script")).toBeNull();
    expect(container.querySelector(".md-table-wrap table")).not.toBeNull();
    const anchor = container.querySelector("a");
    expect(anchor?.getAttribute("href") ?? "").not.toContain("javascript:");
  });
});

describe("useAgent confirm", () => {
  it("executes through the server command and marks the item done", async () => {
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    const { result } = renderHook(() => useAgent(), { wrapper });
    let itemId = 0;
    act(() => {
      itemId = result.current.push({
        role: "assistant",
        proposal: {
          kind: "create_job",
          title: "Create job",
          summary: "Open a role.",
          payload: { title: "QA Engineer", org_unit: "Product" },
          missing: [],
        },
      });
    });
    const item = result.current.items.find((entry) => entry.id === itemId);
    expect(item).toBeTruthy();
    await act(async () => {
      await result.current.confirm(item!);
    });
    expect(mocked).toHaveBeenCalledWith("agent_execute_proposal", {
      kind: "create_job",
      payload: { title: "QA Engineer", org_unit: "Product" },
      password: null,
      proposal_id: null,
    });
    const doneItem = result.current.items.find((entry) => entry.id === itemId);
    expect(doneItem?.done).toBe("Done by server.");
  });

  it("reverts the optimistic cancel when the server refuses", async () => {
    resetAgentStore();
    mocked.mockImplementation((name: string) =>
      name === "ask_proposal_cancel"
        ? Promise.reject({ code: "E_ASK_PROPOSAL_STATE", message: "no longer pending" })
        : Promise.resolve(name === "ask_history" ? [] : "Done by server."),
    );
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    const { result } = renderHook(() => useAgent(), { wrapper });
    let itemId = 0;
    act(() => {
      itemId = result.current.push({
        role: "assistant",
        proposal: {
          kind: "create_job",
          title: "Create job",
          summary: "Open a role.",
          payload: { title: "QA Engineer", org_unit: "Product" },
          missing: [],
          proposal_id: "AP-1",
        },
      });
    });
    act(() => result.current.cancel(itemId));
    expect(result.current.items.find((entry) => entry.id === itemId)?.cancelled).toBe(true);
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(result.current.items.find((entry) => entry.id === itemId)?.cancelled).toBeFalsy();
    expect(result.current.error).toContain("no longer pending");
    resetAgentStore();
  });

  it("drops an in-flight send result after the store is reset", async () => {
    resetAgentStore();
    let resolveAct: ((value: unknown) => void) | undefined;
    mocked.mockImplementation((name: string) =>
      name === "agent_act"
        ? new Promise((resolve) => {
            resolveAct = resolve;
          })
        : Promise.resolve(name === "ask_history" ? [] : "Done by server."),
    );
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
    const { result } = renderHook(() => useAgent(), { wrapper });
    let sendPromise: Promise<void> | undefined;
    act(() => {
      sendPromise = result.current.send("hello");
    });
    expect(result.current.busy).toBe(true);
    act(() => resetAgentStore());
    await act(async () => {
      resolveAct?.({ type: "reply", body: "late reply", citations: [] });
      await sendPromise;
    });
    expect(result.current.items).toHaveLength(0);
    expect(result.current.busy).toBe(false);
  });
});
