// career-web test harness server — localhost only, Node >=18 stdlib only.
// NOT production: harness-grade candidate accounts (scrypt-hashed passwords,
// in-memory sessions), JSON-file storage in the data directory. There is no
// TLS here; never expose this beyond localhost.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import crypto from "node:crypto";
import { fileURLToPath } from "node:url";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const PORT = Number.parseInt(process.env.CAREER_WEB_PORT || "18741", 10);
const DATA_DIR = process.env.CAREER_WEB_DATA
  ? path.resolve(process.env.CAREER_WEB_DATA)
  : path.join(rootDir, "data");
const APPLICATIONS_FILE = path.join(DATA_DIR, "applications.json");
const CVS_DIR = path.join(DATA_DIR, "cvs");
const OWNERS_FILE = path.join(DATA_DIR, "application-owners.json");
const ACCOUNTS_FILE = path.join(DATA_DIR, "accounts.json");
const DATA_JOBS_FILE = path.join(DATA_DIR, "jobs.json");
const SEED_JOBS_FILE = path.join(rootDir, "seed", "jobs.json");
const MAX_BODY_BYTES = 2 * 1024 * 1024;
const MAX_CV_BODY_BYTES = 12 * 1024 * 1024;
const MAX_CV_BYTES = 8 * 1024 * 1024;
const MAX_CV_CHARS = 200_000;
const MAX_PASSWORD_CHARS = 1024;
const MAX_B64_CHARS = Math.ceil(MAX_CV_BYTES / 3) * 4;
const EXPORT_FORMAT = "hragents-web-applications/1";
const SESSION_COOKIE = "cw_session";
const ACCREDITATIONS = ["", "Unggul", "A", "B", "C"];

// ---------------------------------------------------------------------------
// STORAGE BOUNDARY — COMPANY SWAP POINT: replace this section with a
// SQLite/HTTP API; handlers outside this section must not change. Every
// persistence read/write (JSON files, CV files, jobs source) goes through
// `store`; outside this section `fs` is used only to serve static files.
// ---------------------------------------------------------------------------

function loadJsonFile(file, fallback) {
  store.ensureDataDir();
  if (!fs.existsSync(file)) return fallback;
  try {
    const parsed = JSON.parse(fs.readFileSync(file, "utf8"));
    return parsed === null || parsed === undefined ? fallback : parsed;
  } catch {
    return fallback;
  }
}

function saveJsonFile(file, value) {
  store.ensureDataDir();
  const tmpFile = `${file}.tmp`;
  fs.writeFileSync(tmpFile, `${JSON.stringify(value, null, 2)}\n`, "utf8");
  fs.renameSync(tmpFile, file);
}

// The transcribed CV text is also persisted as its own file per application
// (data/cvs/<external_id>-cv.txt) so selection always has the document the
// candidate actually submitted, independent of the applications JSON.
function cvFilePath(externalId) {
  return path.join(CVS_DIR, `${externalId}-cv.txt`);
}

// Jobs source cache, keyed by candidate file mtime+size: repeated reads skip
// the disk parse, but a mid-run jobs.json override (new mtime/size) still
// takes effect without a restart.
let jobsCache = { key: null, jobs: [] };

function jobsStatKey(file) {
  try {
    const stat = fs.statSync(file);
    return `${file}|${stat.mtimeMs}|${stat.size}`;
  } catch {
    return null;
  }
}

const store = {
  ensureDataDir() {
    fs.mkdirSync(DATA_DIR, { recursive: true });
  },
  loadApplications() {
    const parsed = loadJsonFile(APPLICATIONS_FILE, []);
    return Array.isArray(parsed) ? parsed : [];
  },
  saveApplications(applications) {
    saveJsonFile(APPLICATIONS_FILE, applications);
  },
  loadOwners() {
    const parsed = loadJsonFile(OWNERS_FILE, {});
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  },
  saveOwners(owners) {
    saveJsonFile(OWNERS_FILE, owners);
  },
  loadAccounts() {
    const parsed = loadJsonFile(ACCOUNTS_FILE, []);
    return Array.isArray(parsed) ? parsed : [];
  },
  saveAccounts(accounts) {
    saveJsonFile(ACCOUNTS_FILE, accounts);
  },
  loadJobs() {
    for (const candidate of [DATA_JOBS_FILE, SEED_JOBS_FILE]) {
      const key = jobsStatKey(candidate);
      if (key === null) continue;
      if (jobsCache.key === key) return jobsCache.jobs;
      try {
        const parsed = JSON.parse(fs.readFileSync(candidate, "utf8"));
        if (Array.isArray(parsed)) {
          jobsCache = { key, jobs: parsed };
          return parsed;
        }
      } catch {
        // Fall through to the next candidate / empty list.
      }
    }
    return [];
  },
  ownerAccountId(externalId) {
    return store.loadOwners()[externalId] || null;
  },
  saveCvFile(externalId, cvText) {
    store.ensureDataDir();
    fs.mkdirSync(CVS_DIR, { recursive: true });
    fs.writeFileSync(cvFilePath(externalId), cvText, "utf8");
  },
  readCvFile(externalId) {
    const file = cvFilePath(externalId);
    return fs.existsSync(file) ? fs.readFileSync(file) : null;
  },
};
function nextExternalId(applications) {
  let max = 0;
  for (const app of applications) {
    const match = /^WEB-(\d+)$/.exec(String(app.external_id || ""));
    if (match) max = Math.max(max, Number.parseInt(match[1], 10));
  }
  return `WEB-${String(max + 1).padStart(4, "0")}`;
}

function isNonEmptyString(value) {
  return typeof value === "string" && value.trim().length > 0;
}

function trimString(value) {
  if (value === null || value === undefined) return "";
  return String(value).trim();
}

function trimField(value, maxLength = 500) {
  return trimString(value).slice(0, maxLength);
}

function decodeSegment(value) {
  try {
    return decodeURIComponent(value);
  } catch {
    return null;
  }
}

function isSafeExternalId(value) {
  return typeof value === "string" && value.length <= 64 && /^[A-Za-z0-9_-]+$/.test(value);
}

function sendJson(res, statusCode, payload, extraHeaders = {}) {
  const body = `${JSON.stringify(payload)}\n`;
  res.writeHead(statusCode, {
    "Content-Type": "application/json; charset=utf-8",
    "Content-Length": Buffer.byteLength(body),
    ...extraHeaders,
  });
  res.end(body);
}

function sendError(res, statusCode, message) {
  sendJson(res, statusCode, { error: message });
}

function readJsonBody(req, maxBytes = MAX_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let tooLarge = false;
    req.on("data", (chunk) => {
      if (tooLarge) return; // Drain and discard so the 413 response can be sent cleanly.
      total += chunk.length;
      if (total > maxBytes) {
        tooLarge = true;
        chunks.length = 0;
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => {
      if (tooLarge) {
        const err = new Error(`ukuran body permintaan melebihi batas ${maxBytes} byte`);
        err.statusCode = 413;
        reject(err);
        return;
      }
      const raw = Buffer.concat(chunks).toString("utf8");
      if (!raw.trim()) {
        resolve({});
        return;
      }
      try {
        const parsed = JSON.parse(raw);
        if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
          const err = new Error("body permintaan harus berupa objek JSON");
          err.statusCode = 400;
          reject(err);
          return;
        }
        resolve(parsed);
      } catch {
        const err = new Error("body permintaan bukan JSON yang valid");
        err.statusCode = 400;
        reject(err);
      }
    });
    req.on("error", reject);
  });
}

function normalizeGpaCenti(body) {
  // Returns { ok: true, value } or { ok: false, error }.
  if (body.gpa_centi !== undefined && body.gpa_centi !== null && body.gpa_centi !== "") {
    const num = Number(body.gpa_centi);
    if (!Number.isFinite(num) || num < 0 || num > 400) {
      return { ok: false, error: "gpa_centi harus angka antara 0 dan 400" };
    }
    return { ok: true, value: Math.round(num) };
  }
  if (body.gpa !== undefined && body.gpa !== null && body.gpa !== "") {
    const num = Number(body.gpa);
    if (!Number.isFinite(num) || num < 0 || num > 4) {
      return { ok: false, error: "gpa harus angka antara 0 dan 4.0" };
    }
    return { ok: true, value: Math.round(num * 100) };
  }
  return { ok: true, value: null };
}

// ---------------------------------------------------------------------------
// Candidate accounts (harness-grade): scrypt password hashes + cookie sessions.
// ---------------------------------------------------------------------------

const SESSION_TTL_MS = 7 * 24 * 60 * 60 * 1000; // matches cookie Max-Age below
const sessions = new Map(); // token -> { accountId, expiresAt } (in-memory; restart = re-login)

function pruneExpiredSessions() {
  const now = Date.now();
  for (const [token, session] of sessions) {
    if (!session || session.expiresAt <= now) sessions.delete(token);
  }
}

function setSession(token, accountId) {
  sessions.set(token, { accountId, expiresAt: Date.now() + SESSION_TTL_MS });
}

function hashPassword(password) {
  const salt = crypto.randomBytes(16).toString("hex");
  const hash = crypto.scryptSync(password, salt, 64).toString("hex");
  return { salt, hash };
}

function verifyPassword(password, salt, expectedHash) {
  try {
    const actual = crypto.scryptSync(password, salt, 64);
    const expected = Buffer.from(expectedHash, "hex");
    return actual.length === expected.length && crypto.timingSafeEqual(actual, expected);
  } catch {
    return false;
  }
}

function parseCookies(req) {
  const header = req.headers.cookie || "";
  const cookies = {};
  for (const part of header.split(";")) {
    const idx = part.indexOf("=");
    if (idx > 0) {
      const rawValue = part.slice(idx + 1).trim();
      try {
        cookies[part.slice(0, idx).trim()] = decodeURIComponent(rawValue);
      } catch {
        cookies[part.slice(0, idx).trim()] = rawValue;
      }
    }
  }
  return cookies;
}

function dropPresentedSession(req) {
  const token = parseCookies(req)[SESSION_COOKIE];
  if (token) sessions.delete(token);
}

let dummyCredentials = null;
function verifyAgainstDummy(password) {
  if (!dummyCredentials) {
    const salt = crypto.randomBytes(16).toString("hex");
    dummyCredentials = { salt, hash: crypto.scryptSync("bukan-kata-sandi", salt, 64).toString("hex") };
  }
  verifyPassword(password, dummyCredentials.salt, dummyCredentials.hash);
}

function currentAccount(req) {
  const token = parseCookies(req)[SESSION_COOKIE];
  if (!token) return null;
  const session = sessions.get(token);
  if (!session) return null;
  if (session.expiresAt <= Date.now()) {
    sessions.delete(token);
    return null;
  }
  return store.loadAccounts().find((acc) => acc.id === session.accountId) || null;
}

function publicAccount(account) {
  return {
    id: account.id,
    email: account.email,
    full_name: account.profile.full_name,
    profile: { ...account.profile },
  };
}

function sessionCookieHeader(token) {
  return `${SESSION_COOKIE}=${encodeURIComponent(token)}; HttpOnly; Path=/; SameSite=Lax; Max-Age=${Math.floor(SESSION_TTL_MS / 1000)}`;
}

function normalizeEmail(value) {
  return trimString(value).toLowerCase();
}

function isPlausibleEmail(value) {
  return typeof value === "string" && value.length <= 254 && /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(value);
}

function emptyProfile(overrides = {}) {
  return {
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
    ...overrides,
  };
}

// Validate + normalize a profile-shaped body. Returns { ok, profile } or { ok:false, error }.
function normalizeProfile(body, base = emptyProfile()) {
  const profile = { ...base };
  const stringFields = ["full_name", "phone", "major", "university", "address", "headline"];
  for (const field of stringFields) {
    if (body[field] !== undefined) profile[field] = trimString(body[field]).slice(0, 500);
  }
  if (body.email !== undefined) profile.email = normalizeEmail(body.email).slice(0, 500);
  if (body.accreditation !== undefined) {
    const acc = trimString(body.accreditation);
    if (!ACCREDITATIONS.includes(acc)) return { ok: false, error: "akreditasi harus Unggul, A, B, C, atau kosong" };
    profile.accreditation = acc;
  }
  if (body.gpa !== undefined) {
    if (body.gpa === null || body.gpa === "") {
      profile.gpa = null;
    } else {
      const num = Number(body.gpa);
      if (!Number.isFinite(num) || num < 0 || num > 4) return { ok: false, error: "gpa harus angka antara 0 dan 4.0" };
      profile.gpa = Math.round(num * 100) / 100;
    }
  }
  if (body.experience_months !== undefined) {
    if (body.experience_months === null || body.experience_months === "") {
      profile.experience_months = 0;
    } else {
      const num = Number(body.experience_months);
      if (!Number.isFinite(num) || num < 0) return { ok: false, error: "pengalaman (bulan) harus angka non-negatif" };
      profile.experience_months = Math.trunc(num);
    }
  }
  return { ok: true, profile };
}

// Link guest applications (same email, unowned) to a freshly authenticated
// account so candidates who applied before registering still find them.
function claimApplicationsForAccount(account) {
  const applications = store.loadApplications();
  const owners = store.loadOwners();
  let changed = false;
  for (const app of applications) {
    if (!owners[app.external_id] && normalizeEmail(app.email) === account.email) {
      owners[app.external_id] = account.id;
      changed = true;
    }
  }
  if (changed) store.saveOwners(owners);
}

function handleRegister(req, res, body) {
  pruneExpiredSessions();
  const fullName = trimField(body.full_name);
  const email = normalizeEmail(body.email);
  const password = typeof body.password === "string" ? body.password : "";
  if (!fullName) return sendError(res, 400, "nama lengkap wajib diisi");
  if (!isPlausibleEmail(email)) return sendError(res, 400, "email yang valid wajib diisi");
  if (password.length < 8) return sendError(res, 400, "kata sandi minimal 8 karakter");
  if (password.length > MAX_PASSWORD_CHARS) {
    return sendError(res, 400, `kata sandi terlalu panjang (maksimal ${MAX_PASSWORD_CHARS} karakter)`);
  }

  const accounts = store.loadAccounts();
  if (accounts.some((acc) => acc.email === email)) {
    return sendError(res, 409, "email sudah terdaftar — silakan masuk");
  }
  const { salt, hash } = hashPassword(password);
  const account = {
    id: `acc-${crypto.randomBytes(8).toString("hex")}`,
    email,
    pw_salt: salt,
    pw_hash: hash,
    profile: emptyProfile({ full_name: fullName, email }),
    created_at: new Date().toISOString(),
  };
  accounts.push(account);
  store.saveAccounts(accounts);
  claimApplicationsForAccount(account);

  dropPresentedSession(req);
  const token = crypto.randomBytes(32).toString("hex");
  setSession(token, account.id);
  return sendJson(res, 201, { account: publicAccount(account) }, { "Set-Cookie": sessionCookieHeader(token) });
}

function handleLogin(req, res, body) {
  pruneExpiredSessions();
  const email = normalizeEmail(body.email);
  const password = typeof body.password === "string" ? body.password : "";
  const account = store.loadAccounts().find((acc) => acc.email === email);
  // Generic message: never reveal whether the email exists. Unknown emails
  // still pay a scrypt verification so timing does not enumerate accounts.
  if (!account) {
    verifyAgainstDummy(password.length <= MAX_PASSWORD_CHARS ? password : "x");
    return sendError(res, 401, "email atau kata sandi salah");
  }
  if (password.length > MAX_PASSWORD_CHARS || !verifyPassword(password, account.pw_salt, account.pw_hash)) {
    return sendError(res, 401, "email atau kata sandi salah");
  }
  claimApplicationsForAccount(account);
  dropPresentedSession(req);
  const token = crypto.randomBytes(32).toString("hex");
  setSession(token, account.id);
  return sendJson(res, 200, { account: publicAccount(account) }, { "Set-Cookie": sessionCookieHeader(token) });
}

function handleLogout(req, res) {
  const token = parseCookies(req)[SESSION_COOKIE];
  if (token) sessions.delete(token);
  return sendJson(res, 200, { ok: true }, {
    "Set-Cookie": `${SESSION_COOKIE}=; HttpOnly; Path=/; SameSite=Lax; Max-Age=0`,
  });
}

function handleProfileUpdate(req, res, body, account) {
  const normalized = normalizeProfile(body, account.profile);
  if (!normalized.ok) return sendError(res, 400, normalized.error);
  const profile = normalized.profile;
  if (!isPlausibleEmail(profile.email)) {
    return sendError(res, 400, "email yang valid wajib diisi");
  }
  if (!profile.full_name) return sendError(res, 400, "nama lengkap wajib diisi");
  const accounts = store.loadAccounts();
  const clash = accounts.find((acc) => acc.email === profile.email && acc.id !== account.id);
  if (clash) return sendError(res, 409, "email sudah digunakan akun lain");
  const stored = accounts.find((acc) => acc.id === account.id);
  if (!stored) return sendError(res, 401, "silakan masuk terlebih dahulu");
  stored.email = profile.email;
  stored.profile = profile;
  store.saveAccounts(accounts);
  claimApplicationsForAccount(stored);
  return sendJson(res, 200, { account: publicAccount(stored) });
}

function handleMyApplications(req, res, account) {
  const owners = store.loadOwners();
  const mine = store.loadApplications()
    .filter((app) => owners[app.external_id] === account.id)
    .map((app) => ({
      external_id: app.external_id,
      job_id: app.job_id,
      job_title: app.job_title,
      submitted_at: app.submitted_at,
      has_psikotes: Boolean(app.psikotes),
      psikotes: app.psikotes
        ? {
            dominant_bucket: app.psikotes.dominant_bucket,
            aptitude_bp: app.psikotes.aptitude_bp,
            passed_standard: app.psikotes.passed_standard,
          }
        : null,
    }));
  return sendJson(res, 200, { applications: mine });
}

function overviewProfile(account) {
  const profile = (account && account.profile) || {};
  return {
    full_name: trimString(profile.full_name),
    email: trimString(profile.email) || String(account.email || ""),
    phone: trimString(profile.phone),
    major: trimString(profile.major),
    university: trimString(profile.university),
    accreditation: trimString(profile.accreditation),
    gpa: profile.gpa === undefined ? null : profile.gpa,
    experience_months: Number.isFinite(Number(profile.experience_months))
      ? Number(profile.experience_months)
      : 0,
    address: trimString(profile.address),
    headline: trimString(profile.headline),
  };
}

function profileCompletenessPct(profile) {
  const checks = [
    isNonEmptyString(profile.full_name),
    isNonEmptyString(profile.email),
    isNonEmptyString(profile.phone),
    isNonEmptyString(profile.major),
    isNonEmptyString(profile.university),
    isNonEmptyString(profile.accreditation),
    profile.gpa !== null && profile.gpa !== undefined,
    Number(profile.experience_months) > 0,
    isNonEmptyString(profile.address),
    isNonEmptyString(profile.headline),
  ];
  return checks.filter(Boolean).length * 10;
}

function handleOverview(req, res, account) {
  claimApplicationsForAccount(account);
  const owners = store.loadOwners();
  const mine = store.loadApplications().filter((app) => owners[app.external_id] === account.id);
  let latest = null;
  for (const app of mine) {
    if (!latest || String(app.submitted_at || "") >= String(latest.submitted_at || "")) {
      latest = app;
    }
  }
  const psikotesDone = mine.filter((app) => Boolean(app.psikotes)).length;
  const profile = overviewProfile(account);
  return sendJson(res, 200, {
    profile_completeness_pct: profileCompletenessPct(profile),
    applications_total: mine.length,
    psikotes_done: psikotesDone,
    psikotes_pending: mine.length - psikotesDone,
    latest_application: latest
      ? {
          external_id: latest.external_id,
          job_title: latest.job_title,
          submitted_at: latest.submitted_at,
          has_psikotes: Boolean(latest.psikotes),
        }
      : null,
    profile,
  });
}

// ---------------------------------------------------------------------------
// CV transcription (harness reuse of the desktop pipeline idea):
// txt passthrough + a minimal stdlib PDF text extractor -> profile fields.
// The candidate reviews every suggestion; nothing is saved implicitly.
// ---------------------------------------------------------------------------

function decodePdfLiteral(raw) {
  // raw = bytes of a PDF literal string body (without the parens), latin1 text.
  let out = "";
  for (let i = 0; i < raw.length; i += 1) {
    const ch = raw[i];
    if (ch !== "\\") {
      out += ch;
      continue;
    }
    const next = raw[i + 1];
    if (next === undefined) break;
    i += 1;
    if (next === "n") out += "\n";
    else if (next === "r") out += "\r";
    else if (next === "t") out += "\t";
    else if (next === "(" || next === ")" || next === "\\") out += next;
    else if (/[0-7]/.test(next)) {
      let octal = next;
      while (octal.length < 3 && /[0-7]/.test(raw[i + 1] || "")) octal += raw[++i];
      out += String.fromCharCode(Number.parseInt(octal, 8) & 0xff);
    } else if (next === "\n") {
      // line continuation
    } else out += next;
  }
  return out;
}

function decodePdfHex(hex) {
  const clean = (hex || "").replace(/\s+/g, "");
  if (clean.length < 4) return "";
  try {
    const bytes = Buffer.from(clean.length % 2 ? `${clean}0` : clean, "hex");
    if (bytes[0] === 0xfe && bytes[1] === 0xff) {
      // UTF-16BE
      let out = "";
      for (let i = 2; i + 1 < bytes.length; i += 2) out += String.fromCharCode(bytes.readUInt16BE(i));
      return out;
    }
    return bytes.toString("latin1").replace(/\u0000/g, "");
  } catch {
    return "";
  }
}

function extractTextFromContentStream(content) {
  const parts = [];
  let extractedLength = 0;
  let lastString = "";
  let lastArray = "";
  let i = 0;
  const n = content.length;
  while (i < n && extractedLength < MAX_CV_CHARS) {
    const ch = content[i];
    if (ch === "(") {
      // Literal string with nesting + escapes.
      let depth = 1;
      let j = i + 1;
      let raw = "";
      while (j < n && depth > 0) {
        const c = content[j];
        if (c === "\\") {
          raw += c + (content[j + 1] || "");
          j += 2;
          continue;
        }
        if (c === "(") depth += 1;
        else if (c === ")") {
          depth -= 1;
          if (depth === 0) break;
        }
        raw += c;
        j += 1;
      }
      lastString = decodePdfLiteral(raw);
      lastArray += lastString;
      i = j + 1;
      continue;
    }
    if (ch === "[") {
      lastArray = "";
      i += 1;
      continue;
    }
    if (ch === "]") {
      i += 1;
      continue;
    }
    if (ch === "<" && content[i + 1] !== "<") {
      const end = content.indexOf(">", i + 1);
      if (end === -1) break;
      lastString = decodePdfHex(content.slice(i + 1, end));
      lastArray += lastString;
      i = end + 1;
      continue;
    }
    if (/[A-Za-z'"*]/.test(ch)) {
      let j = i;
      while (j < n && /[A-Za-z'"*]/.test(content[j])) j += 1;
      const op = content.slice(i, j);
      if (op === "Tj" || op === "'" || op === '"') {
        if (lastString) {
          parts.push(lastString);
          extractedLength += lastString.length;
        }
      } else if (op === "TJ") {
        if (lastArray) {
          parts.push(lastArray);
          extractedLength += lastArray.length;
        }
      } else if (op === "Td" || op === "TD" || op === "T*" || op === "ET") {
        parts.push("\n");
        extractedLength += 1;
      }
      lastString = "";
      lastArray = "";
      i = j;
      continue;
    }
    i += 1;
  }
  return parts.join("").slice(0, MAX_CV_CHARS);
}

function extractPdfText(buffer) {
  const parts = [];
  let totalLength = 0;
  let streamCount = 0;
  let cursor = 0;
  const marker = Buffer.from("stream", "latin1");
  while (streamCount < 60 && totalLength < MAX_CV_CHARS) {
    const at = buffer.indexOf(marker, cursor);
    if (at === -1) break;
    let start = at + marker.length;
    if (buffer[start] === 0x0d && buffer[start + 1] === 0x0a) start += 2;
    else if (buffer[start] === 0x0a || buffer[start] === 0x0d) start += 1;
    const endMarker = buffer.indexOf(Buffer.from("endstream", "latin1"), start);
    if (endMarker === -1) break;
    const chunk = buffer.subarray(start, endMarker);
    let content = null;
    try {
      content = zlib.inflateSync(chunk, { maxOutputLength: MAX_CV_BYTES }).toString("latin1");
    } catch (err) {
      if (err && err.code === "ERR_BUFFER_TOO_LARGE") {
        content = null;
      } else {
        // Uncompressed stream (or unsupported filter): read as-is; text ops
        // simply won't match binary noise.
        content = chunk.toString("latin1");
      }
    }
    if (content && content.includes("BT") && (content.includes("Tj") || content.includes("TJ"))) {
      const text = extractTextFromContentStream(content);
      if (text.trim()) {
        parts.push(text);
        totalLength += text.length + 1;
      }
    }
    streamCount += 1;
    cursor = endMarker + 9;
  }
  return parts.join("\n").slice(0, MAX_CV_CHARS);
}

function cleanField(value) {
  return trimString(value).replace(/\s+/g, " ").slice(0, 200);
}

function extractProfileFields(text) {
  const fields = {};
  const lines = text.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
  const labeled = (patterns) => {
    for (const line of lines) {
      for (const pattern of patterns) {
        const match = pattern.exec(line);
        if (match && match[1]) return cleanField(match[1]);
      }
    }
    return "";
  };

  const fullName = labeled([/^(?:nama(?:\s+lengkap)?|full\s*name)\s*[:\-]\s*(.+)$/i]);
  if (fullName) fields.full_name = fullName;

  const emailMatch = /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/.exec(text);
  if (emailMatch) fields.email = emailMatch[0].toLowerCase();

  const phone = labeled([/^(?:telepon|phone|telp|hp|no\.?\s*hp|whatsapp|wa)\s*[:\-]\s*(.+)$/i])
    || ((/(?:\+62|62|0)8\d{7,13}/.exec(text.replace(/[\s.-]/g, "")) || [])[0] || "");
  if (phone) fields.phone = cleanField(phone);

  const address = labeled([/^(?:alamat|address)\s*[:\-]\s*(.+)$/i]);
  if (address) fields.address = address;

  const headline = labeled([/^headline\s*[:\-]\s*(.+)$/i]);
  if (headline) fields.headline = headline;

  let major = labeled([/^(?:jurusan|program\s*studi|prodi|major)\s*[:\-]\s*(.+)$/i]);
  if (!major) {
    const s1 = /\bS1\s+([A-Z][A-Za-z&/\s]{2,40}?)[,\n]/.exec(text);
    if (s1) major = cleanField(s1[1]);
  }
  if (major) fields.major = major;

  let university = labeled([/^(?:universitas|university|perguruan\s*tinggi|kampus)\s*[:\-]\s*(.+)$/i]);
  if (!university) {
    const hit = lines.find((line) => /\b(Universitas|Institut|Sekolah Tinggi|Politeknik)\b/.test(line) && line.length <= 80);
    if (hit) university = cleanField(hit);
  }
  if (university) fields.university = university;

  let accreditation = labeled([/^akreditasi\s*[:\-]?\s*(Unggul|A|B|C)\b/i]);
  if (!accreditation) {
    const hit = /akreditasi\s*[:=]?\s*(Unggul|A|B|C)\b/i.exec(text);
    if (hit) accreditation = hit[1];
  }
  if (accreditation) {
    fields.accreditation = accreditation === "Unggul" ? "Unggul" : accreditation.toUpperCase();
  }

  let gpa = null;
  const gpaMatch = /(?:IPK|GPA)\s*[:=]?\s*([0-4][.,]\d{1,2})/i.exec(text);
  if (gpaMatch) {
    const num = Number(gpaMatch[1].replace(",", "."));
    if (Number.isFinite(num) && num >= 0 && num <= 4) gpa = Math.round(num * 100) / 100;
  }
  if (gpa !== null) fields.gpa = gpa;

  let experience = null;
  const expLabeled = /pengalaman\s*(?:\(bulan\)|bulan)?\s*[:\-]?\s*(\d{1,3})\s*(bulan|tahun)?/i.exec(text);
  if (expLabeled) {
    experience = expLabeled[2] && expLabeled[2].toLowerCase() === "tahun"
      ? Number.parseInt(expLabeled[1], 10) * 12
      : Number.parseInt(expLabeled[1], 10);
  }
  if (experience === null) {
    const years = /(\d{1,2})\s*tahun\s*pengalaman/i.exec(text);
    if (years) experience = Number.parseInt(years[1], 10) * 12;
  }
  if (experience === null) {
    const months = /(\d{1,3})\s*bulan\s*pengalaman/i.exec(text);
    if (months) experience = Number.parseInt(months[1], 10);
  }
  if (experience !== null && Number.isFinite(experience) && experience >= 0) {
    fields.experience_months = experience;
  }

  return fields;
}

async function handleCvExtract(req, res) {
  const body = await readJsonBody(req, MAX_CV_BODY_BYTES);
  const filename = trimString(body.filename || body.cv_filename);
  const extMatch = /\.([a-z0-9]+)$/i.exec(filename);
  const ext = extMatch ? extMatch[1].toLowerCase() : "";
  let text = "";
  let parser = "";

  if (["txt", "md", "markdown", "text", "csv"].includes(ext)) {
    text = typeof body.cv_text === "string" ? body.cv_text : "";
    parser = "txt";
  } else if (ext === "pdf") {
    parser = "pdf-minimal";
    let b64 = typeof body.cv_base64 === "string" ? body.cv_base64 : "";
    if (!b64.trim()) return sendError(res, 400, "cv_base64 wajib diisi untuk berkas PDF");
    if (/^data:[^,]*;base64,/i.test(b64)) b64 = b64.slice(b64.indexOf(",") + 1);
    const cleaned = b64.replace(/\s+/g, "").replace(/-/g, "+").replace(/_/g, "/");
    if (!/^[A-Za-z0-9+/]*={0,2}$/.test(cleaned) || cleaned.length % 4 === 1) {
      return sendError(res, 400, "cv_base64 bukan base64 yang valid");
    }
    if (cleaned.length > MAX_B64_CHARS) {
      return sendError(res, 413, "file CV melebihi batas 8 MB");
    }
    let buffer;
    try {
      buffer = Buffer.from(cleaned, "base64");
    } catch {
      return sendError(res, 400, "cv_base64 bukan base64 yang valid");
    }
    if (buffer.length === 0) return sendError(res, 400, "file CV kosong");
    if (buffer.length > MAX_CV_BYTES) return sendError(res, 413, "file CV melebihi batas 8 MB");
    text = extractPdfText(buffer);
  } else {
    return sendError(res, 400, `jenis berkas tidak didukung (.${ext || "?"}) — gunakan .txt atau .pdf`);
  }

  const normalized = text.slice(0, MAX_CV_CHARS);
  if (!normalized.trim()) {
    return sendError(res, 422, "teks CV tidak terbaca — PDF mungkin hasil pindai (gambar) atau kosong; coba berkas .txt");
  }
  return sendJson(res, 200, {
    parser,
    char_count: normalized.length,
    cv_text: normalized,
    fields: extractProfileFields(normalized),
  });
}

// ---------------------------------------------------------------------------
// Applications + psikotes (export contract unchanged — ownership lives in a
// sidecar file and never leaks into /api/export).
// ---------------------------------------------------------------------------

const STATIC_FILES = {
  "/": { file: "index.html", contentType: "text/html; charset=utf-8" },
  "/index.html": { file: "index.html", contentType: "text/html; charset=utf-8" },
  "/app.js": { file: "app.js", contentType: "text/javascript; charset=utf-8" },
  "/styles.css": { file: "styles.css", contentType: "text/css; charset=utf-8" },
};
const SPA_PREFIXES = ["/jobs/", "/login", "/register", "/profile", "/my-applications", "/psikotes", "/dashboard"];

function handleApply(req, res, body, account) {
  if (!isNonEmptyString(body.full_name)) return sendError(res, 400, "nama lengkap wajib diisi");
  if (!isNonEmptyString(body.email)) return sendError(res, 400, "email wajib diisi");
  if (!isNonEmptyString(body.job_id)) return sendError(res, 400, "job_id wajib diisi");
  if (!isNonEmptyString(body.cv_text)) return sendError(res, 400, "cv_text wajib diisi");
  if (body.consent !== true) return sendError(res, 400, "persetujuan wajib diberikan");

  const gpa = normalizeGpaCenti(body);
  if (!gpa.ok) return sendError(res, 400, gpa.error);

  let experienceMonths = 0;
  if (body.experience_months !== undefined && body.experience_months !== null && body.experience_months !== "") {
    const num = Number(body.experience_months);
    if (!Number.isFinite(num) || num < 0) {
      return sendError(res, 400, "pengalaman (bulan) harus angka non-negatif");
    }
    experienceMonths = Math.trunc(num);
  }

  const jobId = trimString(body.job_id);
  const jobs = store.loadJobs();
  const job = jobs.find((candidate) => candidate && candidate.id === jobId);
  if (!job) return sendError(res, 400, "lowongan tidak ditemukan");
  if (job.expires_on) {
    const expiryDate = String(job.expires_on).slice(0, 10);
    const today = new Date().toISOString().slice(0, 10);
    if (/^\d{4}-\d{2}-\d{2}$/.test(expiryDate) && expiryDate < today) {
      return sendError(res, 400, "lowongan sudah ditutup (masa berlaku berakhir)");
    }
  }
  const jobTitle = String(job.title || "");

  const applications = store.loadApplications();
  const externalId = nextExternalId(applications);
  const application = {
    external_id: externalId,
    job_id: jobId,
    job_title: jobTitle,
    full_name: trimField(body.full_name),
    email: trimField(body.email),
    phone: trimField(body.phone),
    source: trimField(body.source) || "Web Karir",
    major: trimField(body.major),
    university: trimField(body.university),
    accreditation: trimField(body.accreditation),
    gpa_centi: gpa.value,
    experience_months: experienceMonths,
    address: trimField(body.address),
    headline: trimField(body.headline),
    cv_filename: trimField(body.cv_filename),
    cv_text: (typeof body.cv_text === "string" ? body.cv_text : String(body.cv_text)).slice(0, MAX_CV_CHARS),
    consent: true,
    submitted_at: new Date().toISOString(),
    psikotes: null,
  };
  applications.push(application);
  store.saveApplications(applications);
  store.saveCvFile(externalId, application.cv_text);
  if (account) {
    const owners = store.loadOwners();
    owners[externalId] = account.id;
    store.saveOwners(owners);
  }
  return sendJson(res, 201, { id: externalId, external_id: externalId, account_linked: Boolean(account) });
}

function handleDownloadCv(req, res, externalId, account) {
  if (!account) {
    return sendError(res, 401, "silakan masuk terlebih dahulu");
  }
  if (!isSafeExternalId(externalId)) return sendError(res, 404, "lamaran tidak ditemukan");
  const application = store.loadApplications().find((candidate) => candidate.external_id === externalId);
  if (!application) return sendError(res, 404, "lamaran tidak ditemukan");

  const owner = store.ownerAccountId(externalId);
  if (owner && owner !== account.id) {
    return sendError(res, 404, "lamaran tidak ditemukan");
  }
  if (!owner) {
    if (normalizeEmail(application.email) !== account.email) {
      return sendError(res, 404, "lamaran tidak ditemukan");
    }
    const owners = store.loadOwners();
    owners[externalId] = account.id;
    store.saveOwners(owners);
  }

  let content = store.readCvFile(externalId);
  if (content === null) {
    // Applications stored before CV files existed: persist + serve the
    // transcribed text rather than pretending the CV is gone.
    content = Buffer.from(application.cv_text || "", "utf8");
    store.saveCvFile(externalId, application.cv_text || "");
  }
  const downloadName = `${externalId}-cv.txt`;
  res.writeHead(200, {
    "Content-Type": "text/plain; charset=utf-8",
    "Content-Length": content.length,
    "Content-Disposition": `attachment; filename="${downloadName}"`,
  });
  return res.end(content);
}

async function handlePsikotes(req, res, externalId, account) {
  if (!account) {
    return sendError(res, 401, "silakan masuk terlebih dahulu untuk mengerjakan psikotes");
  }
  const body = await readJsonBody(req);
  const dominantBucket = trimString(body.dominant_bucket).toUpperCase();
  if (!["D", "I", "S", "C"].includes(dominantBucket)) {
    return sendError(res, 400, "dominant_bucket harus salah satu dari D, I, S, C");
  }
  if (body.aptitude_bp === undefined || body.aptitude_bp === null || body.aptitude_bp === "") {
    return sendError(res, 400, "aptitude_bp wajib diisi");
  }
  const aptitudeNum = Number(body.aptitude_bp);
  if (!Number.isFinite(aptitudeNum) || aptitudeNum < 0 || aptitudeNum > 10000) {
    return sendError(res, 400, "aptitude_bp harus angka antara 0 dan 10000");
  }
  const aptitudeBp = Math.round(aptitudeNum);

  if (!isSafeExternalId(externalId)) return sendError(res, 404, "lamaran tidak ditemukan");
  const applications = store.loadApplications();
  const application = applications.find((candidate) => candidate.external_id === externalId);
  if (!application) return sendError(res, 404, "lamaran tidak ditemukan");

  const owners = store.loadOwners();
  const owner = owners[externalId];
  if (owner && owner !== account.id) {
    // Someone else's application: behave as if it does not exist.
    return sendError(res, 404, "lamaran tidak ditemukan");
  }
  if (!owner) {
    // Harness claim rule: the first logged-in candidate to take the
    // psikotes for an unowned application becomes its owner.
    owners[externalId] = account.id;
    store.saveOwners(owners);
  }

  application.psikotes = {
    source: "web_simulation",
    dominant_bucket: dominantBucket,
    aptitude_bp: aptitudeBp,
    passed_standard: aptitudeBp >= 6000,
    external_ref: `${externalId}-psikotes`,
  };
  store.saveApplications(applications);
  return sendJson(res, 200, {
    id: externalId,
    external_id: externalId,
    psikotes: application.psikotes,
  });
}

const server = http.createServer(async (req, res) => {
  try {
    const url = new URL(req.url || "/", `http://127.0.0.1:${PORT}`);
    const pathname = url.pathname;
    const account = currentAccount(req);

    if (req.method === "GET" && pathname === "/api/health") {
      return sendJson(res, 200, { ok: true });
    }

    if (req.method === "GET" && pathname === "/api/jobs") {
      return sendJson(res, 200, store.loadJobs());
    }

    const jobMatch = /^\/api\/jobs\/([^/]+)$/.exec(pathname);
    if (req.method === "GET" && jobMatch) {
      const jobId = decodeSegment(jobMatch[1]);
      const job = jobId === null
        ? undefined
        : store.loadJobs().find((candidate) => candidate && candidate.id === jobId);
      if (!job) return sendError(res, 404, "lowongan tidak ditemukan");
      return sendJson(res, 200, job);
    }

    if (req.method === "POST" && pathname === "/api/auth/register") {
      return handleRegister(req, res, await readJsonBody(req));
    }
    if (req.method === "POST" && pathname === "/api/auth/login") {
      return handleLogin(req, res, await readJsonBody(req));
    }
    if (req.method === "POST" && pathname === "/api/auth/logout") {
      return handleLogout(req, res);
    }
    if (req.method === "GET" && pathname === "/api/auth/me") {
      if (!account) return sendError(res, 401, "silakan masuk terlebih dahulu");
      return sendJson(res, 200, { account: publicAccount(account) });
    }
    if (req.method === "GET" && pathname === "/api/me/overview") {
      if (!account) return sendError(res, 401, "silakan masuk terlebih dahulu");
      return handleOverview(req, res, account);
    }
    if (req.method === "GET" && pathname === "/api/profile") {
      if (!account) return sendError(res, 401, "silakan masuk terlebih dahulu");
      return sendJson(res, 200, { account: publicAccount(account) });
    }
    if (req.method === "PUT" && pathname === "/api/profile") {
      if (!account) return sendError(res, 401, "silakan masuk terlebih dahulu");
      return handleProfileUpdate(req, res, await readJsonBody(req), account);
    }
    if (req.method === "GET" && pathname === "/api/my-applications") {
      if (!account) return sendError(res, 401, "silakan masuk terlebih dahulu");
      return handleMyApplications(req, res, account);
    }
    if (req.method === "POST" && pathname === "/api/cv/extract") {
      return await handleCvExtract(req, res);
    }

    if (req.method === "POST" && pathname === "/api/apply") {
      const body = await readJsonBody(req);
      return handleApply(req, res, body, account);
    }

    const psikotesMatch = /^\/api\/apply\/([^/]+)\/psikotes$/.exec(pathname);
    if (req.method === "POST" && psikotesMatch) {
      return await handlePsikotes(req, res, decodeSegment(psikotesMatch[1]), account);
    }

    const cvMatch = /^\/api\/apply\/([^/]+)\/cv$/.exec(pathname);
    if (req.method === "GET" && cvMatch) {
      return handleDownloadCv(req, res, decodeSegment(cvMatch[1]), account);
    }

    if (req.method === "GET" && pathname === "/api/export") {
      const payload = {
        format: EXPORT_FORMAT,
        exported_at: new Date().toISOString(),
        applications: store.loadApplications(),
      };
      return sendJson(res, 200, payload, {
        "Content-Disposition": 'attachment; filename="hragents-web-applications.json"',
      });
    }

    if (req.method === "GET" && STATIC_FILES[pathname]) {
      const { file, contentType } = STATIC_FILES[pathname];
      const filePath = path.join(rootDir, file);
      if (!fs.existsSync(filePath)) return sendError(res, 404, "tidak ditemukan");
      const content = fs.readFileSync(filePath);
      res.writeHead(200, { "Content-Type": contentType, "Content-Length": content.length });
      return res.end(content);
    }

    // SPA fallback: client-side routes serve the same shell.
    if (req.method === "GET" && SPA_PREFIXES.some((prefix) => pathname === prefix || pathname.startsWith(prefix))) {
      const filePath = path.join(rootDir, "index.html");
      if (!fs.existsSync(filePath)) return sendError(res, 404, "tidak ditemukan");
      const content = fs.readFileSync(filePath);
      res.writeHead(200, { "Content-Type": "text/html; charset=utf-8", "Content-Length": content.length });
      return res.end(content);
    }

    return sendError(res, 404, "tidak ditemukan");
  } catch (err) {
    const statusCode = err && Number.isInteger(err.statusCode) ? err.statusCode : 500;
    if (statusCode >= 500) console.error(err);
    if (!res.headersSent) {
      return sendError(res, statusCode, statusCode >= 500 ? "kesalahan internal server" : err.message || "kesalahan permintaan");
    }
    return res.end();
  }
});

store.ensureDataDir();
server.listen(PORT, "127.0.0.1", () => {
  console.log(`career-web listening on http://127.0.0.1:${PORT} (data dir: ${DATA_DIR})`);
});

for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => {
    server.close(() => process.exit(0));
    setTimeout(() => process.exit(0), 2000).unref();
  });
}
