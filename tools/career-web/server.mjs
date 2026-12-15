// career-web test harness server — localhost only, Node >=18 stdlib only.
// NOT production: no auth, no TLS, JSON-file storage in the data directory.
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const PORT = Number.parseInt(process.env.CAREER_WEB_PORT || "18741", 10);
const DATA_DIR = process.env.CAREER_WEB_DATA
  ? path.resolve(process.env.CAREER_WEB_DATA)
  : path.join(rootDir, "data");
const APPLICATIONS_FILE = path.join(DATA_DIR, "applications.json");
const DATA_JOBS_FILE = path.join(DATA_DIR, "jobs.json");
const SEED_JOBS_FILE = path.join(rootDir, "seed", "jobs.json");
const MAX_BODY_BYTES = 2 * 1024 * 1024;
const EXPORT_FORMAT = "hragents-web-applications/1";

function ensureDataDir() {
  fs.mkdirSync(DATA_DIR, { recursive: true });
}

function loadApplications() {
  ensureDataDir();
  if (!fs.existsSync(APPLICATIONS_FILE)) return [];
  try {
    const parsed = JSON.parse(fs.readFileSync(APPLICATIONS_FILE, "utf8"));
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function saveApplications(applications) {
  ensureDataDir();
  const tmpFile = `${APPLICATIONS_FILE}.tmp`;
  fs.writeFileSync(tmpFile, `${JSON.stringify(applications, null, 2)}\n`, "utf8");
  fs.renameSync(tmpFile, APPLICATIONS_FILE);
}

function loadJobs() {
  for (const candidate of [DATA_JOBS_FILE, SEED_JOBS_FILE]) {
    if (fs.existsSync(candidate)) {
      try {
        const parsed = JSON.parse(fs.readFileSync(candidate, "utf8"));
        if (Array.isArray(parsed)) return parsed;
      } catch {
        // Fall through to the next candidate / empty list.
      }
    }
  }
  return [];
}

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

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let tooLarge = false;
    req.on("data", (chunk) => {
      if (tooLarge) return; // Drain and discard so the 413 response can be sent cleanly.
      total += chunk.length;
      if (total > MAX_BODY_BYTES) {
        tooLarge = true;
        chunks.length = 0;
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => {
      if (tooLarge) {
        const err = new Error("request body exceeds 2MB limit");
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
          const err = new Error("request body must be a JSON object");
          err.statusCode = 400;
          reject(err);
          return;
        }
        resolve(parsed);
      } catch {
        const err = new Error("request body is not valid JSON");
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
      return { ok: false, error: "gpa_centi must be a number between 0 and 400" };
    }
    return { ok: true, value: Math.round(num) };
  }
  if (body.gpa !== undefined && body.gpa !== null && body.gpa !== "") {
    const num = Number(body.gpa);
    if (!Number.isFinite(num) || num < 0 || num > 4) {
      return { ok: false, error: "gpa must be a number between 0 and 4.0" };
    }
    return { ok: true, value: Math.round(num * 100) };
  }
  return { ok: true, value: null };
}

const STATIC_FILES = {
  "/": { file: "index.html", contentType: "text/html; charset=utf-8" },
  "/index.html": { file: "index.html", contentType: "text/html; charset=utf-8" },
  "/app.js": { file: "app.js", contentType: "text/javascript; charset=utf-8" },
  "/styles.css": { file: "styles.css", contentType: "text/css; charset=utf-8" },
};

function handleApply(req, res, body) {
  if (!isNonEmptyString(body.full_name)) return sendError(res, 400, "full_name is required");
  if (!isNonEmptyString(body.email)) return sendError(res, 400, "email is required");
  if (!isNonEmptyString(body.job_id)) return sendError(res, 400, "job_id is required");
  if (!isNonEmptyString(body.cv_text)) return sendError(res, 400, "cv_text is required");
  if (body.consent !== true) return sendError(res, 400, "consent must be true");

  const gpa = normalizeGpaCenti(body);
  if (!gpa.ok) return sendError(res, 400, gpa.error);

  let experienceMonths = 0;
  if (body.experience_months !== undefined && body.experience_months !== null && body.experience_months !== "") {
    const num = Number(body.experience_months);
    if (!Number.isFinite(num) || num < 0) {
      return sendError(res, 400, "experience_months must be a non-negative number");
    }
    experienceMonths = Math.trunc(num);
  }

  const jobId = trimString(body.job_id);
  const jobs = loadJobs();
  const job = jobs.find((candidate) => candidate && candidate.id === jobId);
  if (!job) return sendError(res, 400, "job_id is unknown");
  const jobTitle = String(job.title || "");

  const applications = loadApplications();
  const externalId = nextExternalId(applications);
  const application = {
    external_id: externalId,
    job_id: jobId,
    job_title: jobTitle,
    full_name: trimString(body.full_name),
    email: trimString(body.email),
    phone: trimString(body.phone),
    source: trimString(body.source) || "Web Karir",
    major: trimString(body.major),
    university: trimString(body.university),
    accreditation: trimString(body.accreditation),
    gpa_centi: gpa.value,
    experience_months: experienceMonths,
    address: trimString(body.address),
    headline: trimString(body.headline),
    cv_filename: trimString(body.cv_filename),
    cv_text: typeof body.cv_text === "string" ? body.cv_text : String(body.cv_text),
    consent: true,
    submitted_at: new Date().toISOString(),
    psikotes: null,
  };
  applications.push(application);
  saveApplications(applications);
  return sendJson(res, 201, { id: externalId, external_id: externalId });
}

async function handlePsikotes(req, res, externalId) {
  const body = await readJsonBody(req);
  const dominantBucket = trimString(body.dominant_bucket).toUpperCase();
  if (!["D", "I", "S", "C"].includes(dominantBucket)) {
    return sendError(res, 400, "dominant_bucket must be one of D, I, S, C");
  }
  if (body.aptitude_bp === undefined || body.aptitude_bp === null || body.aptitude_bp === "") {
    return sendError(res, 400, "aptitude_bp is required");
  }
  const aptitudeNum = Number(body.aptitude_bp);
  if (!Number.isFinite(aptitudeNum) || aptitudeNum < 0 || aptitudeNum > 10000) {
    return sendError(res, 400, "aptitude_bp must be a number between 0 and 10000");
  }
  const aptitudeBp = Math.round(aptitudeNum);

  const applications = loadApplications();
  const application = applications.find((candidate) => candidate.external_id === externalId);
  if (!application) return sendError(res, 404, "application not found");

  application.psikotes = {
    source: "web_simulation",
    dominant_bucket: dominantBucket,
    aptitude_bp: aptitudeBp,
    passed_standard: aptitudeBp >= 6000,
    external_ref: `${externalId}-psikotes`,
  };
  saveApplications(applications);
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

    if (req.method === "GET" && pathname === "/api/health") {
      return sendJson(res, 200, { ok: true });
    }

    if (req.method === "GET" && pathname === "/api/jobs") {
      return sendJson(res, 200, loadJobs());
    }

    if (req.method === "POST" && pathname === "/api/apply") {
      const body = await readJsonBody(req);
      return handleApply(req, res, body);
    }

    const psikotesMatch = /^\/api\/apply\/([^/]+)\/psikotes$/.exec(pathname);
    if (req.method === "POST" && psikotesMatch) {
      return await handlePsikotes(req, res, decodeURIComponent(psikotesMatch[1]));
    }

    if (req.method === "GET" && pathname === "/api/export") {
      const payload = {
        format: EXPORT_FORMAT,
        exported_at: new Date().toISOString(),
        applications: loadApplications(),
      };
      return sendJson(res, 200, payload, {
        "Content-Disposition": 'attachment; filename="hragents-web-applications.json"',
      });
    }

    if (req.method === "GET" && STATIC_FILES[pathname]) {
      const { file, contentType } = STATIC_FILES[pathname];
      const filePath = path.join(rootDir, file);
      if (!fs.existsSync(filePath)) return sendError(res, 404, "not found");
      const content = fs.readFileSync(filePath);
      res.writeHead(200, { "Content-Type": contentType, "Content-Length": content.length });
      return res.end(content);
    }

    return sendError(res, 404, "not found");
  } catch (err) {
    const statusCode = err && Number.isInteger(err.statusCode) ? err.statusCode : 500;
    if (statusCode >= 500) console.error(err);
    if (!res.headersSent) return sendError(res, statusCode, err.message || "internal error");
    return res.end();
  }
});

ensureDataDir();
server.listen(PORT, "127.0.0.1", () => {
  console.log(`career-web listening on http://127.0.0.1:${PORT} (data dir: ${DATA_DIR})`);
});

for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => {
    server.close(() => process.exit(0));
    setTimeout(() => process.exit(0), 2000).unref();
  });
}
