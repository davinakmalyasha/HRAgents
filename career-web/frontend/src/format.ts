import type { Fad, Job } from "./types";

export function formatDate(iso: string | undefined | null): string {
  if (!iso) return "-";
  const date = new Date(iso);
  return Number.isNaN(date.getTime())
    ? "-"
    : date.toLocaleDateString("id-ID", { day: "numeric", month: "short", year: "numeric" });
}

export function formatGpaCenti(centi: number | null | undefined): string {
  if (centi === null || centi === undefined) return "-";
  return (Number(centi) / 100).toFixed(2);
}

function todayLocalISO(): string {
  const now = new Date();
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return `${now.getFullYear()}-${month}-${day}`;
}

// expires_on may be a date ("YYYY-MM-DD") or a full ISO datetime; only the
// calendar date matters for the open/closed decision (mirrors legacy app.js).
export function expiryISODate(jobOrValue: Job | string | undefined | null): string {
  const raw = jobOrValue && typeof jobOrValue === "object" ? jobOrValue.expires_on : jobOrValue;
  if (!raw) return "";
  const text = String(raw).trim();
  const match = /^(\d{4})-(\d{2})-(\d{2})/.exec(text);
  if (match) return `${match[1]}-${match[2]}-${match[3]}`;
  const parsed = new Date(text);
  if (Number.isNaN(parsed.getTime())) return "";
  const month = String(parsed.getMonth() + 1).padStart(2, "0");
  const day = String(parsed.getDate()).padStart(2, "0");
  return `${parsed.getFullYear()}-${month}-${day}`;
}

export function formatExpiryDate(jobOrValue: Job | string | undefined | null): string {
  const iso = expiryISODate(jobOrValue);
  if (!iso) return "-";
  const [year, month, day] = iso.split("-").map(Number);
  const date = new Date(year, month - 1, day);
  return Number.isNaN(date.getTime())
    ? "-"
    : date.toLocaleDateString("id-ID", { day: "numeric", month: "short", year: "numeric" });
}

export function isJobClosed(job: Job): boolean {
  const expiry = expiryISODate(job);
  return Boolean(expiry && expiry < todayLocalISO());
}

export function toCount(value: unknown): number {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

export function toPct(value: unknown): number {
  const num = Number(value);
  if (!Number.isFinite(num)) return 0;
  return Math.max(0, Math.min(100, Math.round(num)));
}

export function fadParts(job: Job): string[] {
  if (!job.fad) return [];
  const fad: Fad = job.fad;
  return [
    fad.min_gpa_centi !== null && fad.min_gpa_centi !== undefined
      ? `IPK minimum ${formatGpaCenti(fad.min_gpa_centi)}`
      : "",
    Array.isArray(fad.required_majors) && fad.required_majors.length
      ? `Jurusan: ${fad.required_majors.join(", ")}`
      : "",
    `Pengalaman minimum ${fad.min_experience_months ?? 0} bulan`,
    fad.min_accreditation ? `Akreditasi minimum ${fad.min_accreditation}` : "",
  ].filter(Boolean);
}

export function isPlausibleEmail(value: string): boolean {
  return value.length <= 254 && /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(value);
}

export function prefersReducedMotion(): boolean {
  return (
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}
