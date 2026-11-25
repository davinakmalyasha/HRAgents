import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { ErrorBox, StatusPill } from "./components/ui";
import { VirtualList, VirtualTable } from "./components/VirtualList";
import { Recovery } from "./screens/Recovery";
import {
  LanguageProvider,
  ThemeProvider,
  useLanguage,
  useT,
  useTheme,
} from "./i18n";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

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
});
