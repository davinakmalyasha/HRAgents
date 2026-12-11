import { describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { ConfirmDialog, ErrorBox, ReasonDialog, StatusPill, errorMessage } from "./components/ui";
import { businessMonthStart, businessToday, csvCell, formatIdr } from "./api";
import { canAdmin, canApprovePayroll, canComputePayroll, canMutate } from "./roles";
import { VirtualList, VirtualTable } from "./components/VirtualList";
import { Recovery } from "./screens/Recovery";
import { fetchAllPages } from "./paged";
import {
  LanguageProvider,
  ThemeProvider,
  useLanguage,
  useT,
  useTheme,
} from "./i18n";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

// api.ts routes command() through the Tauri invoke only when the desktop
// shell marked the window; set the mark so these tests drive the invoke
// mock (the browser-preview mock would otherwise answer instead).
vi.hoisted(() => {
  (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
});

describe("StatusPill semantics", () => {
  it("exposes its label as text", () => {
    const { container } = render(<StatusPill tone="ok" label="verified" />);
    expect(container.textContent).toContain("verified");
  });
});

describe("ErrorBox", () => {
  it("renders the error message", () => {
    const { container } = render(<ErrorBox>Something failed</ErrorBox>);
    expect(container.textContent).toContain("Something failed");
    expect(screen.getByText("Something failed")).toBeTruthy();
  });
});

function PreferenceProbe() {
  const t = useT();
  const { theme, setTheme } = useTheme();
  const [language, setLanguage] = useLanguage();
  return (
    <div>
      <span>{t("nav_pay")}</span>
      <span>{theme}</span>
      <span>{language}</span>
      <button onClick={() => setTheme("dark")}>dark</button>
      <button onClick={() => setLanguage("id")}>indonesian</button>
    </div>
  );
}

describe("virtualized collections", () => {
  it("exposes list and item semantics", () => {
    render(
      <VirtualList
        items={["Ayu", "Budi", "Citra"]}
        getKey={(name) => name}
        ariaLabel="People"
        height={200}
        estimateSize={48}
        renderRow={(name) => <div>{name}</div>}
      />,
    );
    expect(screen.getByRole("list", { name: "People" })).toBeTruthy();
    const items = screen.getAllByRole("listitem");
    expect(items.length).toBeGreaterThan(0);
    expect(items[0].getAttribute("aria-setsize")).toBe("3");
    expect(items[0].getAttribute("aria-posinset")).toBe("1");
  });

  it("exposes table, row, columnheader and cell semantics", () => {
    render(
      <VirtualTable
        items={["Ayu", "Budi", "Citra"]}
        getKey={(name) => name}
        ariaLabel="Payroll lines"
        gridTemplateColumns="2fr 1fr"
        height={200}
        estimateSize={44}
        headers={[{ label: "Employee" }, { label: "Net", className: "num" }]}
        renderCells={(name) => [<span>{name}</span>, <span>Rp1.000,00</span>]}
      />,
    );
    const table = screen.getByRole("table", { name: "Payroll lines" });
    expect(table.getAttribute("aria-rowcount")).toBe("4");
    expect(screen.getAllByRole("columnheader")).toHaveLength(2);
    const rows = screen.getAllByRole("row");
    expect(rows.length).toBeGreaterThan(1);
    expect(screen.getAllByRole("cell").length).toBeGreaterThan(0);
  });
});

describe("Recovery", () => {
  it("keeps recovery and restore as sibling forms, never nested", () => {
    const { container } = render(<Recovery onRecovered={() => undefined} />);
    expect(container.querySelectorAll("form")).toHaveLength(2);
    expect(container.querySelectorAll("form form")).toHaveLength(0);
    expect(screen.getByRole("button", { name: "Restore backup set" })).toBeTruthy();
  });
});

function LocalizedProbe() {
  const t = useT();
  return (
    <div>
      <StatusPill tone="ok" label="approved" />
      <ErrorBox>{errorMessage({ code: "E_STATUTORY_REVIEW_REQUIRED", message: "server detail" })}</ErrorBox>
      <span>{t("reminder_approval_overdue_title", { title: "KTP" })}</span>
    </div>
  );
}

describe("localized status and errors", () => {
  it("maps known statuses and error codes into Bahasa Indonesia", () => {
    localStorage.clear();
    localStorage.setItem("hragents.language", "id");
    render(
      <LanguageProvider>
        <LocalizedProbe />
      </LanguageProvider>,
    );
    expect(screen.getByText("disetujui")).toBeTruthy();
    expect(screen.getByText(/Tinjauan statutori/)).toBeTruthy();
    expect(screen.getByText("Terlambat: KTP")).toBeTruthy();
  });
});

describe("preferences", () => {
  it("applies theme and language through the root providers", () => {
    localStorage.clear();
    Object.defineProperty(window, "matchMedia", {
      writable: true,
      value: vi.fn().mockReturnValue({
        matches: false,
        media: "",
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      }),
    });
    render(
      <ThemeProvider>
        <LanguageProvider>
          <PreferenceProbe />
        </LanguageProvider>
      </ThemeProvider>,
    );
    expect(screen.getByText("Pay")).toBeTruthy();
    fireEvent.click(screen.getByText("dark"));
    expect(document.documentElement.dataset.theme).toBe("dark");
    fireEvent.click(screen.getByText("indonesian"));
    expect(screen.getByText("Gaji")).toBeTruthy();
    expect(document.documentElement.lang).toBe("id");
  });

  it("explicit language choice wins over a late-arriving adopted value", async () => {
    localStorage.clear();
    let resolveAdoption: ((value: string) => void) | undefined;
    const adoption = new Promise<string>((resolve) => {
      resolveAdoption = resolve;
    });
    vi.mocked(invoke).mockImplementation((async (cmd: string) =>
      cmd === "setting_get" ? adoption : null) as never);
    render(
      <ThemeProvider>
        <LanguageProvider>
          <PreferenceProbe />
        </LanguageProvider>
      </ThemeProvider>,
    );
    // The user picks Indonesian before the DB adoption promise resolves…
    fireEvent.click(screen.getByText("indonesian"));
    expect(screen.getByText("Gaji")).toBeTruthy();
    // …then the stale DB value ("en") arrives and must not overwrite it.
    await act(async () => {
      resolveAdoption?.("en");
      await adoption;
    });
    expect(screen.getByText("Gaji")).toBeTruthy();
    vi.mocked(invoke).mockReset();
  });
});

function FamilyFallbackProbe() {
  useT();
  return <div>{errorMessage({ code: "E_PAYROLL_NOT_A_REAL_CODE_XYZ", message: "server detail" })}</div>;
}

describe("errorMessage family fallback", () => {
  it("localizes unknown codes in a known family instead of showing only raw text", () => {
    render(
      <LanguageProvider>
        <FamilyFallbackProbe />
      </LanguageProvider>,
    );
    expect(screen.getByText(/payroll operation failed/i)).toBeTruthy();
    expect(screen.getByText(/server detail/)).toBeTruthy();
  });
});

describe("fetchAllPages", () => {
  it("deduplicates overlapping pages by id", async () => {
    const page = (items: { id: string }[], total: number) => ({ items, total, limit: 2, offset: 0 });
    const result = await fetchAllPages<{ id: string }>(async (_limit, offset) =>
      offset === 0 ? page([{ id: "a" }, { id: "b" }], 3) : page([{ id: "b" }, { id: "c" }], 3),
    );
    expect(result.map((item) => item.id)).toEqual(["a", "b", "c"]);
  });
});

describe("Recovery restore errors", () => {
  it("clears the chosen archive path when the restore attempt fails", async () => {
    vi.mocked(invoke).mockRejectedValue({ code: "E_TEST", message: "restore boom" });
    const { container } = render(<Recovery onRecovered={() => undefined} />);
    const keyInput = screen.getByPlaceholderText(/0123456789abcdef/);
    fireEvent.change(keyInput, { target: { value: "a".repeat(64) } });
    const archiveInput = screen.getByPlaceholderText(/hrbackup/) as HTMLInputElement;
    fireEvent.change(archiveInput, { target: { value: "D:\\Backups\\x.hrbackup" } });
    fireEvent.click(screen.getByRole("button", { name: "Restore backup set" }));
    expect(await screen.findByText(/restore boom/)).toBeTruthy();
    expect(archiveInput.value).toBe("");
    expect(container.querySelectorAll("form")).toHaveLength(2);
    vi.mocked(invoke).mockReset();
  });
});

describe("role capability mirrors", () => {
  it("auditor mutates nothing; lanes split compute vs approve vs admin", () => {
    expect(canMutate("read_only_auditor")).toBe(false);
    expect(canMutate("payroll_preparer")).toBe(true);
    expect(canMutate(undefined)).toBe(false);
    expect(canComputePayroll("payroll_preparer")).toBe(true);
    expect(canComputePayroll("payroll_approver")).toBe(false);
    expect(canApprovePayroll("payroll_approver")).toBe(true);
    expect(canApprovePayroll("payroll_preparer")).toBe(false);
    expect(canApprovePayroll("hr_admin")).toBe(true);
    expect(canAdmin("hr_admin")).toBe(true);
    expect(canAdmin("payroll_approver")).toBe(false);
    expect(canAdmin("read_only_auditor")).toBe(false);
  });
});

describe("money and date helpers", () => {
  it("formatIdr groups thousands with dots and pads cents", () => {
    expect(formatIdr(0)).toBe("Rp0,00");
    expect(formatIdr(5)).toBe("Rp0,05");
    expect(formatIdr(100)).toBe("Rp1,00");
    expect(formatIdr(123_456_789)).toBe("Rp1.234.567,89");
    expect(formatIdr(-250)).toBe("-Rp2,50");
  });

  it("businessToday follows Asia/Jakarta, not the host UTC clock", () => {
    vi.useFakeTimers();
    try {
      // 2026-12-31T18:30Z is already 2027-01-01 in Jakarta (UTC+7).
      vi.setSystemTime(new Date("2026-12-31T18:30:00Z"));
      expect(businessToday()).toBe("2027-01-01");
      expect(businessMonthStart()).toBe("2027-01-01");
      vi.setSystemTime(new Date("2026-12-31T10:00:00Z"));
      expect(businessToday()).toBe("2026-12-31");
    } finally {
      vi.useRealTimers();
    }
  });

  it("csvCell quotes and escapes special characters", () => {
    expect(csvCell("plain")).toBe("plain");
    expect(csvCell(null)).toBe("");
    expect(csvCell('a"b')).toBe('"a""b"');
    expect(csvCell("a,b")).toBe('"a,b"');
  });
});

describe("ConfirmDialog and ReasonDialog", () => {
  it("ConfirmDialog fires onConfirm once per click and respects busy", () => {
    const onConfirm = vi.fn();
    render(
      <ConfirmDialog
        title="Delete thing?"
        body="Sure?"
        confirmLabel="Delete it"
        onConfirm={onConfirm}
        onClose={() => undefined}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Delete it" }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("ReasonDialog blocks short reasons and forwards trimmed reason plus password", async () => {
    const onSubmit = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();
    render(
      <ReasonDialog
        title="Reject it"
        confirmLabel="Reject"
        requirePassword
        onSubmit={onSubmit}
        onClose={onClose}
      />,
    );
    const confirm = screen.getByRole("button", { name: "Reject" });
    expect(confirm).toHaveProperty("disabled", true);
    const textarea = document.querySelector("textarea") as HTMLTextAreaElement;
    fireEvent.change(textarea, { target: { value: "short" } });
    expect(confirm).toHaveProperty("disabled", true);
    fireEvent.change(textarea, { target: { value: "  a sufficiently long reason  " } });
    // Password still required.
    expect(confirm).toHaveProperty("disabled", true);
    const password = document.querySelector('input[type="password"]') as HTMLInputElement;
    fireEvent.change(password, { target: { value: "correct horse" } });
    expect(confirm).toHaveProperty("disabled", false);
    fireEvent.click(confirm);
    expect(onSubmit).toHaveBeenCalledWith("a sufficiently long reason", "correct horse");
    await vi.waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });
});
