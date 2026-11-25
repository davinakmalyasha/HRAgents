import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { CheckCircle2, KeyRound, Plus, RefreshCw, ShieldCheck } from "lucide-react";
import { command } from "../api";
import type { RateEntry, RateTable } from "../types";
import { ErrorBox, Field, Modal, StatusPill, errorMessage } from "./ui";

const KINDS = [
  "bpjs_kesehatan",
  "bpjs_ketenagakerjaan_jht",
  "bpjs_ketenagakerjaan_jp",
  "bpjs_jkk",
  "bpjs_jkm",
  "pph21_ter",
  "pph21_ptkp",
  "overtime_premium",
  "thr_formula",
  "minimum_wage",
];

function entry(overrides: Partial<RateEntry> = {}): RateEntry {
  return {
    key: null,
    employee_share_bp: 0,
    employer_share_bp: 0,
    wage_cap: null,
    flat_amount: null,
    multiplier_bp: null,
    lower_bound: null,
    upper_bound: null,
    hours_per_month: null,
    note: null,
    ...overrides,
  };
}

function shape(kind: string): RateEntry[] {
  switch (kind) {
    case "bpjs_kesehatan":
      return [entry({ employee_share_bp: 100, employer_share_bp: 400 })];
    case "bpjs_ketenagakerjaan_jht":
      return [entry({ key: "normal", employee_share_bp: 200, employer_share_bp: 370 })];
    case "bpjs_ketenagakerjaan_jp":
      return [entry({ employee_share_bp: 100, employer_share_bp: 200 })];
    case "bpjs_jkk":
      return [1, 2, 3, 4, 5].map((cls) => entry({ key: `class_${cls}` }));
    case "bpjs_jkm":
      return [entry({ employer_share_bp: 30 })];
    case "pph21_ptkp":
      return [entry({ key: "personal", flat_amount: 0 })];
    case "pph21_ter":
      return [entry({ employee_share_bp: 0, lower_bound: 0, upper_bound: 0 })];
    case "overtime_premium":
      return [entry({ key: "hours_per_month", hours_per_month: 173 })];
    case "thr_formula":
      return [entry()];
    case "minimum_wage":
      return [entry({ key: "default", flat_amount: 0 })];
    default:
      return [entry()];
  }
}

type Draft = {
  id: string;
  kind: string;
  effective_from: string;
  effective_to: string;
  entries: string;
};

export function RateTablesModal({ onClose }: { onClose: () => void }) {
  const queryClient = useQueryClient();
  const tables = useQuery({ queryKey: ["rate-tables"], queryFn: () => command<RateTable[]>("rate_tables") });
  const [draft, setDraft] = useState<Draft | null>(null);
  const [verifyFor, setVerifyFor] = useState<RateTable | null>(null);
  const [source, setSource] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["rate-tables"] }),
      queryClient.invalidateQueries({ queryKey: ["payroll-readiness"] }),
    ]);
  }

  function openNew() {
    const kind = "bpjs_kesehatan";
    setDraft({
      id: crypto.randomUUID(),
      kind,
      effective_from: "2026-01-01",
      effective_to: "",
      entries: JSON.stringify(shape(kind), null, 2),
    });
    setError(null);
    setNotice(null);
  }

  function openEdit(table: RateTable) {
    setDraft({
      id: table.id,
      kind: table.kind,
      effective_from: table.effective_from,
      effective_to: table.effective_to ?? "",
      entries: JSON.stringify(table.entries, null, 2),
    });
    setError(null);
    setNotice(null);
  }

  async function save(event: React.FormEvent) {
    event.preventDefault();
    if (!draft) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const entries = JSON.parse(draft.entries) as RateEntry[];
      if (!Array.isArray(entries) || entries.length === 0) throw new Error("Add at least one entry.");
      const table: RateTable = {
        id: draft.id,
        kind: draft.kind,
        effective_from: draft.effective_from,
        effective_to: draft.effective_to || null,
        verified: false,
        verified_by: null,
        verified_at: null,
        source_note: null,
        entries,
      };
      await command<RateTable>("upsert_rate_table", { table });
      setDraft(null);
      setNotice("Saved as unverified. Verify it with a source note before payroll can use it.");
      await refresh();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  async function verify(event: React.FormEvent) {
    event.preventDefault();
    if (!verifyFor) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      await command("reauth", { password });
      await command<RateTable>("verify_rate_table", {
        table_id: verifyFor.id,
        source_note: source,
      });
      setVerifyFor(null);
      setSource("");
      setPassword("");
      setNotice("Table verified and audited. Payroll can use it for the effective period.");
      await refresh();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title="Statutory rate tables"
      subtitle="Enter, effective-date, and verify every figure. Payroll refuses unverified tables."
      onClose={onClose}
      wide
    >
      <div className="grid" style={{ gap: 12 }}>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {notice ? <div className="notice"><ShieldCheck size={15} /><div>{notice}</div></div> : null}
        <div className="row" style={{ justifyContent: "space-between" }}>
          <span className="small muted">
            {(tables.data ?? []).filter((table) => table.verified).length} verified of {(tables.data ?? []).length}
          </span>
          <button className="btn sm" type="button" onClick={openNew}><Plus size={13} /> New table</button>
        </div>
        {(tables.data ?? []).length === 0 ? (
          <div className="small muted">No tables yet. Create one, or seed the demo shapes in Pay and edit the figures.</div>
        ) : (
          <div className="table" style={{ overflowX: "auto" }}>
            <table className="table">
              <thead>
                <tr><th scope="col">Kind</th><th scope="col">Effective</th><th scope="col">Rows</th><th scope="col">State</th><th scope="col">Source</th><th scope="col" /></tr>
              </thead>
              <tbody>
                {(tables.data ?? []).map((table) => (
                  <tr key={table.id}>
                    <td className="small">{table.kind.replaceAll("_", " ")}</td>
                    <td className="small">{table.effective_from}{table.effective_to ? ` → ${table.effective_to}` : ""}</td>
                    <td className="num">{table.entries.length}</td>
                    <td><StatusPill tone={table.verified ? "ok" : "warn"} label={table.verified ? "verified" : "unverified"} /></td>
                    <td className="small">{table.verified_by ?? "—"}<div className="faint">{table.source_note?.slice(0, 60) ?? ""}</div></td>
                    <td className="num">
                      <div className="row" style={{ gap: 4, justifyContent: "flex-end" }}>
                        <button className="btn ghost sm" type="button" onClick={() => openEdit(table)}>Edit</button>
                        {!table.verified ? (
                          <button
                            className="btn sm"
                            type="button"
                            onClick={() => {
                              setVerifyFor(table);
                              setSource("");
                              setPassword("");
                              setError(null);
                            }}
                          >
                            <CheckCircle2 size={13} /> Verify
                          </button>
                        ) : null}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}

        {draft ? (
          <form className="card card-pad grid" style={{ gap: 10 }} onSubmit={save}>
            <div style={{ fontWeight: 620 }}>{tables.data?.some((table) => table.id === draft.id) ? "Edit table" : "New table"}</div>
            <div className="form-grid">
              <Field label="Kind">
                <select
                  value={draft.kind}
                  onChange={(event) => {
                    const kind = event.target.value;
                    setDraft({ ...draft, kind, entries: JSON.stringify(shape(kind), null, 2) });
                  }}
                >
                  {KINDS.map((kind) => <option key={kind} value={kind}>{kind.replaceAll("_", " ")}</option>)}
                </select>
              </Field>
              <Field label="Effective from">
                <input type="date" value={draft.effective_from} onChange={(event) => setDraft({ ...draft, effective_from: event.target.value })} required />
              </Field>
              <Field label="Effective to" hint="Optional.">
                <input type="date" value={draft.effective_to} onChange={(event) => setDraft({ ...draft, effective_to: event.target.value })} />
              </Field>
            </div>
            <Field label="Entries (JSON)" hint="Amounts are in sen (Rp × 100); shares are basis points (percent × 100).">
              <textarea value={draft.entries} onChange={(event) => setDraft({ ...draft, entries: event.target.value })} rows={10} className="mono" spellCheck={false} />
            </Field>
            <div className="row" style={{ gap: 8 }}>
              <button className="btn" type="button" onClick={() => setDraft(null)}>Cancel</button>
              <button className="btn primary" type="submit" disabled={busy}>{busy ? "Saving…" : "Save unverified"}</button>
            </div>
          </form>
        ) : null}

        {verifyFor ? (
          <form className="card card-pad grid" style={{ gap: 10 }} onSubmit={verify}>
            <div style={{ fontWeight: 620 }}>Verify {verifyFor.kind.replaceAll("_", " ")}</div>
            <Field label="Source note" hint="Regulation, publication, or accountant reference. Required.">
              <input value={source} onChange={(event) => setSource(event.target.value)} required autoFocus />
            </Field>
            <Field label="Confirm your password">
              <input type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoComplete="current-password" required />
            </Field>
            <div className="row" style={{ gap: 8 }}>
              <button className="btn" type="button" onClick={() => setVerifyFor(null)}>Cancel</button>
              <button className="btn primary" type="submit" disabled={busy || source.trim().length < 5 || !password}>
                <KeyRound size={13} /> {busy ? "Verifying…" : "Verify table"}
              </button>
            </div>
          </form>
        ) : null}
        <div className="small faint">
          <RefreshCw size={11} /> Demo rows are shapes only. Saving always clears verification; verify is a separate re-authenticated action.
        </div>
      </div>
    </Modal>
  );
}
