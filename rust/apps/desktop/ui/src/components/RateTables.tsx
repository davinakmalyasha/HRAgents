import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { CheckCircle2, FileCheck2, KeyRound, Plus, RefreshCw, ShieldCheck } from "lucide-react";
import { businessMonthStart, command } from "../api";
import type { RateEntry, RateTable, StatutoryReviewStatus } from "../types";
import { ErrorBox, Field, Modal, StatusPill, errorMessage, PasswordField } from "./ui";
import { RecordReviewModal, StatutoryPacketDialog } from "./StatutoryReview";
import { useT } from "../i18n";

const KINDS = [
  "bpjs_kesehatan",
  "bpjs_ketenagakerjaan_jht",
  "bpjs_ketenagakerjaan_jp",
  "bpjs_jkk",
  "bpjs_jkm",
  "pph21_ter",
  "pph21_ptkp",
  "pph21_annual",
  "overtime_premium",
  "thr_formula",
  "severance_formula",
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
      return ["A", "B", "C"].flatMap((key) => [
        entry({ key, lower_bound: 0, upper_bound: 650_000_000 }),
        entry({ key, lower_bound: 650_000_000, upper_bound: 1_000_000_000 }),
        entry({ key, lower_bound: 1_000_000_000, upper_bound: 100_000_000_000 }),
      ]);
    case "pph21_annual": {
      return [
        entry({ key: "occupational", multiplier_bp: 500, flat_amount: 600_000_000 }),
        entry({ key: "bracket", lower_bound: 0, upper_bound: 6_000_000_000, multiplier_bp: 500 }),
        entry({ key: "bracket", lower_bound: 6_000_000_000, upper_bound: 25_000_000_000, multiplier_bp: 1_500 }),
        entry({ key: "bracket", lower_bound: 25_000_000_000, upper_bound: 50_000_000_000, multiplier_bp: 2_500 }),
        entry({ key: "bracket", lower_bound: 50_000_000_000, upper_bound: 500_000_000_000, multiplier_bp: 3_000 }),
        entry({ key: "bracket", lower_bound: 500_000_000_000, multiplier_bp: 3_500 }),
      ];
    }
    case "severance_formula":
      return ["0y", "1y", "2y", "3y", "4y", "5y", "6y", "7y", "8y_plus"].map((key, index) =>
        entry({ key, multiplier_bp: (index + 1) * 10_000 }),
      );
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
  entries: RateEntry[];
};

function asSen(value: string): number | null {
  if (value.trim() === "") return null;
  return Math.round(Number(value || 0) * 100);
}

function asRupiah(value: number | null): string {
  return value == null ? "" : String(value / 100);
}

export function RateTablesModal({ onClose, canVerify = true, canEdit = true }: { onClose: () => void; canVerify?: boolean; canEdit?: boolean }) {
  const t = useT();
  const queryClient = useQueryClient();
  const tables = useQuery({ queryKey: ["rate-tables"], queryFn: () => command<RateTable[]>("rate_tables") });
  const reviewStatus = useQuery({
    queryKey: ["rate-table-review-status"],
    queryFn: () => command<StatutoryReviewStatus[]>("rate_table_review_status"),
  });
  const [draft, setDraft] = useState<Draft | null>(null);
  const [verifyFor, setVerifyFor] = useState<RateTable | null>(null);
  const [reviewFor, setReviewFor] = useState<RateTable | null>(null);
  const [packetOpen, setPacketOpen] = useState(false);
  const [source, setSource] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["rate-tables"] }),
      queryClient.invalidateQueries({ queryKey: ["rate-table-review-status"] }),
      queryClient.invalidateQueries({ queryKey: ["statutory-reviews"] }),
      queryClient.invalidateQueries({ queryKey: ["payroll-readiness"] }),
    ]);
  }

  function openNew() {
    const kind = "bpjs_kesehatan";
    setDraft({
      id: crypto.randomUUID(),
      kind,
      effective_from: businessMonthStart(),
      effective_to: "",
      entries: shape(kind),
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
      entries: table.entries,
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
      const entries = draft.entries;
      if (entries.length === 0) throw new Error(t("rates_add_entry_error"));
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
      setNotice(t("rates_saved_notice"));
      await refresh();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  function updateEntry(index: number, patch: Partial<RateEntry>) {
    if (!draft) return;
    const entries = draft.entries.map((entry, position) =>
      position === index ? { ...entry, ...patch } : entry,
    );
    setDraft({ ...draft, entries });
  }

  function removeEntry(index: number) {
    if (!draft) return;
    setDraft({ ...draft, entries: draft.entries.filter((_, position) => position !== index) });
  }

  async function verify(event: React.FormEvent) {
    event.preventDefault();
    if (!verifyFor) return;
    if (!canVerify) {
      setError(t("role_payroll_lane_note"));
      return;
    }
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
      setNotice(t("rates_verified_notice"));
      await refresh();
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
    <Modal
      title={t("rates_title")}
      subtitle={t("rates_subtitle")}
      onClose={onClose}
      wide
    >
      <div className="grid" style={{ gap: 12 }}>
        {error ? <ErrorBox>{error}</ErrorBox> : null}
        {notice ? <div className="notice"><ShieldCheck size={15} /><div>{notice}</div></div> : null}
        <div className="row" style={{ justifyContent: "space-between" }}>
          <span className="small muted">
            {t("rates_verified_count", { verified: (tables.data ?? []).filter((table) => table.verified).length, total: (tables.data ?? []).length })}
          </span>
          <div className="row" style={{ gap: 6 }}>
            <button className="btn sm" type="button" onClick={() => setPacketOpen(true)}>
              <FileCheck2 size={13} /> {t("review_export_packet")}
            </button>
            <button className="btn sm" type="button" onClick={openNew}><Plus size={13} /> {t("rates_new_table")}</button>
          </div>
        </div>
        {(tables.data ?? []).length === 0 ? (
          <div className="small muted">{t("rates_empty")}</div>
        ) : (
          <div className="table" style={{ overflowX: "auto" }}>
            <table className="table">
              <thead>
                <tr><th scope="col">{t("rates_col_kind")}</th><th scope="col">{t("rates_col_effective")}</th><th scope="col">{t("rates_col_rows")}</th><th scope="col">{t("rates_col_state")}</th><th scope="col">{t("rates_col_source")}</th><th scope="col" /></tr>
              </thead>
              <tbody>
                {(tables.data ?? []).map((table) => {
                  const review = reviewStatus.data?.find((item) => item.subject_id === table.id);
                  return (
                  <tr key={table.id}>
                    <td className="small">{table.kind.replaceAll("_", " ")}</td>
                    <td className="small">{table.effective_from}{table.effective_to ? ` → ${table.effective_to}` : ""}</td>
                    <td className="num">{table.entries.length}</td>
                    <td>
                      <div className="row" style={{ gap: 4, flexWrap: "wrap" }}>
                        <StatusPill tone={table.verified ? "ok" : "warn"} label={table.verified ? t("settings_verified") : t("settings_unverified")} />
                        <StatusPill
                          tone={review?.reviewed ? "ok" : "warn"}
                          label={review?.reviewed ? t("review_record") : t("review_pending")}
                        />
                      </div>
                      {review?.reviewer_name ? <div className="faint small">{review.reviewer_name} · {review.reviewed_on}</div> : null}
                    </td>
                    <td className="small">{table.verified_by ?? "—"}<div className="faint">{table.source_note?.slice(0, 60) ?? ""}</div></td>
                    <td className="num">
                      <div className="row" style={{ gap: 4, justifyContent: "flex-end" }}>
                        <button className="btn ghost sm" type="button" disabled={!canEdit} title={!canEdit ? t("role_payroll_lane_note") : undefined} onClick={() => openEdit(table)}>{t("rates_edit")}</button>
                        {!table.verified ? (
                          <button
                            className="btn sm"
                            type="button"
                            disabled={!canVerify}
                            title={!canVerify ? t("role_payroll_lane_note") : undefined}
                            onClick={() => {
                              setVerifyFor(table);
                              setSource("");
                              setPassword("");
                              setError(null);
                            }}
                          >
                            <CheckCircle2 size={13} /> {t("common_verify")}
                          </button>
                        ) : !review?.reviewed ? (
                          <button className="btn sm" type="button" onClick={() => setReviewFor(table)}>
                            <ShieldCheck size={13} /> {t("review_record")}
                          </button>
                        ) : null}
                      </div>
                    </td>
                  </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}

        {draft ? (
          <form className="card card-pad grid" style={{ gap: 10 }} onSubmit={save}>
            <div style={{ fontWeight: 620 }}>{tables.data?.some((table) => table.id === draft.id) ? t("rates_edit_table") : t("rates_new_table_title")}</div>
            <div className="form-grid">
              <Field label={t("rates_col_kind")}>
                <select
                  value={draft.kind}
                  onChange={(event) => {
                    const kind = event.target.value;
                    setDraft({ ...draft, kind, entries: shape(kind) });
                  }}
                >
                  {KINDS.map((kind) => <option key={kind} value={kind}>{kind.replaceAll("_", " ")}</option>)}
                </select>
              </Field>
              <Field label={t("rates_effective_from")}>
                <input type="date" value={draft.effective_from} onChange={(event) => setDraft({ ...draft, effective_from: event.target.value })} required />
              </Field>
              <Field label={t("rates_effective_to")} hint={t("rates_optional")}>
                <input type="date" value={draft.effective_to} onChange={(event) => setDraft({ ...draft, effective_to: event.target.value })} />
              </Field>
            </div>
            <div className="small muted">
              {t("rates_amounts_note")}
            </div>
            <div className="table" style={{ overflowX: "auto" }}>
              <table className="table">
                <thead>
                  <tr>
                    <th scope="col">{t("rates_col_key")}</th>
                    <th scope="col" className="num">{t("rates_col_employee_pct")}</th>
                    <th scope="col" className="num">{t("rates_col_employer_pct")}</th>
                    <th scope="col" className="num">{t("rates_col_wage_cap")}</th>
                    <th scope="col" className="num">{t("rates_col_flat")}</th>
                    <th scope="col" className="num">{t("rates_col_multiplier")}</th>
                    <th scope="col" className="num">{t("rates_col_lower")}</th>
                    <th scope="col" className="num">{t("rates_col_upper")}</th>
                    <th scope="col" className="num">{t("rates_col_hours")}</th>
                    <th scope="col">{t("rates_col_note")}</th>
                    <th scope="col" />
                  </tr>
                </thead>
                <tbody>
                  {draft.entries.map((entry, index) => (
                    <tr key={index}>
                      <td><input aria-label={`${t("rates_col_key")} ${index + 1}`} value={entry.key ?? ""} onChange={(event) => updateEntry(index, { key: event.target.value || null })} style={{ width: 86 }} /></td>
                      <td className="num"><input aria-label={`${t("rates_col_employee_pct")} ${index + 1}`} type="number" step="0.01" value={entry.employee_share_bp ? entry.employee_share_bp / 100 : ""} onChange={(event) => updateEntry(index, { employee_share_bp: event.target.value === "" ? 0 : Math.round(Number(event.target.value) * 100) })} style={{ width: 74 }} /></td>
                      <td className="num"><input aria-label={`${t("rates_col_employer_pct")} ${index + 1}`} type="number" step="0.01" value={entry.employer_share_bp ? entry.employer_share_bp / 100 : ""} onChange={(event) => updateEntry(index, { employer_share_bp: event.target.value === "" ? 0 : Math.round(Number(event.target.value) * 100) })} style={{ width: 74 }} /></td>
                      <td className="num"><input aria-label={`${t("rates_col_wage_cap")} ${index + 1}`} type="number" min="0" value={asRupiah(entry.wage_cap)} onChange={(event) => updateEntry(index, { wage_cap: asSen(event.target.value) })} style={{ width: 92 }} /></td>
                      <td className="num"><input aria-label={`${t("rates_col_flat")} ${index + 1}`} type="number" min="0" value={asRupiah(entry.flat_amount)} onChange={(event) => updateEntry(index, { flat_amount: asSen(event.target.value) })} style={{ width: 92 }} /></td>
                      <td className="num"><input aria-label={`${t("rates_col_multiplier")} ${index + 1}`} type="number" step="0.01" value={entry.multiplier_bp == null ? "" : entry.multiplier_bp / 100} onChange={(event) => updateEntry(index, { multiplier_bp: event.target.value === "" ? null : Math.round(Number(event.target.value) * 100) })} style={{ width: 82 }} /></td>
                      <td className="num"><input aria-label={`${t("rates_col_lower")} ${index + 1}`} type="number" min="0" value={asRupiah(entry.lower_bound)} onChange={(event) => updateEntry(index, { lower_bound: asSen(event.target.value) })} style={{ width: 92 }} /></td>
                      <td className="num"><input aria-label={`${t("rates_col_upper")} ${index + 1}`} type="number" min="0" value={asRupiah(entry.upper_bound)} onChange={(event) => updateEntry(index, { upper_bound: asSen(event.target.value) })} style={{ width: 92 }} /></td>
                      <td className="num"><input aria-label={`${t("rates_col_hours")} ${index + 1}`} type="number" min="0" value={entry.hours_per_month ?? ""} onChange={(event) => updateEntry(index, { hours_per_month: event.target.value === "" ? null : Number(event.target.value) })} style={{ width: 74 }} /></td>
                      <td><input aria-label={`${t("rates_col_note")} ${index + 1}`} value={entry.note ?? ""} onChange={(event) => updateEntry(index, { note: event.target.value || null })} style={{ width: 120 }} /></td>
                      <td className="num"><button className="btn ghost sm" type="button" onClick={() => removeEntry(index)} aria-label={t("rates_remove_row_aria", { row: index + 1 })}>{t("common_remove")}</button></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            <button
              className="btn sm"
              type="button"
              style={{ width: "fit-content" }}
              onClick={() => draft && setDraft({ ...draft, entries: [...draft.entries, entry()] })}
            >
              <Plus size={13} /> {t("rates_add_row")}
            </button>
            <div className="row" style={{ gap: 8 }}>
              <button className="btn" type="button" onClick={() => setDraft(null)}>{t("cancel")}</button>
              <button className="btn primary" type="submit" disabled={busy}>{busy ? t("common_saving") : t("rates_save_unverified")}</button>
            </div>
          </form>
        ) : null}

        {verifyFor ? (
          <form className="card card-pad grid" style={{ gap: 10 }} onSubmit={verify}>
            <div style={{ fontWeight: 620 }}>{t("rates_verify_title", { kind: verifyFor.kind.replaceAll("_", " ") })}</div>
            <Field label={t("rates_source_note")} hint={t("rates_source_hint")}>
              <input value={source} onChange={(event) => setSource(event.target.value)} required autoFocus />
            </Field>
            <Field label={t("offboarding_confirm_password")}>
              <PasswordField value={password} onChange={setPassword} autoComplete="current-password" required />
            </Field>
            <div className="row" style={{ gap: 8 }}>
              <button className="btn" type="button" onClick={() => setVerifyFor(null)}>{t("cancel")}</button>
              <button className="btn primary" type="submit" disabled={busy || source.trim().length < 5 || !password}>
                <KeyRound size={13} /> {busy ? t("rates_verifying") : t("rates_verify_table")}
              </button>
            </div>
          </form>
        ) : null}
        <div className="small faint">
          <RefreshCw size={11} /> {t("rates_demo_note")}
        </div>
      </div>
    </Modal>
    {reviewFor ? (
      <RecordReviewModal
        subject={{
          kind: "rate_table",
          id: reviewFor.id,
          scope: "rate_table",
          label: reviewFor.kind.replaceAll("_", " "),
          contentHash: reviewStatus.data?.find((item) => item.subject_id === reviewFor.id)?.content_hash,
        }}
        onClose={() => setReviewFor(null)}
        onRecorded={() => void refresh()}
      />
    ) : null}
    {packetOpen ? <StatutoryPacketDialog onClose={() => setPacketOpen(false)} /> : null}
    </>
  );
}
