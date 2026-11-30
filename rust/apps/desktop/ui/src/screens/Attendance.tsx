import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Clock } from "lucide-react";
import { businessToday, command } from "../api";
import type { AttendanceCsvOutcome, Employee } from "../types";
import { ErrorBox } from "../components/ui";
import { useT } from "../i18n";

interface Shift {
  id: string;
  name: string;
  start_minute: number;
  end_minute: number;
  grace_minutes: number;
  workdays_mask: number;
}

interface AttendanceSummary {
  employee_id: string;
  year: number;
  month: number;
  workdays: number;
  present_days: number;
  absent_days: number;
  late_minutes: number;
  overtime_minutes: number;
  worked_minutes: number;
}

function minutes(input: string): number {
  const [h, m] = input.split(":").map(Number);
  return h * 60 + m;
}

export function Attendance() {
  const t = useT();
  const employees = useQuery({ queryKey: ["employees"], queryFn: () => command<Employee[]>("list_employees") });
  const shifts = useQuery({ queryKey: ["shifts"], queryFn: () => command<Shift[]>("list_shifts") });
  const [employeeId, setEmployeeId] = useState("");
  const [date, setDate] = useState(businessToday());
  const [inTime, setInTime] = useState("08:00");
  const [outTime, setOutTime] = useState("17:00");
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [csvResult, setCsvResult] = useState<AttendanceCsvOutcome | null>(null);
  const [csvBusy, setCsvBusy] = useState(false);
  const [shiftName, setShiftName] = useState("Office");
  const [shiftStart, setShiftStart] = useState("08:00");
  const [shiftEnd, setShiftEnd] = useState("17:00");
  const [grace, setGrace] = useState("10");
  const [shiftBusy, setShiftBusy] = useState(false);
  const summary = useQuery({
    queryKey: ["attendance-summary", employeeId, date.slice(0, 7), shifts.data?.[0]?.id],
    queryFn: () =>
      command<AttendanceSummary>("attendance_summary", {
        employee_id: employeeId,
        shift_id: shifts.data?.[0]?.id ?? null,
        year: Number(date.slice(0, 4)),
        month: Number(date.slice(5, 7)),
      }),
    enabled: Boolean(employeeId && shifts.data?.length),
  });

  async function createShift(event: React.FormEvent) {
    event.preventDefault();
    setShiftBusy(true);
    setError(null);
    try {
      await command("create_shift", {
        name: shiftName,
        start_minute: minutes(shiftStart),
        end_minute: minutes(shiftEnd),
        grace_minutes: Number(grace),
        workdays_mask: 31,
      });
      setSaved(true);
      await shifts.refetch();
    } catch (caught) {
      setError(typeof caught === "object" && caught && "message" in caught ? String((caught as { message: unknown }).message) : String(caught));
    } finally {
      setShiftBusy(false);
    }
  }

  async function save() {
    setError(null);
    setSaved(false);
    try {
      await command("record_checkin", {
        employee_id: employeeId,
        date,
        in_minute: minutes(inTime),
        out_minute: minutes(outTime),
        source: "manual",
        note: null,
      });
      setSaved(true);
      await summary.refetch();
    } catch (caught) {
      setError(typeof caught === "object" && caught && "message" in caught ? String((caught as { message: unknown }).message) : String(caught));
    }
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>{t("nav_attendance")}</h1>
          <p>{t("attendance_subtitle")}</p>
        </div>
      </div>
      <div className="grid two-col">
        <section className="card card-pad">
          <h2><Clock size={15} /> {t("attendance_shifts")}</h2>
          <div className="small muted" style={{ marginBottom: 10 }}>
            {t("attendance_no_shifts")}
          </div>
          <div className="row" style={{ gap: 8, flexWrap: "wrap", marginBottom: 10 }}>
            {(shifts.data ?? []).map((shift) => (
              <span className="pill" key={shift.id}>{shift.name} · {String(Math.floor(shift.start_minute / 60)).padStart(2, "0")}:{String(shift.start_minute % 60).padStart(2, "0")}–{String(Math.floor(shift.end_minute / 60)).padStart(2, "0")}:{String(shift.end_minute % 60).padStart(2, "0")}</span>
            ))}
          </div>
          <form className="form-grid" style={{ marginTop: 2 }} onSubmit={createShift}>
            <label className="small">{t("attendance_shift_name")}<input value={shiftName} onChange={(event) => setShiftName(event.target.value)} /></label>
            <label className="small">{t("attendance_grace")}<input type="number" min="0" max="120" value={grace} onChange={(event) => setGrace(event.target.value)} /></label>
            <label className="small">{t("attendance_shift_start")}<input type="time" value={shiftStart} onChange={(event) => setShiftStart(event.target.value)} /></label>
            <label className="small">{t("attendance_shift_end")}<input type="time" value={shiftEnd} onChange={(event) => setShiftEnd(event.target.value)} /></label>
            <div className="span-2">
              <button className="btn sm" type="submit" disabled={shiftBusy || !shiftName.trim()}>{shiftBusy ? t("attendance_adding") : t("attendance_add_shift")}</button>
            </div>
          </form>
        </section>
      </div>
      <section className="card card-pad" style={{ marginTop: 16 }}>
        <h2><Clock size={15} /> {t("attendance_import_title")}</h2>
        <div className="small muted" style={{ marginBottom: 8 }}>
          {t("attendance_import_hint")}
        </div>
        <input
          type="file"
          accept=".csv,text/csv"
          aria-label={t("attendance_import_aria")}
          disabled={csvBusy}
          onChange={async (event) => {
            const file = event.target.files?.[0];
            if (!file) return;
            setCsvBusy(true);
            setError(null);
            setCsvResult(null);
            try {
              const csv = await file.text();
              const outcome = await command<AttendanceCsvOutcome>("import_attendance_csv", { csv });
              setCsvResult(outcome);
              await summary.refetch();
            } catch (caught) {
              setError(typeof caught === "object" && caught && "message" in caught ? String((caught as { message: unknown }).message) : String(caught));
            } finally {
              setCsvBusy(false);
              event.target.value = "";
            }
          }}
        />
        {csvResult ? (
          <div className="small" style={{ marginTop: 8 }}>
            {t("attendance_imported", { count: csvResult.imported })}
            {csvResult.errors.length > 0 ? ` ${t("attendance_rejected", { errors: csvResult.errors.join("; ") })}` : ""}
          </div>
        ) : null}
      </section>
      <div className="grid two-col" style={{ marginTop: 16 }}>
        <section className="card card-pad">
          <h2><Clock size={15} /> {t("attendance_record_title")}</h2>
          <div className="form-grid">
            <label className="small span-2">{t("attendance_employee")}
              <select value={employeeId} onChange={(e) => setEmployeeId(e.target.value)}>
                <option value="">{t("common_select")}</option>
                {(employees.data ?? []).map((e) => (
                  <option key={e.id} value={e.id}>{e.full_name} ({e.employee_no})</option>
                ))}
              </select>
            </label>
            <label className="small">{t("attendance_date")} <input type="date" value={date} onChange={(e) => setDate(e.target.value)} /></label>
            <label className="small">{t("attendance_in")} <input type="time" value={inTime} onChange={(e) => setInTime(e.target.value)} /></label>
            <label className="small">{t("attendance_out")} <input type="time" value={outTime} onChange={(e) => setOutTime(e.target.value)} /></label>
          </div>
          <div className="small faint">{t("attendance_shift_list", { shifts: (shifts.data ?? []).map((s) => s.name).join(", ") || t("attendance_no_shift_hint") })}</div>
          {error ? <ErrorBox>{error}</ErrorBox> : null}
          {saved ? <div className="pill ok">{t("attendance_saved")}</div> : null}
          <button className="btn primary" onClick={save} disabled={!employeeId}>{t("attendance_save")}</button>
        </section>
        <section className="card card-pad">
          <h2>{t("attendance_monthly_summary")}</h2>
          {summary.data ? (
            <ul className="small">
              <li>{t("attendance_workdays")}: {summary.data.workdays}</li>
              <li>{t("attendance_present")}: {summary.data.present_days}</li>
              <li>{t("attendance_absent")}: {summary.data.absent_days}</li>
              <li>{t("attendance_late")}: {t("attendance_minutes", { value: summary.data.late_minutes })}</li>
              <li>{t("attendance_overtime")}: {t("attendance_minutes", { value: summary.data.overtime_minutes })}</li>
            </ul>
          ) : (
            <div className="small faint">{t("attendance_pick_employee")}</div>
          )}
        </section>
      </div>
    </>
  );
}
