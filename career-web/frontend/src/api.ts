import type {
  Account,
  ApplyPayload,
  ApplyResult,
  CvExtractResult,
  Job,
  MyApplication,
  Overview,
  Profile,
  ProfilePayload,
} from "./types";

// API base: "" (same origin) by default; VITE_API_BASE overrides for split
// deploys. In dev the Vite proxy forwards /api to the local Rust server.
const API_BASE = (import.meta.env.VITE_API_BASE ?? "").replace(/\/$/, "");

export function apiUrl(path: string): string {
  return `${API_BASE}${path}`;
}

export class ApiError extends Error {
  readonly status: number;
  constructor(status: number, message: string) {
    super(message);
    this.name = "ApiError";
    this.status = status;
  }
}

let unauthorizedHandler: (() => void) | null = null;
export function setUnauthorizedHandler(handler: (() => void) | null): void {
  unauthorizedHandler = handler;
}

interface RawResult {
  status: number;
  body: unknown;
}

function serverMessage(body: unknown, status: number): string {
  if (body && typeof body === "object") {
    const record = body as Record<string, unknown>;
    if (typeof record.error === "string" && record.error) return record.error;
    if (typeof record.message === "string" && record.message) return record.message;
  }
  if (status === 401) return "Sesi Anda berakhir — silakan masuk terlebih dahulu.";
  if (status === 403) return "Anda tidak memiliki akses ke data ini.";
  if (status === 404) return "Data tidak ditemukan.";
  if (status === 413) return "Berkas terlalu besar.";
  if (status >= 500) return "Kesalahan pada server. Silakan coba lagi sebentar lagi.";
  return `Permintaan gagal (HTTP ${status}).`;
}

async function rawRequest(path: string, init: RequestInit = {}): Promise<RawResult> {
  let response: Response;
  try {
    response = await fetch(apiUrl(path), { credentials: "include", ...init });
  } catch {
    throw new ApiError(0, "Tidak dapat terhubung ke server. Periksa koneksi internet Anda lalu coba lagi.");
  }
  let body: unknown = {};
  try {
    body = await response.json();
  } catch {
    body = {};
  }
  return { status: response.status, body };
}

function unwrap<T>(
  result: RawResult,
  opts: { notifyUnauthorized?: boolean } = {},
): T {
  if (result.status < 200 || result.status >= 300) {
    if (result.status === 401 && opts.notifyUnauthorized !== false) {
      unauthorizedHandler?.();
    }
    throw new ApiError(result.status, serverMessage(result.body, result.status));
  }
  return result.body as T;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

const EMPTY_PROFILE: Profile = {
  full_name: "",
  email: "",
  phone: "",
  major: "",
  university: "",
  accreditation: "",
  gpa: null,
  experience_months: 0,
  address: "",
  headline: "",
};

export function normalizeProfile(raw: unknown): Profile {
  const src = isRecord(raw) ? raw : {};
  const str = (key: string) => (typeof src[key] === "string" ? (src[key] as string) : "");
  const gpa = src.gpa;
  const exp = Number(src.experience_months);
  return {
    full_name: str("full_name"),
    email: str("email"),
    phone: str("phone"),
    major: str("major"),
    university: str("university"),
    accreditation: str("accreditation"),
    gpa: gpa === null || gpa === undefined || gpa === "" ? null : Number(gpa),
    experience_months: Number.isFinite(exp) ? exp : 0,
    address: str("address"),
    headline: str("headline"),
  };
}

export function normalizeAccount(body: unknown): Account {
  const acc = isRecord(body) && isRecord(body.account) ? body.account : isRecord(body) ? body : {};
  // `{account:{profile}}` (legacy), `{profile}` and flat profile fields are
  // all tolerated: known keys are picked out either way.
  const profile = normalizeProfile(acc.profile ?? acc);
  const email =
    (typeof acc.email === "string" && acc.email) || profile.email || "";
  if (!profile.email) profile.email = email;
  return {
    id: typeof acc.id === "string" ? acc.id : undefined,
    email,
    full_name: typeof acc.full_name === "string" ? acc.full_name : profile.full_name || undefined,
    profile,
  };
}

// ---------------------------------------------------------------------------
// Endpoints. Where the brief's mirrored contract and the legacy Node server
// disagree on a path, the brief's path is tried first and the legacy path is
// the fallback (see RESIDUAL in the frontend README / delivery note).
// ---------------------------------------------------------------------------

export async function getHealth(): Promise<unknown> {
  return unwrap(await rawRequest("/api/health"), { notifyUnauthorized: false });
}

export async function getJobs(): Promise<Job[]> {
  const body = unwrap<unknown>(await rawRequest("/api/jobs"), { notifyUnauthorized: false });
  if (Array.isArray(body)) return body as Job[];
  if (isRecord(body) && Array.isArray(body.jobs)) return body.jobs as Job[];
  return [];
}

export async function getJob(id: string): Promise<Job> {
  const body = unwrap<unknown>(
    await rawRequest(`/api/jobs/${encodeURIComponent(id)}`),
    { notifyUnauthorized: false },
  );
  const job = isRecord(body) && isRecord(body.job) ? body.job : body;
  return job as Job;
}

export async function getMe(): Promise<Account | null> {
  let result = await rawRequest("/api/me");
  if (result.status === 404) result = await rawRequest("/api/auth/me");
  if (result.status === 401) return null;
  const body = unwrap<unknown>(result, { notifyUnauthorized: false });
  try {
    return normalizeAccount(body);
  } catch {
    return null;
  }
}

export async function login(email: string, password: string): Promise<Account> {
  const body = unwrap<unknown>(
    await rawRequest("/api/auth/login", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ email, password }),
    }),
    { notifyUnauthorized: false },
  );
  return normalizeAccount(body);
}

export async function register(
  fullName: string,
  email: string,
  password: string,
): Promise<Account> {
  const body = unwrap<unknown>(
    await rawRequest("/api/auth/register", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ full_name: fullName, email, password }),
    }),
    { notifyUnauthorized: false },
  );
  return normalizeAccount(body);
}

export async function logout(): Promise<void> {
  await rawRequest("/api/auth/logout", { method: "POST" });
}

export async function getOverview(): Promise<Overview> {
  const body = unwrap<unknown>(await rawRequest("/api/me/overview"));
  return isRecord(body) ? (body as Overview) : {};
}

export async function updateProfile(payload: ProfilePayload): Promise<Account> {
  const init: RequestInit = {
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  };
  let result = await rawRequest("/api/me/profile", { ...init, method: "PATCH" });
  if (result.status === 404 || result.status === 405) {
    result = await rawRequest("/api/profile", { ...init, method: "PUT" });
  }
  const body = unwrap<unknown>(result);
  return normalizeAccount(body);
}

export async function getMyApplications(): Promise<MyApplication[]> {
  let result = await rawRequest("/api/me/applications");
  if (result.status === 404) result = await rawRequest("/api/my-applications");
  const body = unwrap<unknown>(result);
  if (Array.isArray(body)) return body as MyApplication[];
  if (isRecord(body) && Array.isArray(body.applications)) {
    return body.applications as MyApplication[];
  }
  return [];
}

function fileToText(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result ?? ""));
    reader.onerror = () => reject(new ApiError(0, "Gagal membaca berkas CV."));
    reader.readAsText(file);
  });
}

function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const buffer = reader.result as ArrayBuffer;
      const bytes = new Uint8Array(buffer);
      let binary = "";
      const chunkSize = 0x8000;
      for (let i = 0; i < bytes.length; i += chunkSize) {
        binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
      }
      resolve(btoa(binary));
    };
    reader.onerror = () => reject(new ApiError(0, "Gagal membaca berkas CV."));
    reader.readAsArrayBuffer(file);
  });
}

function normalizeExtract(body: unknown): CvExtractResult | null {
  if (!isRecord(body)) return null;
  const text = typeof body.cv_text === "string" ? body.cv_text : typeof body.text === "string" ? body.text : "";
  if (!text) return null;
  const rawFields =
    (isRecord(body.fields) && body.fields) ||
    (isRecord(body.extracted_fields) && body.extracted_fields) ||
    (isRecord(body.profile_fields) && body.profile_fields) ||
    {};
  const fields: Partial<Profile> = {};
  for (const [key, value] of Object.entries(rawFields)) {
    if (value !== undefined && value !== null && value !== "") {
      (fields as Record<string, unknown>)[key] = value;
    }
  }
  return {
    parser: typeof body.parser === "string" ? body.parser : undefined,
    char_count:
      typeof body.char_count === "number" ? body.char_count : text.length,
    cv_text: text,
    fields,
  };
}

/**
 * CV transcription. The brief specifies multipart POST /api/cv/extract; the
 * legacy server expects JSON {filename, cv_text | cv_base64}. Multipart is
 * tried first; on any non-extractable response the JSON form is sent, which
 * the legacy server answers and the mirrored Rust server should too (or it
 * ignores the second call because the first already succeeded).
 */
export async function extractCv(file: File): Promise<CvExtractResult> {
  const form = new FormData();
  form.append("file", file);
  form.append("filename", file.name);

  let multipartError: ApiError | null = null;
  try {
    const result = await rawRequest("/api/cv/extract", { method: "POST", body: form });
    if (result.status >= 200 && result.status < 300) {
      const normalized = normalizeExtract(result.body);
      if (normalized) return normalized;
      multipartError = new ApiError(result.status, "Server tidak mengembalikan teks CV.");
    } else {
      multipartError = new ApiError(result.status, serverMessage(result.body, result.status));
    }
  } catch (err) {
    multipartError = err instanceof ApiError ? err : new ApiError(0, "Gagal mentranskripsikan CV.");
  }

  // JSON fallback (legacy harness protocol).
  const ext = (file.name.split(".").pop() ?? "").toLowerCase();
  const payload: Record<string, string> = { filename: file.name };
  if (ext === "pdf") payload.cv_base64 = await fileToBase64(file);
  else payload.cv_text = await fileToText(file);

  const result = await rawRequest("/api/cv/extract", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
  if (result.status >= 200 && result.status < 300) {
    const normalized = normalizeExtract(result.body);
    if (normalized) return normalized;
    throw new ApiError(result.status, "Server tidak mengembalikan teks CV.");
  }
  // Prefer the JSON attempt's error: for the legacy server it carries the
  // real reason (e.g. 422 unreadable PDF). Offline both fail identically.
  throw new ApiError(
    result.status,
    serverMessage(result.body, result.status) ||
      (multipartError ? multipartError.message : "Gagal mentranskripsikan CV."),
  );
}

export async function submitApplication(payload: ApplyPayload): Promise<ApplyResult> {
  const body = unwrap<ApplyResult>(
    await rawRequest("/api/apply", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    }),
  );
  return body;
}

export interface PsikotesPayload {
  dominant_bucket: string;
  aptitude_bp: number;
}

export interface PsikotesResult {
  id?: string;
  external_id?: string;
  psikotes?: {
    dominant_bucket?: string;
    aptitude_bp?: number;
    passed_standard?: boolean;
    [key: string]: unknown;
  };
  [key: string]: unknown;
}

export async function submitPsikotes(
  externalId: string,
  payload: PsikotesPayload,
): Promise<PsikotesResult> {
  const init: RequestInit = {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  };
  let result = await rawRequest(`/api/psychotest/${encodeURIComponent(externalId)}`, init);
  if (result.status === 404) {
    result = await rawRequest(`/api/apply/${encodeURIComponent(externalId)}/psikotes`, init);
  }
  return unwrap<PsikotesResult>(result);
}

export function cvDownloadUrl(externalId: string): string {
  return apiUrl(`/api/apply/${encodeURIComponent(externalId)}/cv`);
}

export { EMPTY_PROFILE };
