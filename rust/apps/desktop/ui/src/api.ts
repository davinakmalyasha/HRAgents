import { invoke } from "@tauri-apps/api/core";
import type { EvaluationView } from "./types";

const tauriAvailable = Boolean(
  (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__,
);

export const isDesktop = tauriAvailable;

export async function command<T>(name: string, args: Record<string, unknown> = {}): Promise<T> {
  if (tauriAvailable) {
    return invoke<T>(name, args);
  }
  const { mock } = await import("./api.mock");
  return mock<T>(name, args);
}

export async function commandRaw(name: string, args: Record<string, unknown> = {}): Promise<Uint8Array> {
  if (tauriAvailable) {
    const buffer = await invoke<ArrayBuffer>(name, args);
    return new Uint8Array(buffer);
  }
  const { mock } = await import("./api.mock");
  const wrapped = await mock<{ base64: string }>(name === "read_document_raw" ? "read_document" : name, args);
  const binary = atob(wrapped.base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

export function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 8192;
  for (let index = 0; index < bytes.length; index += chunk) {
    binary += String.fromCharCode(...bytes.subarray(index, index + chunk));
  }
  return btoa(binary);
}

/** Download text content as a file (CSV exports, ICS invites, payslip HTML). */
export function downloadText(filename: string, text: string, mime = "text/plain;charset=utf-8"): void {
  // UTF-8 BOM on CSV so id-ID Excel opens exports as UTF-8 instead of
  // ANSI (mojibake on Indonesian names).
  const content = mime.includes("text/csv") && !text.startsWith("\uFEFF") ? `\uFEFF${text}` : text;
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  URL.revokeObjectURL(url);
}

/** Download base64-encoded binary content as a file (ZIP packets). */
export function downloadBase64(filename: string, base64: string, mime = "application/octet-stream"): void {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  const blob = new Blob([bytes], { type: mime });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  URL.revokeObjectURL(url);
}

/** Escape one CSV cell (quotes, commas, newlines) for generated exports. */
export function csvCell(value: string | number | null | undefined): string {
  let text = value === null || value === undefined ? "" : String(value);
  // Formula-injection guard: a string cell starting with =, +, -, @
  // (spreadsheet formula triggers) is neutralized with a leading
  // apostrophe. Numbers are exempt (a negative amount is data).
  if (typeof value === "string" && /^[=+\-@\t\r|%]/.test(text)) {
    text = `'${text}`;
  }
  return /[",\n\r]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
}

/** Exact sen→decimal string for CSV money (no float division). */
export function senToDecimalString(sen: number): string {
  const negative = sen < 0;
  const absolute = Math.abs(sen);
  const whole = Math.floor(absolute / 100);
  const cents = String(absolute % 100).padStart(2, "0");
  return `${negative ? "-" : ""}${whole}.${cents}`;
}

export function formatIdr(sen: number): string {
  const negative = sen < 0;
  const absolute = Math.abs(sen);
  const whole = Math.floor(absolute / 100);
  const cents = String(absolute % 100).padStart(2, "0");
  const grouped = whole.toLocaleString("id-ID");
  return `${negative ? "-" : ""}Rp${grouped},${cents}`;
}

export function shortRef(id: string, prefix: string): string {
  return `#${prefix}-${id.replaceAll("-", "").slice(0, 6).toUpperCase()}`;
}

let formatLocale = "en-GB";

export function setFormatLocale(locale: string): void {
  formatLocale = locale.startsWith("id") ? "id-ID" : "en-GB";
}

export function formatDays(x2: number): string {
  if (formatLocale === "id-ID") return `${x2 / 2} hari`;
  return `${x2 / 2} day${x2 === 2 ? "" : "s"}`;
}

export function formatNumber(value: number): string {
  return new Intl.NumberFormat(formatLocale).format(value);
}

export function formatMonthYear(year: number, month: number): string {
  return new Intl.DateTimeFormat(formatLocale, {
    month: "long",
    year: "numeric",
    timeZone: "UTC",
  }).format(new Date(Date.UTC(year, month - 1, 1)));
}

// The host may be UTC while the business day is Asia/Jakarta. Date defaults in
// forms and screens must use the business calendar, never the host clock.
export function businessToday(): string {
  return new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Jakarta",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(new Date());
}

export function businessMonthStart(): string {
  return `${businessToday().slice(0, 7)}-01`;
}

export function formatDate(value: string | null | undefined): string {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat(formatLocale, {
    day: "2-digit",
    month: "short",
    year: "numeric",
    timeZone: "Asia/Jakarta",
  }).format(date);
}

export function formatDateTime(value: string | null | undefined): string {
  if (!value) return "—";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat(formatLocale, {
    day: "2-digit",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
    timeZone: "Asia/Jakarta",
  }).format(date);
}

export function policyKind(policy: EvaluationView["policy"]): string {
  if (typeof policy === "string") return policy;
  if ("GatedRejection" in policy) return "GatedRejection";
  if ("Blocked" in policy) return "Blocked";
  return "HumanReview";
}

// ---------------------------------------------------------------------------
