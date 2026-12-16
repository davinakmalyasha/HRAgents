import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, ChevronLeft, ChevronRight, Clock, Copy, Download, MapPin, Pencil, Plus, Trash2, Upload } from "lucide-react";
import { businessToday, command, csvCell, downloadText, isDesktop } from "../api";
import type {
  AttendanceCsvOutcome,
  AttendanceFinding,
  AttendancePortalConfig,
  AttendanceSummary,
  Checkin,
  Employee,
  PortalCredentialView,
  PortalPinIssued,
  PortalPunchView,
  PortalServerStatus,
  SessionView,
  Shift,
} from "../types";
import { canMutate } from "../roles";
import { ErrorBox, Field, Modal, PasswordField, QueryState, ReasonDialog, StatusPill, errorMessage, useToast } from "../components/ui";
import { EmployeePicker } from "../components/EmployeePicker";
import { formatDateTime, formatMonthYear } from "../api";
import { useT } from "../i18n";

function parseTime(input: string): number | null {
  const match = /^(\d{1,2}):(\d{2})$/.exec(input.trim());
  if (!match) return null;
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  if (hours > 24 || minutes > 59 || (hours === 24 && minutes !== 0)) return null;
  return hours * 60 + minutes;
}

function formatMinute(minute: number): string {
  const hours = Math.floor(minute / 60);
  const minutes = minute % 60;
  return `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}`;
}

function shiftMonth(year: number, month: number, delta: number): { year: number; month: number } {
  const date = new Date(Date.UTC(year, month - 1 + delta, 1));
  return { year: date.getUTCFullYear(), month: date.getUTCMonth() + 1 };
}

const WEEKDAY_KEYS = ["attendance_mon", "attendance_tue", "attendance_wed", "attendance_thu", "attendance_fri", "attendance_sat", "attendance_sun"] as const;

interface PortalLocationDraft {
  id: string;
  name: string;
  latitude: string;
  longitude: string;
  radius_m: string;
}

const PUNCH_FILTERS = ["pending", "approved", "rejected", "all"] as const;

export function Attendance({ session }: { session?: SessionView }) {
  const readOnly = !canMutate(session?.role);
  const t = useT();
  const toast = useToast();
  const queryClient = useQueryClient();
  const todayParts = businessToday().split("-").map(Number);
  const [monthState, setMonthState] = useState({ year: todayParts[0], month: todayParts[1] });
  const [employee, setEmployee] = useState<Employee | null>(null);
  const [shiftId, setShiftId] = useState("");
  const [date, setDate] = useState(businessToday());
  const [inTime, setInTime] = useState("08:00");
  const [outTime, setOutTime] = useState("17:00");
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [editFor, setEditFor] = useState<Checkin | null>(null);
  const [deleteFor, setDeleteFor] = useState<Checkin | null>(null);
  const [deletePassword, setDeletePassword] = useState("");
  const [csvText, setCsvText] = useState<string | null>(null);
  const [csvResult, setCsvResult] = useState<AttendanceCsvOutcome | null>(null);
  const [csvBusy, setCsvBusy] = useState(false);
  const [shiftName, setShiftName] = useState("Office");
  const [shiftStart, setShiftStart] = useState("08:00");
  const [shiftEnd, setShiftEnd] = useState("17:00");
  const [grace, setGrace] = useState("10");
  const [weekdays, setWeekdays] = useState<boolean[]>([true, true, true, true, true, false, false]);
  const [shiftBusy, setShiftBusy] = useState(false);

  const [portalEnabled, setPortalEnabled] = useState(false);
  const [portalPort, setPortalPort] = useState("17890");
  const [portalLocations, setPortalLocations] = useState<PortalLocationDraft[]>([]);
  const [portalBusy, setPortalBusy] = useState(false);
  const [portalError, setPortalError] = useState<string | null>(null);
  const [pinEmployee, setPinEmployee] = useState<Employee | null>(null);
  const [customPin, setCustomPin] = useState("");
  const [issuedPin, setIssuedPin] = useState<PortalPinIssued | null>(null);
  const [pinBusy, setPinBusy] = useState(false);
  const [credentialBusy, setCredentialBusy] = useState<string | null>(null);
  const [punchFilter, setPunchFilter] = useState<(typeof PUNCH_FILTERS)[number]>("pending");
  const [punchBusyId, setPunchBusyId] = useState<string | null>(null);
  const [punchError, setPunchError] = useState<string | null>(null);
  const [rejectFor, setRejectFor] = useState<PortalPunchView | null>(null);
  const portalAdopted = useRef(false);

  const shifts = useQuery({ queryKey: ["shifts"], queryFn: () => command<Shift[]>("list_shifts") });
  const activeShiftId = shiftId || shifts.data?.[0]?.id || "";
  const { year, month } = monthState;

  const summary = useQuery({
    queryKey: ["attendance-summary", employee?.id, year, month, activeShiftId],
    queryFn: () =>
      command<AttendanceSummary>("attendance_summary", {
        employee_id: employee!.id,
        shift_id: activeShiftId || null,
        year,
        month,
      }),
    enabled: Boolean(employee && shifts.data?.length),
  });
  const findings = useQuery({
    queryKey: ["attendance-findings", employee?.id, year, month, activeShiftId],
    queryFn: () =>
      command<AttendanceFinding[]>("attendance_findings", {
        employee_id: employee!.id,
        shift_id: activeShiftId || null,
        year,
        month,
      }),
    enabled: Boolean(employee),
  });
  const checkins = useQuery({
    queryKey: ["checkins", employee?.id, year, month],
    queryFn: () =>
      command<Checkin[]>("list_checkins", { employee_id: employee!.id, year, month }),
    enabled: Boolean(employee),
  });

  const portalConfig = useQuery({
    queryKey: ["attendance-portal-config"],
    queryFn: () => command<AttendancePortalConfig>("attendance_portal_config"),
  });
  const portalStatus = useQuery({
    queryKey: ["portal-server-status"],
    queryFn: () => command<PortalServerStatus>("portal_server_status"),
  });
  const portalCredentials = useQuery({
    queryKey: ["employee-portal-status"],
    queryFn: () => command<PortalCredentialView[]>("employee_portal_status"),
  });
  const punches = useQuery({
    queryKey: ["portal-punches", punchFilter],
    queryFn: () =>
      command<PortalPunchView[]>("list_portal_punches", {
        status: punchFilter === "all" ? null : punchFilter,
        limit: 50,
      }),
  });

  useEffect(() => {
    if (portalAdopted.current || !portalConfig.data) return;
    setPortalEnabled(portalConfig.data.enabled);
    setPortalPort(String(portalConfig.data.port));
    setPortalLocations(
      portalConfig.data.locations.map((location) => ({
        id: location.id,
        name: location.name,
        latitude: String(location.latitude),
        longitude: String(location.longitude),
        radius_m: String(location.radius_m),
      })),
    );
    portalAdopted.current = true;
  }, [portalConfig.data]);

  const csvPreview = useMemo(() => {
    if (!csvText) return null;
    const lines = csvText.split(/\r?\n/).filter((line) => line.trim().length > 0);
    if (lines.length === 0) return { rows: 0, headerOk: false };
    const header = lines[0].split(",").map((cell) => cell.trim().toLowerCase());
    const headerOk = ["employee_no", "date", "in", "out"].every((col) => header.includes(col));
    return { rows: Math.max(0, lines.length - 1), headerOk };
  }, [csvText]);

  async function refresh() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["attendance-summary"] }),
      queryClient.invalidateQueries({ queryKey: ["attendance-findings"] }),
      queryClient.invalidateQueries({ queryKey: ["checkins"] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  async function createShift(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    const start = parseTime(shiftStart);
    const end = parseTime(shiftEnd);
    if (start === null || end === null || end <= start) {
      setError(t("attendance_shift_times"));
      return;
    }
    const mask = weekdays.reduce((value, on, index) => (on ? value | (1 << index) : value), 0);
    if (mask === 0) {
      setError(t("attendance_shift_days"));
      return;
    }
    setShiftBusy(true);
    setError(null);
    try {
      await command("create_shift", {
        name: shiftName.trim(),
        start_minute: start,
        end_minute: end,
        grace_minutes: Number(grace) || 0,
        workdays_mask: mask,
      });
      toast.ok(t("ui_created"));
      await shifts.refetch();
    } catch (caught) {
      setError(
        errorMessage(caught),
      );
    } finally {
      setShiftBusy(false);
    }
  }

  async function save(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    if (!employee) return;
    const inMinute = parseTime(inTime);
    const outMinute = parseTime(outTime);
    if (inMinute === null || outMinute === null) {
      setError(t("attendance_time_invalid"));
      return;
    }
    if (outMinute <= inMinute) {
      setError(t("attendance_out_after_in"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await command("record_checkin", {
        employee_id: employee.id,
        date,
        in_minute: inMinute,
        out_minute: outMinute,
        source: "manual",
        note: note.trim() || null,
      });
      toast.ok(t("ui_saved"));
      setNote("");
      await refresh();
    } catch (caught) {
      setError(
        errorMessage(caught),
      );
    } finally {
      setBusy(false);
    }
  }

  async function importFromDisk() {
    if (readOnly) return;
    setCsvBusy(true);
    setError(null);
    setCsvResult(null);
    try {
      const picked = await command<string | null>("pick_open_file", {
        filter_name: "CSV",
        extension: "csv",
      });
      if (!picked) return;
      const outcome = await command<AttendanceCsvOutcome>("import_attendance_file", { path: picked });
      setCsvResult(outcome);
      if (outcome.imported > 0) {
        toast.ok(t("attendance_imported", { count: outcome.imported }));
        await refresh();
      }
    } catch (caught) {
      setError(errorMessage(caught));
    } finally {
      setCsvBusy(false);
    }
  }

  async function importCsv() {
    if (readOnly) return;
    if (!csvText) return;
    setCsvBusy(true);
    setError(null);
    setCsvResult(null);
    try {
      const outcome = await command<AttendanceCsvOutcome>("import_attendance_csv", { csv: csvText });
      setCsvResult(outcome);
      if (outcome.imported > 0) {
        toast.ok(t("attendance_imported", { count: outcome.imported }));
        setCsvText(null);
        await refresh();
      }
    } catch (caught) {
      setError(
        errorMessage(caught),
      );
    } finally {
      setCsvBusy(false);
    }
  }

  function copyText(value: string) {
    navigator.clipboard
      .writeText(value)
      .then(() => toast.ok(t("ui_copied")))
      .catch((caught) => toast.error(errorMessage(caught)));
  }

  function updateLocation(id: string, field: keyof Omit<PortalLocationDraft, "id">, value: string) {
    setPortalLocations((rows) =>
      rows.map((row) => (row.id === id ? { ...row, [field]: value } : row)),
    );
  }

  function addLocation() {
    const id =
      typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
        ? crypto.randomUUID()
        : `loc-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
    setPortalLocations((rows) => [
      ...rows,
      { id, name: "", latitude: "", longitude: "", radius_m: "150" },
    ]);
  }

  async function savePortalConfig(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    setPortalBusy(true);
    setPortalError(null);
    try {
      const config: AttendancePortalConfig = {
        enabled: portalEnabled,
        port: Number(portalPort),
        locations: portalLocations.map((location) => ({
          id: location.id,
          name: location.name,
          latitude: Number(location.latitude),
          longitude: Number(location.longitude),
          radius_m: Number(location.radius_m),
        })),
      };
      await command("save_attendance_portal_config", { config });
      toast.ok(t("ui_saved"));
      await Promise.all([portalConfig.refetch(), portalStatus.refetch()]);
    } catch (caught) {
      setPortalError(errorMessage(caught));
    } finally {
      setPortalBusy(false);
    }
  }

  async function issuePin() {
    if (readOnly || !pinEmployee) return;
    const pin = customPin.trim();
    if (pin && !/^\d{4,8}$/.test(pin)) {
      setPortalError(t("portal_pin_invalid"));
      return;
    }
    setPinBusy(true);
    setPortalError(null);
    try {
      const issued = await command<PortalPinIssued>("set_employee_portal_pin", {
        employee_id: pinEmployee.id,
        pin: pin || null,
      });
      setIssuedPin(issued);
      setCustomPin("");
      setPinEmployee(null);
      toast.ok(t("portal_pin_issued_toast"));
      await queryClient.invalidateQueries({ queryKey: ["employee-portal-status"] });
    } catch (caught) {
      setPortalError(errorMessage(caught));
    } finally {
      setPinBusy(false);
    }
  }

  async function revokeCredential(employeeId: string) {
    if (readOnly) return;
    setCredentialBusy(employeeId);
    setPortalError(null);
    try {
      await command("revoke_employee_portal_credential", { employee_id: employeeId });
      toast.ok(t("portal_revoked_toast"));
      await queryClient.invalidateQueries({ queryKey: ["employee-portal-status"] });
    } catch (caught) {
      setPortalError(errorMessage(caught));
    } finally {
      setCredentialBusy(null);
    }
  }

  async function approvePunch(punch: PortalPunchView) {
    if (readOnly) return;
    setPunchBusyId(punch.id);
    setPunchError(null);
    try {
      await command("approve_portal_punch", { punch_id: punch.id, note: null });
      toast.ok(t("portal_approved_toast"));
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: ["portal-punches"] }),
        queryClient.invalidateQueries({ queryKey: ["checkins"] }),
        queryClient.invalidateQueries({ queryKey: ["today"] }),
      ]);
    } catch (caught) {
      setPunchError(errorMessage(caught));
    } finally {
      setPunchBusyId(null);
    }
  }

  async function refreshPunches() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ["portal-punches"] }),
      queryClient.invalidateQueries({ queryKey: ["checkins"] }),
      queryClient.invalidateQueries({ queryKey: ["today"] }),
    ]);
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_attendance")}</h1>
          <p>{t("attendance_subtitle")}</p>
        </div>
        <div className="page-actions">
          <div className="row" style={{ gap: 6, alignItems: "center" }}>
            <button className="btn sm" aria-label={t("people_prev_month")} onClick={() => setMonthState((current) => shiftMonth(current.year, current.month, -1))}>
              <ChevronLeft size={14} />
            </button>
            <span style={{ minWidth: 130, textAlign: "center", fontWeight: 600 }}>{formatMonthYear(year, month)}</span>
            <button className="btn sm" aria-label={t("people_next_month")} onClick={() => setMonthState((current) => shiftMonth(current.year, current.month, 1))}>
              <ChevronRight size={14} />
            </button>
          </div>
        </div>
      </div>

      {error ? (
        <div style={{ marginBottom: 12 }}>
          <ErrorBox>{error}</ErrorBox>
        </div>
      ) : null}

      <div className="grid two-col">
        <section className="card card-pad">
          <h2><Clock size={15} /> {t("attendance_shifts")}</h2>
          <QueryState isLoading={shifts.isLoading} isError={shifts.isError} error={shifts.error} onRetry={() => void shifts.refetch()} empty={(shifts.data ?? []).length === 0} emptyTitle={t("attendance_no_shift_hint")}>
            <div className="row" style={{ gap: 8, flexWrap: "wrap", marginBottom: 10 }}>
              {(shifts.data ?? []).map((shift) => (
                <button
                  key={shift.id}
                  className={`pill ${activeShiftId === shift.id ? "ok" : ""}`}
                  type="button"
                  onClick={() => setShiftId(shift.id)}
                  aria-pressed={activeShiftId === shift.id}
                >
                  {shift.name} · {formatMinute(shift.start_minute)}–{formatMinute(shift.end_minute)}
                </button>
              ))}
            </div>
          </QueryState>
          <form className="form-grid" style={{ marginTop: 2 }} onSubmit={createShift}>
            <label className="small">{t("attendance_shift_name")}<input value={shiftName} onChange={(event) => setShiftName(event.target.value)} required /></label>
            <label className="small">{t("attendance_grace")}<input type="number" min="0" max="120" value={grace} onChange={(event) => setGrace(event.target.value)} /></label>
            <label className="small">{t("attendance_shift_start")}<input type="time" value={shiftStart} onChange={(event) => setShiftStart(event.target.value)} required /></label>
            <label className="small">{t("attendance_shift_end")}<input type="time" value={shiftEnd} onChange={(event) => setShiftEnd(event.target.value)} required /></label>
            <div className="span-2">
              <span className="small faint">{t("attendance_workdays_label")}</span>
              <div className="weekday-picker" role="group" aria-label={t("attendance_workdays_label")}>
                {WEEKDAY_KEYS.map((key, index) => (
                  <button
                    key={key}
                    type="button"
                    className={`weekday-toggle ${weekdays[index] ? "active" : ""}`}
                    aria-pressed={weekdays[index]}
                    onClick={() =>
                      setWeekdays((current) => current.map((on, i) => (i === index ? !on : on)))
                    }
                  >
                    <Check size={12} aria-hidden="true" style={{ opacity: weekdays[index] ? 1 : 0.25 }} />
                    {t(key)}
                  </button>
                ))}
              </div>
            </div>
            <div className="span-2">
              <button className="btn sm" type="submit" disabled={shiftBusy || readOnly || !shiftName.trim()}>{shiftBusy ? t("attendance_adding") : t("attendance_add_shift")}</button>
            </div>
          </form>
        </section>

        <section className="card card-pad">
          <h2>{t("attendance_record_title")}</h2>
          <form onSubmit={save} className="grid" style={{ gap: 10 }}>
            <div>
              <span className="small faint">{t("attendance_employee")}</span>
              <div style={{ marginTop: 4 }}>
                <EmployeePicker value={employee} onChange={setEmployee} />
              </div>
            </div>
            <div className="form-grid">
              <label className="small">{t("attendance_date")} <input type="date" value={date} onChange={(e) => setDate(e.target.value)} required /></label>
              <label className="small">{t("attendance_in")} <input type="time" value={inTime} onChange={(e) => setInTime(e.target.value)} required /></label>
              <label className="small">{t("attendance_out")} <input type="time" value={outTime} onChange={(e) => setOutTime(e.target.value)} required /></label>
              <label className="small">{t("common_note")} <input value={note} onChange={(e) => setNote(e.target.value)} maxLength={500} /></label>
            </div>
            <div className="row">
              <button className="btn primary" type="submit" disabled={busy || readOnly || !employee}>{busy ? t("attendance_saving") : t("attendance_save")}</button>
              <span className="small faint">{t("attendance_shift_list", { shifts: (shifts.data ?? []).map((s) => s.name).join(", ") || t("attendance_no_shift_hint") })}</span>
            </div>
          </form>
        </section>
      </div>

      <section className="card card-pad" style={{ marginTop: 16 }}>
        <h2><Clock size={15} /> {t("attendance_month_register")}</h2>
        {!employee ? (
          <div className="small faint" style={{ marginTop: 6 }}>{t("attendance_pick_employee")}</div>
        ) : (
          <div className="grid" style={{ gap: 14, marginTop: 8 }}>
            <div className="grid three-col">
              <div className="card card-pad">
                <div className="small faint">{t("attendance_workdays")}</div>
                <div style={{ fontSize: 20, fontWeight: 650 }}>{summary.data?.workdays ?? "—"}</div>
              </div>
              <div className="card card-pad">
                <div className="small faint">{t("attendance_present")}</div>
                <div style={{ fontSize: 20, fontWeight: 650 }}>{summary.data?.present_days ?? "—"}</div>
              </div>
              <div className="card card-pad">
                <div className="small faint">{t("attendance_absent")}</div>
                <div style={{ fontSize: 20, fontWeight: 650 }}>{summary.data?.absent_days ?? "—"}</div>
              </div>
            </div>
            <div className="small muted">
              {t("attendance_late")}: {t("attendance_minutes", { value: summary.data?.late_minutes ?? 0 })} · {t("attendance_overtime")}: {t("attendance_minutes", { value: summary.data?.overtime_minutes ?? 0 })}
              {summary.isError ? ` · ${t("attendance_summary_failed")}` : ""}
            </div>
            {(findings.data ?? []).length > 0 ? (
              <div>
                <div style={{ fontWeight: 620, marginBottom: 4 }}>{t("attendance_findings_title")}</div>
                <ul className="small muted" style={{ margin: 0, paddingLeft: 18, lineHeight: 1.7 }}>
                  {(findings.data ?? []).map((finding, index) => (
                    <li key={index}>{finding.detail}</li>
                  ))}
                </ul>
              </div>
            ) : null}
            <div>
              <div style={{ fontWeight: 620, marginBottom: 4 }}>{t("attendance_checkins_title")}</div>
              <QueryState
                isLoading={checkins.isLoading}
                isError={checkins.isError}
                error={checkins.error}
                onRetry={() => void checkins.refetch()}
                empty={(checkins.data ?? []).length === 0}
                emptyTitle={t("attendance_no_checkins")}
              >
                <table className="table">
                  <thead>
                    <tr>
                      <th scope="col">{t("attendance_date")}</th>
                      <th scope="col">{t("attendance_in")}</th>
                      <th scope="col">{t("attendance_out")}</th>
                      <th scope="col">{t("attendance_source")}</th>
                      <th scope="col">{t("common_note")}</th>
                      <th scope="col"><span className="faint">{t("attendance_actions")}</span></th>
                    </tr>
                  </thead>
                  <tbody>
                    {(checkins.data ?? []).map((checkin) => (
                      <tr key={checkin.id}>
                        <td className="mono">{checkin.date}</td>
                        <td className="mono">{formatMinute(checkin.in_minute)}</td>
                        <td className="mono">{formatMinute(checkin.out_minute)}</td>
                        <td>{checkin.source}</td>
                        <td className="small muted">{checkin.note ?? "—"}</td>
                        <td>
                          <button className="btn ghost sm" type="button" aria-label={t("attendance_edit_checkin")} onClick={() => setEditFor(checkin)}>
                            <Pencil size={13} />
                          </button>
                          <button className="btn ghost sm" type="button" aria-label={t("attendance_delete_checkin")} onClick={() => setDeleteFor(checkin)}>
                            <Trash2 size={13} />
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </QueryState>
            </div>
          </div>
        )}
      </section>

      <section className="card card-pad" style={{ marginTop: 16 }}>
        <h2><Clock size={15} /> {t("attendance_import_title")}</h2>
        <div className="small muted" style={{ marginBottom: 8 }}>{t("attendance_import_hint")}</div>
        <div className="row" style={{ gap: 8, flexWrap: "wrap", alignItems: "center" }}>
          <input
            type="file"
            accept=".csv,text/csv"
            aria-label={t("attendance_import_aria")}
            disabled={csvBusy}
            onChange={async (event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (!file) return;
              setCsvResult(null);
              try {
                setCsvText(await file.text());
              } catch (caught) {
                setError(errorMessage(caught));
              }
            }}
          />
          {isDesktop ? (
            <button className="btn sm" type="button" disabled={csvBusy || readOnly} onClick={() => void importFromDisk()}>
              <Upload size={13} /> {t("attendance_import_file_button")}
            </button>
          ) : null}
          <button
            className="btn sm"
            type="button"
            onClick={() =>
              downloadText(
                "attendance-import-template.csv",
                ["employee_no,date,in,out", "E-001,2026-12-01,08:00,17:00"].map((line) => line.split(",").map(csvCell).join(",")).join("\n"),
                "text/csv;charset=utf-8",
              )
            }
          >
            <Download size={13} /> {t("attendance_template")}
          </button>
        </div>
        {csvPreview && !csvBusy ? (
          <div className="grid" style={{ gap: 6, marginTop: 10 }}>
            <div className="small">
              {csvPreview.headerOk
                ? t("attendance_preview_ok", { count: csvPreview.rows })
                : t("attendance_preview_bad_header")}
            </div>
            <div className="row">
              <button className="btn primary sm" type="button" disabled={readOnly || !csvPreview.headerOk || csvPreview.rows === 0} onClick={() => void importCsv()}>
                {t("attendance_import_confirm", { count: csvPreview.rows })}
              </button>
              <button className="btn sm" type="button" onClick={() => setCsvText(null)}>{t("cancel")}</button>
            </div>
          </div>
        ) : null}
        {csvBusy ? <div className="small faint" style={{ marginTop: 8 }}>{t("attendance_importing")}</div> : null}
        {csvResult && csvResult.skipped > 0 ? (
          <div className="small muted" style={{ marginTop: 8 }}>
            {t("attendance_import_skipped", { count: csvResult.skipped })}
          </div>
        ) : null}
        {csvResult && csvResult.errors.length > 0 ? (
          <div style={{ marginTop: 10 }}>
            <div className="small" style={{ fontWeight: 600 }}>{t("attendance_rejected_title", { count: csvResult.errors.length })}</div>
            <ul className="small" style={{ color: "var(--danger)", margin: "4px 0 0", paddingLeft: 18, lineHeight: 1.7, maxHeight: 180, overflowY: "auto" }}>
              {csvResult.errors.map((entry, index) => (
                <li key={index}>{entry}</li>
              ))}
            </ul>
          </div>
        ) : null}
      </section>

      <section className="card card-pad" style={{ marginTop: 16 }}>
        <h2><MapPin size={15} /> {t("portal_section_title")}</h2>
        {portalError ? (
          <div style={{ marginBottom: 10 }}>
            <ErrorBox>{portalError}</ErrorBox>
          </div>
        ) : null}
        <div className="grid two-col">
          <div className="grid" style={{ alignContent: "start", gap: 12 }}>
            <QueryState
              isLoading={portalConfig.isLoading}
              isError={portalConfig.isError}
              error={portalConfig.error}
              onRetry={() => void portalConfig.refetch()}
            >
              <form onSubmit={savePortalConfig} className="grid" style={{ gap: 12 }}>
                <div className="row" style={{ gap: 18, flexWrap: "wrap", alignItems: "flex-end" }}>
                  <label className="portal-toggle" style={{ height: 35 }}>
                    <input
                      type="checkbox"
                      checked={portalEnabled}
                      onChange={(event) => setPortalEnabled(event.target.checked)}
                    />
                    <span>{t("portal_enable")}</span>
                  </label>
                  <label className="small" style={{ width: 150 }}>
                    {t("portal_port")}
                    <input
                      type="number"
                      min="1024"
                      max="65535"
                      value={portalPort}
                      onChange={(event) => setPortalPort(event.target.value)}
                      required
                    />
                  </label>
                </div>
                <div className="grid" style={{ gap: 8 }}>
                  <div className="row" style={{ justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                    <span className="small" style={{ fontWeight: 620 }}>{t("portal_locations")}</span>
                    <button className="btn sm" type="button" disabled={readOnly} onClick={addLocation}>
                      <Plus size={13} /> {t("portal_add_location")}
                    </button>
                  </div>
                  {portalLocations.map((location, index) => (
                    <div key={location.id} className="card card-pad" style={{ display: "grid", gap: 8 }}>
                      <div className="row" style={{ gap: 8, flexWrap: "wrap", alignItems: "flex-end" }}>
                        <label className="small" style={{ flex: "1 1 160px" }}>
                          {t("portal_location_name")}
                          <input
                            value={location.name}
                            onChange={(event) => updateLocation(location.id, "name", event.target.value)}
                            aria-label={`${t("portal_location_name")} ${index + 1}`}
                            required
                            minLength={2}
                            maxLength={120}
                          />
                        </label>
                        <label className="small" style={{ flex: "1 1 110px" }}>
                          {t("portal_latitude")}
                          <input
                            type="number"
                            step="any"
                            value={location.latitude}
                            onChange={(event) => updateLocation(location.id, "latitude", event.target.value)}
                            aria-label={`${t("portal_latitude")} ${index + 1}`}
                            required
                          />
                        </label>
                        <label className="small" style={{ flex: "1 1 110px" }}>
                          {t("portal_longitude")}
                          <input
                            type="number"
                            step="any"
                            value={location.longitude}
                            onChange={(event) => updateLocation(location.id, "longitude", event.target.value)}
                            aria-label={`${t("portal_longitude")} ${index + 1}`}
                            required
                          />
                        </label>
                        <label className="small" style={{ flex: "1 1 100px" }}>
                          {t("portal_radius")}
                          <input
                            type="number"
                            step="1"
                            min="10"
                            max="10000"
                            value={location.radius_m}
                            onChange={(event) => updateLocation(location.id, "radius_m", event.target.value)}
                            aria-label={`${t("portal_radius")} ${index + 1}`}
                            required
                          />
                        </label>
                        <button
                          className="btn ghost sm"
                          type="button"
                          disabled={readOnly}
                          onClick={() =>
                            setPortalLocations((rows) => rows.filter((row) => row.id !== location.id))
                          }
                        >
                          <Trash2 size={13} /> {t("portal_remove_location")}
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
                <div>
                  <button className="btn primary" type="submit" disabled={readOnly || portalBusy}>
                    {portalBusy ? t("common_saving") : t("portal_save_config")}
                  </button>
                </div>
              </form>
            </QueryState>

            <div className="grid" style={{ gap: 8 }}>
              <div style={{ fontWeight: 620 }}>{t("portal_status_title")}</div>
              {portalStatus.isError ? (
                <ErrorBox>{errorMessage(portalStatus.error)}</ErrorBox>
              ) : portalStatus.data ? (
                <>
                  <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                    <StatusPill
                      tone={portalStatus.data.running ? "ok" : "neutral"}
                      label={
                        portalStatus.data.running
                          ? t("portal_running_port", { port: portalStatus.data.port })
                          : t("portal_not_running")
                      }
                    />
                    {portalStatus.data.error ? (
                      <span className="small" style={{ color: "var(--danger)" }}>
                        {portalStatus.data.error}
                      </span>
                    ) : null}
                  </div>
                  {portalStatus.data.urls.length === 0 ? (
                    <div className="small faint">{t("portal_no_urls")}</div>
                  ) : (
                    <ul className="grid" style={{ gap: 6, margin: 0, padding: 0, listStyle: "none" }}>
                      {portalStatus.data.urls.map((url) => (
                        <li key={url} className="row" style={{ gap: 8, justifyContent: "space-between", flexWrap: "wrap" }}>
                          <span className="mono" style={{ overflowWrap: "anywhere" }}>{url}</span>
                          <button className="btn sm" type="button" onClick={() => copyText(url)}>
                            <Copy size={13} /> {t("portal_copy_url")}
                          </button>
                        </li>
                      ))}
                    </ul>
                  )}
                  <div className="small faint">{t("portal_url_hint")}</div>
                </>
              ) : (
                <div className="small faint">{t("loading")}</div>
              )}
            </div>
          </div>

          <div className="grid" style={{ alignContent: "start", gap: 12 }}>
            <div className="grid" style={{ gap: 10 }}>
              <div style={{ fontWeight: 620 }}>{t("portal_pin_title")}</div>
              <div>
                <span className="small faint">{t("attendance_employee")}</span>
                <div style={{ marginTop: 4 }}>
                  <EmployeePicker value={pinEmployee} onChange={setPinEmployee} />
                </div>
              </div>
              <Field label={t("portal_pin_custom")} hint={t("portal_pin_custom_hint")}>
                <input
                  value={customPin}
                  inputMode="numeric"
                  maxLength={8}
                  onChange={(event) => setCustomPin(event.target.value.replace(/\D/g, ""))}
                />
              </Field>
              <div>
                <button
                  className="btn sm"
                  type="button"
                  disabled={readOnly || pinBusy || !pinEmployee}
                  onClick={() => void issuePin()}
                >
                  {pinBusy ? t("common_saving") : t("portal_pin_issue")}
                </button>
              </div>
              {issuedPin ? (
                <div
                  className="card card-pad"
                  role="status"
                  style={{ borderColor: "var(--accent)", background: "var(--accent-soft)" }}
                >
                  <div style={{ fontWeight: 650 }}>
                    {t("portal_pin_issued_line", {
                      name: issuedPin.full_name,
                      no: issuedPin.employee_no,
                      pin: issuedPin.pin,
                    })}
                  </div>
                  <div className="small muted" style={{ marginTop: 4 }}>
                    {t("portal_pin_once_note")}
                  </div>
                  <button className="btn sm" type="button" style={{ marginTop: 8 }} onClick={() => copyText(issuedPin.pin)}>
                    <Copy size={13} /> {t("portal_pin_copy")}
                  </button>
                </div>
              ) : null}
            </div>

            <QueryState
              isLoading={portalCredentials.isLoading}
              isError={portalCredentials.isError}
              error={portalCredentials.error}
              onRetry={() => void portalCredentials.refetch()}
              empty={(portalCredentials.data ?? []).length === 0}
              emptyTitle={t("portal_credentials_empty")}
            >
              <div>
                {(portalCredentials.data ?? []).map((credential) => (
                  <div
                    key={credential.employee_id}
                    className="list-row"
                    style={{ paddingLeft: 0, paddingRight: 0, alignItems: "flex-start", flexWrap: "wrap" }}
                  >
                    <div className="grow">
                      <div className="title">{credential.full_name}</div>
                      <div className="meta">
                        {credential.employee_no} · {t("portal_last_login")}:{" "}
                        {credential.last_login_at ? formatDateTime(credential.last_login_at) : "-"}
                      </div>
                      <div className="row" style={{ gap: 6, marginTop: 6, flexWrap: "wrap" }}>
                        <StatusPill
                          tone={credential.active ? "ok" : "neutral"}
                          label={credential.active ? t("portal_active") : t("portal_inactive")}
                        />
                        {credential.locked ? (
                          <StatusPill tone="warn" label={t("portal_locked")} />
                        ) : null}
                      </div>
                    </div>
                    {credential.active ? (
                      <button
                        className="btn ghost sm"
                        type="button"
                        disabled={readOnly || credentialBusy === credential.employee_id}
                        onClick={() => void revokeCredential(credential.employee_id)}
                      >
                        {t("portal_revoke")}
                      </button>
                    ) : null}
                  </div>
                ))}
              </div>
            </QueryState>
          </div>
        </div>

        <div className="grid" style={{ gap: 10, marginTop: 16 }}>
          <div className="row" style={{ justifyContent: "space-between", gap: 10, flexWrap: "wrap" }}>
            <h3 style={{ margin: 0 }}>{t("portal_punch_inbox")}</h3>
            <label className="small">
              {t("portal_punch_filter")}{" "}
              <select
                value={punchFilter}
                onChange={(event) => setPunchFilter(event.target.value as (typeof PUNCH_FILTERS)[number])}
                aria-label={t("portal_punch_filter")}
              >
                <option value="pending">{t("status_pending")}</option>
                <option value="approved">{t("status_approved")}</option>
                <option value="rejected">{t("status_rejected")}</option>
                <option value="all">{t("portal_status_all")}</option>
              </select>
            </label>
          </div>
          {punchError ? <ErrorBox>{punchError}</ErrorBox> : null}
          <QueryState
            isLoading={punches.isLoading}
            isError={punches.isError}
            error={punches.error}
            onRetry={() => void punches.refetch()}
            empty={(punches.data ?? []).length === 0}
            emptyTitle={t("portal_punches_empty")}
          >
            <div className="grid" style={{ gap: 8 }}>
              {(punches.data ?? []).map((punch) => (
                <div key={punch.id} className="card card-pad" style={{ display: "grid", gap: 6 }}>
                  <div className="row" style={{ justifyContent: "space-between", gap: 8, flexWrap: "wrap" }}>
                    <div style={{ fontWeight: 600 }}>
                      {punch.employee_name}{" "}
                      <span className="faint">({punch.employee_no})</span>
                    </div>
                    <StatusPill
                      tone={
                        punch.status === "approved"
                          ? "ok"
                          : punch.status === "rejected"
                            ? "bad"
                            : "warn"
                      }
                      label={punch.status}
                    />
                  </div>
                  <div className="small muted">
                    <span className="mono">{punch.work_date}</span> ·{" "}
                    {punch.kind === "in" ? t("portal_kind_in") : t("portal_kind_out")} ·{" "}
                    <span className="mono">{formatMinute(punch.minute)}</span>
                  </div>
                  <div className="small muted">
                    {t("portal_punch_distance", {
                      distance: Math.round(punch.distance_m),
                      location: punch.location_name,
                      radius: punch.radius_m,
                    })}
                  </div>
                  {punch.review_note ? (
                    <div className="small">
                      {t("portal_review_note", { note: punch.review_note })}
                    </div>
                  ) : null}
                  {punch.status === "pending" ? (
                    <div className="row" style={{ gap: 8, flexWrap: "wrap", marginTop: 2 }}>
                      <button
                        className="btn primary sm"
                        type="button"
                        disabled={readOnly || punchBusyId === punch.id}
                        onClick={() => void approvePunch(punch)}
                      >
                        {t("common_approve")}
                      </button>
                      <button
                        className="btn ghost sm"
                        type="button"
                        disabled={readOnly || punchBusyId === punch.id}
                        onClick={() => setRejectFor(punch)}
                      >
                        {t("common_reject")}
                      </button>
                    </div>
                  ) : null}
                </div>
              ))}
            </div>
          </QueryState>
        </div>
      </section>

      {editFor ? (
        <EditCheckinDialog readOnly={readOnly}
          checkin={editFor}
          onClose={() => setEditFor(null)}
          onSaved={async () => {
            setEditFor(null);
            toast.ok(t("ui_saved"));
            await refresh();
          }}
          onError={setError}
        />
      ) : null}
      {deleteFor ? (
        <Modal
          title={t("attendance_delete_title")}
          subtitle={t("attendance_delete_body", { date: deleteFor.date, name: employee?.full_name ?? "" })}
          onClose={() => { setDeleteFor(null); setDeletePassword(""); }}
          footer={
            <>
              <button className="btn" type="button" onClick={() => { setDeleteFor(null); setDeletePassword(""); }}>{t("cancel")}</button>
              <button className="btn primary" form="delete-checkin-form" type="submit" disabled={busy || !deletePassword}>
                {t("common_delete")}
              </button>
            </>
          }
        >
          <form
            id="delete-checkin-form"
            className="grid"
            style={{ gap: 12 }}
            onSubmit={(event) => {
              event.preventDefault();
              const target = deleteFor;
              setDeleteFor(null);
              setBusy(true);
              void command("reauth", { password: deletePassword })
                .then(() => {
                  setDeletePassword("");
                  return command("delete_checkin", { checkin_id: target.id });
                })
                .then(async () => {
                  toast.ok(t("ui_deleted"));
                  await refresh();
                })
                .catch((caught) => setError(errorMessage(caught)))
                .finally(() => setBusy(false));
            }}
          >
            <Field label={t("offboarding_confirm_password")}>
              <PasswordField value={deletePassword} onChange={setDeletePassword} autoComplete="current-password" autoFocus />
            </Field>
          </form>
        </Modal>
      ) : null}
      {rejectFor ? (
        <ReasonDialog
          title={t("portal_reject_title")}
          body={`${rejectFor.employee_name} (${rejectFor.employee_no}) · ${rejectFor.work_date} · ${formatMinute(rejectFor.minute)}`}
          confirmLabel={t("common_reject")}
          danger
          minLength={5}
          reasonLabel={t("portal_reject_reason_label")}
          onClose={() => setRejectFor(null)}
          onSubmit={async (reason) => {
            await command("reject_portal_punch", { punch_id: rejectFor.id, reason });
            toast.ok(t("portal_rejected_toast"));
            await refreshPunches();
          }}
        />
      ) : null}
    </>
  );
}

function EditCheckinDialog({
  checkin,
  onClose,
  onSaved,
  onError,
  readOnly = false,
}: {
  checkin: Checkin;
  onClose: () => void;
  onSaved: () => Promise<void>;
  onError: (error: string | null) => void;
  readOnly?: boolean;
}) {
  const t = useT();
  const [inTime, setInTime] = useState(formatMinute(checkin.in_minute));
  const [outTime, setOutTime] = useState(formatMinute(checkin.out_minute));
  const [note, setNote] = useState(checkin.note ?? "");
  const [busy, setBusy] = useState(false);
  const [dialogError, setDialogError] = useState<string | null>(null);

  async function submit(event: React.FormEvent) {
    if (readOnly) return;
    event.preventDefault();
    const inMinute = parseTime(inTime);
    const outMinute = parseTime(outTime);
    if (inMinute === null || outMinute === null) {
      setDialogError(t("attendance_time_invalid"));
      return;
    }
    if (outMinute <= inMinute) {
      setDialogError(t("attendance_out_after_in"));
      return;
    }
    setBusy(true);
    setDialogError(null);
    try {
      await command("update_checkin", {
        checkin_id: checkin.id,
        in_minute: inMinute,
        out_minute: outMinute,
        note: note.trim() || null,
      });
      await onSaved();
    } catch (caught) {
      const text = errorMessage(caught);
      setDialogError(text);
      onError(text);
    } finally {
      setBusy(false);
    }
  }

  return (
    <Modal
      title={t("attendance_edit_title", { date: checkin.date })}
      onClose={onClose}
      footer={
        <>
          <button className="btn" type="button" onClick={onClose} disabled={busy}>{t("cancel")}</button>
          <button className="btn primary" form="edit-checkin-form" type="submit" disabled={busy}>
            {busy ? t("attendance_saving") : t("common_save_changes")}
          </button>
        </>
      }
    >
      <form id="edit-checkin-form" onSubmit={submit} className="grid" style={{ gap: 12 }}>
        <div className="small muted">{t("attendance_edit_hint")}</div>
        <div className="form-grid">
          <label className="small">{t("attendance_in")}<input type="time" value={inTime} onChange={(event) => setInTime(event.target.value)} required /></label>
          <label className="small">{t("attendance_out")}<input type="time" value={outTime} onChange={(event) => setOutTime(event.target.value)} required /></label>
          <label className="small span-2">{t("common_note")}<input value={note} onChange={(event) => setNote(event.target.value)} maxLength={500} /></label>
        </div>
        {dialogError ? <ErrorBox>{dialogError}</ErrorBox> : null}
      </form>
    </Modal>
  );
}
