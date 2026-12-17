// eval.mjs — end-to-end smoke + adversarial test for the career-web harness.
// Starts the server on a random port with a temp data dir, asserts the
// jobs -> apply -> psikotes -> export happy path plus edge cases (consent,
// missing fields, unknown job, GPA boundaries, oversized/malformed bodies,
// psikotes boundaries and second-submission semantics, jobs.json override,
// export contract), then cleans up.
// Prints PASS/FAIL per assertion and exits non-zero on any failure.
//
// Note on jobs.json: server.mjs loadJobs() reads the filesystem on EVERY
// request (per-request, not at boot), so writing <tempDataDir>/jobs.json
// mid-run must take effect without a server restart — asserted below.
import { spawn } from "node:child_process";
import fs from "node:fs";
import zlib from "node:zlib";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const PORT = 18741 + 1 + Math.floor(Math.random() * 1000);
const BASE = `http://127.0.0.1:${PORT}`;

let failures = 0;
let serverOutput = "";

function check(name, condition, detail = "") {
  if (condition) {
    console.log(`PASS ${name}`);
  } else {
    failures += 1;
    console.log(`FAIL ${name}${detail ? ` — ${detail}` : ""}`);
  }
}

async function waitForHealth(child, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) return false;
    try {
      const response = await fetch(`${BASE}/api/health`);
      if (response.ok) {
        const body = await response.json();
        return body && body.ok === true;
      }
    } catch {
      // Server not up yet; retry until the deadline.
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return false;
}

async function stopChild(child) {
  if (!child || child.exitCode !== null) return;
  child.kill("SIGTERM");
  const exited = await Promise.race([
    new Promise((resolve) => child.once("exit", () => resolve(true))),
    new Promise((resolve) => setTimeout(() => resolve(false), 3000)),
  ]);
  if (!exited) {
    child.kill("SIGKILL");
    await new Promise((resolve) => child.once("exit", resolve));
  }
}

const EXPORT_CONTRACT_FIELDS = [
  "external_id", "job_id", "job_title", "full_name", "email", "phone", "source",
  "major", "university", "accreditation", "gpa_centi", "experience_months",
  "address", "headline", "cv_filename", "cv_text", "consent", "submitted_at",
  "psikotes",
];
const PSIKOTES_CONTRACT_FIELDS = [
  "source", "dominant_bucket", "aptitude_bp", "passed_standard", "external_ref",
];

async function main() {
  const tempDataDir = fs.mkdtempSync(path.join(os.tmpdir(), "career-web-eval-"));
  const child = spawn(process.execPath, [path.join(rootDir, "server.mjs")], {
    cwd: rootDir,
    env: {
      ...process.env,
      CAREER_WEB_PORT: String(PORT),
      CAREER_WEB_DATA: tempDataDir,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (chunk) => { serverOutput += chunk.toString(); });
  child.stderr.on("data", (chunk) => { serverOutput += chunk.toString(); });

  // Ids of accepted applications, filled in as the phases below succeed.
  let externalId = ""; // CV-01 happy path
  let gpa400Id = ""; // gpa exactly 4.0
  let gpa0Id = ""; // gpa 0
  let noGpaId = ""; // no gpa at all
  let cv02Id = ""; // seed CV-02

  try {
    const healthy = await waitForHealth(child);
    check("health endpoint responds {ok:true}", healthy, serverOutput.trim());
    if (!healthy) return;

    // Request helpers (closures over BASE).
    async function postApply(payload) {
      const response = await fetch(`${BASE}/api/apply`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: typeof payload === "string" ? payload : JSON.stringify(payload),
      });
      return { response, body: await response.json().catch(() => ({})) };
    }
    let authCookie = "";
    async function postPsikotes(id, payload) {
      const headers = { "Content-Type": "application/json" };
      if (authCookie) headers.Cookie = authCookie;
      const response = await fetch(`${BASE}/api/apply/${encodeURIComponent(id)}/psikotes`, {
        method: "POST",
        headers,
        body: typeof payload === "string" ? payload : JSON.stringify(payload),
      });
      return { response, body: await response.json().catch(() => ({})) };
    }
    async function postAuth(pathname, payload) {
      const headers = { "Content-Type": "application/json" };
      if (authCookie) headers.Cookie = authCookie;
      const response = await fetch(`${BASE}${pathname}`, {
        method: "POST",
        headers,
        body: typeof payload === "string" ? payload : JSON.stringify(payload),
      });
      const body = await response.json().catch(() => ({}));
      const setCookie = response.headers.get("set-cookie") || "";
      if (setCookie && !setCookie.startsWith("cw_session=;")) {
        authCookie = setCookie.split(";")[0];
      }
      return { response, body };
    }
    async function authedFetch(pathname, options = {}) {
      const headers = { ...(options.headers || {}) };
      if (authCookie) headers.Cookie = authCookie;
      const response = await fetch(`${BASE}${pathname}`, { ...options, headers });
      return { response, body: await response.json().catch(() => ({})) };
    }
    async function getExport() {
      const response = await fetch(`${BASE}/api/export`);
      return { response, body: response.ok ? await response.json().catch(() => ({})) : {} };
    }
    async function healthOk() {
      try {
        const response = await fetch(`${BASE}/api/health`);
        const body = response.ok ? await response.json().catch(() => ({})) : {};
        return Boolean(response.ok && body && body.ok === true);
      } catch {
        return false;
      }
    }

    // 0) Health endpoint shape, asserted exactly.
    const healthResponse = await fetch(`${BASE}/api/health`);
    const healthBody = healthResponse.ok ? await healthResponse.json().catch(() => ({})) : {};
    check("GET /api/health shape is exactly {ok:true}",
      healthResponse.ok && healthBody.ok === true && Object.keys(healthBody).length === 1,
      `status=${healthResponse.status} body=${JSON.stringify(healthBody)}`);

    // 1) Jobs fallback: the temp data dir has no jobs.json yet, so the
    //    server must fall back to seed/jobs.json.
    check("setup: temp data dir initially has no jobs.json (seed fallback path)",
      !fs.existsSync(path.join(tempDataDir, "jobs.json")));
    const jobsResponse = await fetch(`${BASE}/api/jobs`);
    const jobs = jobsResponse.ok ? await jobsResponse.json() : [];
    check("GET /api/jobs returns 200 with 2 seed jobs",
      jobsResponse.ok && Array.isArray(jobs) && jobs.length === 2,
      `status=${jobsResponse.status}`);
    const job001 = Array.isArray(jobs) ? jobs.find((job) => job.id === "job-seed-001") : undefined;
    const job002 = Array.isArray(jobs) ? jobs.find((job) => job.id === "job-seed-002") : undefined;
    check("job-seed-001 is Software Engineer", Boolean(job001) && job001.title === "Software Engineer");
    check("job-seed-002 is HR Officer", Boolean(job002) && job002.title === "HR Officer");

    // Seed payloads (CV-01 happy path + CV-02 round-trip later).
    const seedExport = JSON.parse(
      fs.readFileSync(path.join(rootDir, "seed", "seed-applications.json"), "utf8"),
    );
    const candidate01 = seedExport.applications[0];
    const candidate02 = seedExport.applications[1];
    function payloadFrom(candidate, cvText, overrides = {}) {
      return {
        job_id: candidate.job_id,
        job_title: candidate.job_title,
        full_name: candidate.full_name,
        email: candidate.email,
        phone: candidate.phone,
        source: candidate.source,
        major: candidate.major,
        university: candidate.university,
        accreditation: candidate.accreditation,
        gpa: candidate.gpa_centi === null ? null : candidate.gpa_centi / 100,
        experience_months: candidate.experience_months,
        address: candidate.address,
        headline: candidate.headline,
        cv_filename: candidate.cv_filename,
        cv_text: cvText,
        consent: true,
        ...overrides,
      };
    }
    function without(payload, key) {
      const copy = { ...payload };
      delete copy[key];
      return copy;
    }

    const cv01Text = fs.readFileSync(path.join(rootDir, "seed", "cvs", "CV-01.txt"), "utf8");
    check("seed candidate 01 uses CV-01.txt", candidate01.cv_filename === "CV-01.txt", candidate01.cv_filename);
    check("CV-01.txt content matches seed application cv_text", cv01Text === candidate01.cv_text);
    const validPayload = payloadFrom(candidate01, cv01Text);

    // 2) POST one application built from seed CV-01 (happy path, kept).
    const applyResult = await postApply(validPayload);
    externalId = applyResult.body.external_id || "";
    check("POST /api/apply returns 201 with an id",
      applyResult.response.ok && Boolean(applyResult.body.id) && Boolean(externalId),
      `status=${applyResult.response.status} body=${JSON.stringify(applyResult.body)}`);
    check("assigned external_id looks like WEB-0001", /^WEB-\d{4,}$/.test(externalId), externalId);

    // 2b) Psikotes now requires a candidate session. Guests get 401;
    //     registering with the application's email claims the application.
    const guestPsikotes = await postPsikotes(externalId,
      { dominant_bucket: "D", aptitude_bp: 8000 });
    check("POST psikotes without login -> 401 (login required)",
      guestPsikotes.response.status === 401, `status=${guestPsikotes.response.status}`);

    const guestOverview = await fetch(`${BASE}/api/me/overview`);
    check("GET /api/me/overview without login -> 401",
      guestOverview.status === 401, `status=${guestOverview.status}`);

    const malformedCookie = await fetch(`${BASE}/api/auth/me`, {
      headers: { Cookie: "cw_session=%E0%A4%A" },
    });
    check("malformed session cookie value -> 401 (not 500)",
      malformedCookie.status === 401, `status=${malformedCookie.status}`);

    const shortPasswordRegister = await postAuth("/api/auth/register", {
      full_name: "Edge Kata Sandi Pendek",
      email: "edge.shortpw@example.com",
      password: "pendek",
    });
    check("POST /api/auth/register with password shorter than 8 chars -> 400",
      shortPasswordRegister.response.status === 400, `status=${shortPasswordRegister.response.status}`);

    const registerResult = await postAuth("/api/auth/register", {
      full_name: candidate01.full_name,
      email: candidate01.email,
      password: "eval-password-1",
    });
    check("POST /api/auth/register -> 201 with session cookie and account",
      registerResult.response.status === 201
      && Boolean(registerResult.body.account && registerResult.body.account.id)
      && Boolean(authCookie),
      `status=${registerResult.response.status} body=${JSON.stringify(registerResult.body)}`);

    const overviewAfterRegister = await authedFetch("/api/me/overview");
    const overview1 = overviewAfterRegister.body || {};
    check("GET /api/me/overview shape has exactly the contract fields (top level, latest_application, profile)",
      overviewAfterRegister.response.ok
      && JSON.stringify(Object.keys(overview1).sort()) === JSON.stringify([
        "applications_total", "latest_application", "profile",
        "profile_completeness_pct", "psikotes_done", "psikotes_pending",
      ])
      && Boolean(overview1.latest_application)
      && JSON.stringify(Object.keys(overview1.latest_application).sort()) === JSON.stringify([
        "external_id", "has_psikotes", "job_title", "submitted_at",
      ])
      && Boolean(overview1.profile)
      && JSON.stringify(Object.keys(overview1.profile).sort()) === JSON.stringify([
        "accreditation", "address", "email", "experience_months", "full_name",
        "gpa", "headline", "major", "phone", "university",
      ]),
      `status=${overviewAfterRegister.response.status} body=${JSON.stringify(overview1)}`);
    check("GET /api/me/overview after register -> completeness >0 and claimed application counted",
      overviewAfterRegister.response.ok
      && Number.isInteger(overview1.profile_completeness_pct)
      && overview1.profile_completeness_pct > 0
      && overview1.applications_total === 1
      && overview1.psikotes_done === 0
      && overview1.psikotes_pending === 1
      && Boolean(overview1.latest_application)
      && overview1.latest_application.external_id === externalId
      && overview1.latest_application.has_psikotes === false
      && Boolean(overview1.profile)
      && overview1.profile.full_name === candidate01.full_name
      && overview1.profile.email === candidate01.email,
      `status=${overviewAfterRegister.response.status} body=${JSON.stringify(overview1)}`);

    const dashboardResponse = await fetch(`${BASE}/dashboard`);
    const dashboardText = await dashboardResponse.text().catch(() => "");
    check("GET /dashboard serves SPA shell (200, contains data-view=\"dashboard\")",
      dashboardResponse.status === 200 && dashboardText.includes('data-view="dashboard"'),
      `status=${dashboardResponse.status}`);

    const duplicateRegister = await postAuth("/api/auth/register", {
      full_name: candidate01.full_name,
      email: candidate01.email,
      password: "eval-password-1",
    });
    check("duplicate register with same email -> 409",
      duplicateRegister.response.status === 409, `status=${duplicateRegister.response.status}`);

    const wrongLogin = await postAuth("/api/auth/login", {
      email: candidate01.email,
      password: "wrong-password",
    });
    check("login with wrong password -> 401 generic error",
      wrongLogin.response.status === 401, `status=${wrongLogin.response.status}`);

    // 3) POST psikotes for that application (happy path ceiling value, kept).
    const psikotesResult = await postPsikotes(externalId,
      { dominant_bucket: "D", aptitude_bp: 8000, passed_standard: true });
    check("POST psikotes returns 200", psikotesResult.response.ok, `status=${psikotesResult.response.status}`);
    check("stored psikotes has web_simulation source and external_ref",
      Boolean(psikotesResult.body.psikotes)
      && psikotesResult.body.psikotes.source === "web_simulation"
      && psikotesResult.body.psikotes.external_ref === `${externalId}-psikotes`,
      JSON.stringify(psikotesResult.body.psikotes || {}));
    check("stored psikotes passed_standard is true for 8000 bp",
      Boolean(psikotesResult.body.psikotes) && psikotesResult.body.psikotes.passed_standard === true);

    // 4) Adversarial /api/apply validation. Every payload here must be
    //    rejected and must NOT create an application (count asserted in
    //    the export phase: exactly the 5 accepted applications exist).
    const noConsent = await postApply(without(validPayload, "consent"));
    check("POST /api/apply without consent -> 400",
      noConsent.response.status === 400, `status=${noConsent.response.status}`);

    const consentFalse = await postApply({ ...validPayload, consent: false });
    check("POST /api/apply with consent=false -> 400",
      consentFalse.response.status === 400, `status=${consentFalse.response.status}`);

    const missingEmail = await postApply(without(validPayload, "email"));
    check("POST /api/apply missing email -> 400",
      missingEmail.response.status === 400, `status=${missingEmail.response.status}`);

    const missingCv = await postApply(without(validPayload, "cv_text"));
    check("POST /api/apply missing cv_text -> 400",
      missingCv.response.status === 400, `status=${missingCv.response.status}`);

    const unknownJob = await postApply({ ...validPayload, job_id: "job-does-not-exist" });
    check("POST /api/apply unknown job_id -> 400",
      unknownJob.response.status === 400, `status=${unknownJob.response.status}`);

    const gpaTooHigh = await postApply({ ...validPayload, gpa: 4.01 });
    check("POST /api/apply gpa > 4.0 (4.01) -> 400",
      gpaTooHigh.response.status === 400, `status=${gpaTooHigh.response.status}`);

    const gpaCentiTooHigh = await postApply(
      without({ ...validPayload, gpa_centi: 401 }, "gpa"));
    check("POST /api/apply gpa_centi 401 (>400) -> 400",
      gpaCentiTooHigh.response.status === 400, `status=${gpaCentiTooHigh.response.status}`);

    // Hostile bodies: malformed JSON, oversized, and valid JSON of the
    // wrong shape. None may crash or hang the server.
    const malformed = await postApply("{not-valid-json");
    check("POST /api/apply malformed JSON body -> 400 (not crash/hang)",
      malformed.response.status === 400, `status=${malformed.response.status}`);

    const oversized = await postApply({
      ...validPayload,
      cv_text: "x".repeat(2 * 1024 * 1024 + 1024),
    });
    check("POST /api/apply body over 2MB -> 413",
      oversized.response.status === 413, `status=${oversized.response.status}`);

    const nullBody = await postApply("null");
    check("POST /api/apply JSON null body -> 400 (not 500)",
      nullBody.response.status === 400, `status=${nullBody.response.status}`);

    const nullPsikotes = await postPsikotes(externalId, "null");
    check("POST psikotes JSON null body -> 400 (not 500, existing result untouched)",
      nullPsikotes.response.status === 400, `status=${nullPsikotes.response.status}`);

    check("server still healthy after malformed/oversized/null bodies (no crash/hang)",
      await healthOk());

    // 5) GPA boundary successes.
    const gpa4 = await postApply({
      ...validPayload, gpa: 4.0,
      full_name: "Edge Batas Empat", email: "edge.gpa400@example.com",
    });
    gpa400Id = gpa4.body.external_id || "";
    check("POST /api/apply gpa exactly 4.0 -> accepted (201)",
      gpa4.response.status === 201 && Boolean(gpa400Id), `status=${gpa4.response.status}`);

    const gpa0 = await postApply({
      ...validPayload, gpa: 0,
      full_name: "Edge Nol IPK", email: "edge.gpa0@example.com",
    });
    gpa0Id = gpa0.body.external_id || "";
    check("POST /api/apply gpa 0 -> accepted (201)",
      gpa0.response.status === 201 && Boolean(gpa0Id), `status=${gpa0.response.status}`);

    const noGpa = await postApply(without({
      ...validPayload,
      full_name: "Edge Tanpa IPK", email: "edge.nogpa@example.com",
    }, "gpa"));
    noGpaId = noGpa.body.external_id || "";
    check("POST /api/apply without gpa -> accepted (201, gpa_centi null expected in export)",
      noGpa.response.status === 201 && Boolean(noGpaId), `status=${noGpa.response.status}`);

    // 6) Seed CV-02 application (round-trip asserted in the export phase).
    const cv02Text = fs.readFileSync(path.join(rootDir, "seed", "cvs", "CV-02.txt"), "utf8");
    check("seed candidate 02 uses CV-02.txt", candidate02.cv_filename === "CV-02.txt", candidate02.cv_filename);
    check("CV-02.txt content matches seed application cv_text", cv02Text === candidate02.cv_text);
    const cv02Apply = await postApply(payloadFrom(candidate02, cv02Text));
    cv02Id = cv02Apply.body.external_id || "";
    check("POST /api/apply from seed CV-02 returns 201 with an id",
      cv02Apply.response.status === 201 && Boolean(cv02Id), `status=${cv02Apply.response.status}`);

    // 7) Psikotes edges: unknown id, the 6000 boundary on two applications,
    //    and the second-submission semantics on the CV-02 application.
    const unknownPsikotes = await postPsikotes("WEB-9999",
      { dominant_bucket: "D", aptitude_bp: 6000 });
    check("POST psikotes for unknown external_id -> 404",
      unknownPsikotes.response.status === 404, `status=${unknownPsikotes.response.status}`);

    const boundary6000 = await postPsikotes(gpa400Id,
      { dominant_bucket: "S", aptitude_bp: 6000 });
    check("psikotes aptitude_bp 6000 (boundary) -> passed_standard true in response",
      boundary6000.response.status === 200
      && Boolean(boundary6000.body.psikotes)
      && boundary6000.body.psikotes.aptitude_bp === 6000
      && boundary6000.body.psikotes.passed_standard === true,
      `status=${boundary6000.response.status} body=${JSON.stringify(boundary6000.body.psikotes || {})}`);

    const boundary5999 = await postPsikotes(gpa0Id,
      { dominant_bucket: "C", aptitude_bp: 5999 });
    check("psikotes aptitude_bp 5999 (just below boundary) -> passed_standard false in response",
      boundary5999.response.status === 200
      && Boolean(boundary5999.body.psikotes)
      && boundary5999.body.psikotes.aptitude_bp === 5999
      && boundary5999.body.psikotes.passed_standard === false,
      `status=${boundary5999.response.status} body=${JSON.stringify(boundary5999.body.psikotes || {})}`);

    // Second submission for the SAME application: current server semantics
    // are overwrite (last submission wins, no 409 / keep-first guard).
    // Pin that here; see README "Endpoint" note.
    const firstCv02Psikotes = await postPsikotes(cv02Id,
      { dominant_bucket: "D", aptitude_bp: 8000 });
    check("first psikotes submission for CV-02 application -> 200 (8000bp, passed)",
      firstCv02Psikotes.response.status === 200
      && Boolean(firstCv02Psikotes.body.psikotes)
      && firstCv02Psikotes.body.psikotes.dominant_bucket === "D"
      && firstCv02Psikotes.body.psikotes.aptitude_bp === 8000
      && firstCv02Psikotes.body.psikotes.passed_standard === true,
      `status=${firstCv02Psikotes.response.status}`);

    const secondCv02Psikotes = await postPsikotes(cv02Id,
      { dominant_bucket: "I", aptitude_bp: 4500 });
    check("second psikotes submission for same application overwrites first in response (last wins)",
      secondCv02Psikotes.response.status === 200
      && Boolean(secondCv02Psikotes.body.psikotes)
      && secondCv02Psikotes.body.psikotes.dominant_bucket === "I"
      && secondCv02Psikotes.body.psikotes.aptitude_bp === 4500
      && secondCv02Psikotes.body.psikotes.passed_standard === false
      && secondCv02Psikotes.body.psikotes.external_ref === `${cv02Id}-psikotes`,
      `status=${secondCv02Psikotes.response.status} body=${JSON.stringify(secondCv02Psikotes.body.psikotes || {})}`);

    // 8) Export: format, contract shape, and every stored value.
    const { response: exportResponse, body: exportBody } = await getExport();
    check("GET /api/export returns the hragents-web-applications/1 format",
      exportResponse.ok && exportBody.format === "hragents-web-applications/1",
      `status=${exportResponse.status}`);
    check("export format field equals \"hragents-web-applications/1\"",
      exportBody.format === "hragents-web-applications/1", String(exportBody.format));
    const exportedApps = Array.isArray(exportBody.applications) ? exportBody.applications : [];
    const byId = (id) => exportedApps.find((app) => app.external_id === id);
    const exported = byId(externalId);
    check("export applications is an array with exactly the 5 accepted applications (rejected attempts created none)",
      Array.isArray(exportBody.applications) && exportedApps.length === 5,
      `count=${exportedApps.length} ids=${exportedApps.map((app) => app.external_id).join(",")}`);
    check("export contains the submitted application", Boolean(exported));
    check("exported application has psikotes stored",
      Boolean(exported && exported.psikotes && exported.psikotes.aptitude_bp === 8000
        && exported.psikotes.passed_standard === true
        && exported.psikotes.dominant_bucket === "D"),
      exported ? JSON.stringify(exported.psikotes) : "not found");
    check("exported application gpa converted 3.75 -> 375 centi",
      Boolean(exported) && exported.gpa_centi === 375,
      exported ? String(exported.gpa_centi) : "not found");
    check("exported application consent is true",
      Boolean(exported) && exported.consent === true);
    check("exported application cv_text matches CV-01.txt",
      Boolean(exported) && exported.cv_text === cv01Text);
    check("exported CV-02 application cv_text matches CV-02.txt",
      Boolean(byId(cv02Id)) && byId(cv02Id).cv_text === cv02Text);
    check("every exported application has consent===true",
      exportedApps.length > 0 && exportedApps.every((app) => app.consent === true));
    check("every exported application gpa_centi is an integer or null",
      exportedApps.length > 0
      && exportedApps.every((app) => app.gpa_centi === null || Number.isInteger(app.gpa_centi)));
    check("every exported application carries all desktop contract fields",
      exportedApps.length > 0
      && exportedApps.every((app) => EXPORT_CONTRACT_FIELDS.every(
        (field) => Object.prototype.hasOwnProperty.call(app, field))));
    check("every non-null exported psikotes carries contract fields and passed_standard consistent with aptitude_bp >= 6000",
      exportedApps.some((app) => app.psikotes !== null && app.psikotes !== undefined)
      && exportedApps.filter((app) => app.psikotes !== null && app.psikotes !== undefined).every(
        (app) => PSIKOTES_CONTRACT_FIELDS.every(
          (field) => Object.prototype.hasOwnProperty.call(app.psikotes, field))
        && app.psikotes.source === "web_simulation"
        && Number.isInteger(app.psikotes.aptitude_bp)
        && typeof app.psikotes.passed_standard === "boolean"
        && app.psikotes.passed_standard === (app.psikotes.aptitude_bp >= 6000)
        && app.psikotes.external_ref === `${app.external_id}-psikotes`));

    // Per-application GPA expectations (integer centi, or null when absent).
    for (const [id, expected] of [
      [externalId, 375], [gpa400Id, 400], [gpa0Id, 0], [noGpaId, null], [cv02Id, 350],
    ]) {
      check(`exported gpa_centi for ${id} is ${expected}`,
        Boolean(byId(id)) && byId(id).gpa_centi === expected,
        byId(id) ? String(byId(id).gpa_centi) : "not found");
    }

    // Stored boundary values and second-submission outcome, via export.
    const gpa400Exported = byId(gpa400Id);
    check("exported psikotes for 6000bp application: aptitude_bp 6000, passed_standard true",
      Boolean(gpa400Exported && gpa400Exported.psikotes)
      && gpa400Exported.psikotes.aptitude_bp === 6000
      && gpa400Exported.psikotes.passed_standard === true,
      gpa400Exported ? JSON.stringify(gpa400Exported.psikotes) : "not found");
    const gpa0Exported = byId(gpa0Id);
    check("exported psikotes for 5999bp application: aptitude_bp 5999, passed_standard false",
      Boolean(gpa0Exported && gpa0Exported.psikotes)
      && gpa0Exported.psikotes.aptitude_bp === 5999
      && gpa0Exported.psikotes.passed_standard === false,
      gpa0Exported ? JSON.stringify(gpa0Exported.psikotes) : "not found");
    const cv02Exported = byId(cv02Id);
    check("exported psikotes for CV-02 application is the SECOND submission (overwrite semantics)",
      Boolean(cv02Exported && cv02Exported.psikotes)
      && cv02Exported.psikotes.dominant_bucket === "I"
      && cv02Exported.psikotes.aptitude_bp === 4500
      && cv02Exported.psikotes.passed_standard === false,
      cv02Exported ? JSON.stringify(cv02Exported.psikotes) : "not found");
    check("exported application without psikotes has psikotes null",
      Boolean(byId(noGpaId)) && byId(noGpaId).psikotes === null);

    // 8b) Account surfaces: my-applications (claimed by email), profile
    //     round-trip, and CV transcription reused for profile auto-fill.
    const mineResult = await authedFetch("/api/my-applications");
    const mineIds = (mineResult.body.applications || []).map((app) => app.external_id);
    check("GET /api/my-applications lists the claimed CV-01 application",
      mineResult.response.ok && mineIds.includes(externalId),
      `status=${mineResult.response.status} ids=${mineIds.join(",")}`);

    const profilePut = await authedFetch("/api/profile", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        full_name: candidate01.full_name,
        email: candidate01.email,
        phone: candidate01.phone,
        major: candidate01.major,
        university: candidate01.university,
        accreditation: candidate01.accreditation,
        gpa: candidate01.gpa_centi === null ? null : candidate01.gpa_centi / 100,
        experience_months: candidate01.experience_months,
        address: candidate01.address,
        headline: "Headline dari profil eval",
      }),
    });
    check("PUT /api/profile round-trips headline",
      profilePut.response.ok
      && profilePut.body.account
      && profilePut.body.account.profile.headline === "Headline dari profil eval",
      `status=${profilePut.response.status} body=${JSON.stringify(profilePut.body)}`);

    const badEmailPut = await authedFetch("/api/profile", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ email: "" }),
    });
    check("PUT /api/profile with empty email -> 400 (stored account email preserved)",
      badEmailPut.response.status === 400, `status=${badEmailPut.response.status}`);

    const overviewFull = await authedFetch("/api/me/overview");
    const overview2 = overviewFull.body || {};
    check("GET /api/me/overview after full profile PUT -> completeness 100 and counts owned applications",
      overviewFull.response.ok
      && overview2.profile_completeness_pct === 100
      && overview2.applications_total === 4
      && overview2.psikotes_done === 4
      && overview2.psikotes_pending === 0
      && Boolean(overview2.latest_application)
      && overview2.latest_application.external_id === cv02Id
      && overview2.latest_application.has_psikotes === true
      && Boolean(overview2.profile)
      && overview2.profile.headline === "Headline dari profil eval"
      && overview2.profile.email === candidate01.email
      && overview2.profile.gpa === candidate01.gpa_centi / 100
      && overview2.profile.accreditation === candidate01.accreditation
      && overview2.profile.experience_months === candidate01.experience_months,
      `status=${overviewFull.response.status} body=${JSON.stringify(overview2)}`);

    const guestProfile = await fetch(`${BASE}/api/profile`);
    check("GET /api/profile without login -> 401",
      guestProfile.status === 401, `status=${guestProfile.status}`);

    const cvExtract = await authedFetch("/api/cv/extract", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ filename: "CV-01.txt", cv_text: cv01Text }),
    });
    const extracted = cvExtract.body.fields || {};
    check("POST /api/cv/extract transcribes CV-01 identity + study fields",
      cvExtract.response.ok
      && extracted.full_name === candidate01.full_name
      && extracted.email === candidate01.email
      && extracted.major === candidate01.major
      && extracted.university === candidate01.university,
      `status=${cvExtract.response.status} fields=${JSON.stringify(extracted)}`);
    check("POST /api/cv/extract transcribes GPA 3.75, accreditation Unggul, 36 months",
      extracted.gpa === 3.75
      && extracted.accreditation === "Unggul"
      && extracted.experience_months === 36,
      JSON.stringify(extracted));

    const cvBadType = await authedFetch("/api/cv/extract", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ filename: "foto.png", cv_text: "bukan cv" }),
    });
    check("POST /api/cv/extract unsupported extension -> 400",
      cvBadType.response.status === 400, `status=${cvBadType.response.status}`);

    const cvEmptyPdf = await authedFetch("/api/cv/extract", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        filename: "kosong.pdf",
        cv_base64: Buffer.from("%PDF-1.4 kosong", "utf8").toString("base64"),
      }),
    });
    check("POST /api/cv/extract unreadable PDF -> 422 (not crash)",
      cvEmptyPdf.response.status === 422, `status=${cvEmptyPdf.response.status}`);

    const bombPayload = `BT (${"x".repeat(9 * 1024 * 1024)}) Tj ET`;
    const bombStream = zlib.deflateSync(Buffer.from(bombPayload, "utf8"));
    const bombPdf = Buffer.concat([
      Buffer.from("%PDF-1.4\n1 0 obj\n<< /Length 1 >>\nstream\n", "utf8"),
      bombStream,
      Buffer.from("\nendstream\nendobj\n", "utf8"),
    ]);
    const bombExtract = await authedFetch("/api/cv/extract", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ filename: "bom.pdf", cv_base64: bombPdf.toString("base64") }),
    });
    check("POST /api/cv/extract PDF stream inflating past the 8MB cap -> 422 (bounded inflate, stream skipped)",
      bombExtract.response.status === 422 && (await healthOk()),
      `status=${bombExtract.response.status}`);

    const oversizedCvApply = await postApply({
      ...validPayload,
      cv_text: "x".repeat(250_000),
    });
    const oversizedCvId = oversizedCvApply.body.external_id || "";
    check("POST /api/apply with cv_text over 200000 chars -> accepted (201, server-side truncation)",
      oversizedCvApply.response.status === 201 && Boolean(oversizedCvId),
      `status=${oversizedCvApply.response.status}`);

    const { body: truncExportBody } = await getExport();
    const truncApps = Array.isArray(truncExportBody.applications) ? truncExportBody.applications : [];
    const truncApp = truncApps.find((app) => app.external_id === oversizedCvId);
    check("exported oversized cv_text is capped at 200000 chars",
      Boolean(truncApp) && truncApp.cv_text.length <= 200_000 && truncApp.cv_text.length === 200_000,
      truncApp ? `len=${truncApp.cv_text.length}` : "not found");

    const logoutResult = await postAuth("/api/auth/logout", {});
    const meAfterLogout = await fetch(`${BASE}/api/auth/me`, { headers: { Cookie: authCookie } });
    authCookie = "";
    check("logout clears the session (me -> 401 afterwards)",
      logoutResult.response.ok && meAfterLogout.status === 401,
      `logout=${logoutResult.response.status} me=${meAfterLogout.status}`);

    const relogin = await postAuth("/api/auth/login", {
      email: candidate01.email,
      password: "eval-password-1",
    });
    check("login again with same credentials -> 200",
      relogin.response.status === 200 && Boolean(relogin.body.account),
      `status=${relogin.response.status}`);

    const cookieBeforeRotation = authCookie;
    const rotationLogin = await postAuth("/api/auth/login", {
      email: candidate01.email,
      password: "eval-password-1",
    });
    const previousTokenMe = await fetch(`${BASE}/api/auth/me`, {
      headers: { Cookie: cookieBeforeRotation },
    });
    check("login rotates the session token and invalidates the previously presented token (fixation-safe)",
      rotationLogin.response.status === 200
      && Boolean(cookieBeforeRotation)
      && authCookie !== cookieBeforeRotation
      && previousTokenMe.status === 401,
      `status=${rotationLogin.response.status} previous=${previousTokenMe.status}`);

    const cvFileOnDisk = path.join(tempDataDir, "cvs", `${externalId}-cv.txt`);
    check("submitted CV is saved as a file under data/cvs for selection use",
      fs.existsSync(cvFileOnDisk)
      && fs.readFileSync(cvFileOnDisk, "utf8") === cv01Text,
      cvFileOnDisk);

    const guestCvDownload = await fetch(`${BASE}/api/apply/${encodeURIComponent(externalId)}/cv`);
    check("GET saved CV without login -> 401",
      guestCvDownload.status === 401, `status=${guestCvDownload.status}`);

    const ownerCvDownload = await fetch(`${BASE}/api/apply/${encodeURIComponent(externalId)}/cv`, {
      headers: { Cookie: authCookie },
    });
    const ownerCvText = await ownerCvDownload.text();
    check("owner downloads own saved CV (200, content matches submission)",
      ownerCvDownload.status === 200 && ownerCvText === cv01Text,
      `status=${ownerCvDownload.status} bytes=${ownerCvText.length}`);

    const traversalCvDownload = await fetch(
      `${BASE}/api/apply/${encodeURIComponent("../../etc/passwd")}/cv`,
      { headers: { Cookie: authCookie } },
    );
    check("GET saved CV with traversal external_id -> 404 (no path traversal)",
      traversalCvDownload.status === 404, `status=${traversalCvDownload.status}`);

    // 9) data/jobs.json present: server reads jobs per request, so writing
    //    the override mid-run (no restart) must change /api/jobs — and
    //    job validation must follow the new list too.
    const customJob = {
      id: "job-custom-001",
      title: "Custom Role From Data Dir",
      org_unit: "Operasional",
      location: "Surabaya",
      employment_type: "full_time",
      description: "Lowongan kustom yang hanya ada di data/jobs.json direktori data sementara eval.",
      fad: {
        min_gpa_centi: 300,
        required_majors: ["Informatika"],
        min_experience_months: 0,
        min_accreditation: "B",
      },
    };
    fs.writeFileSync(
      path.join(tempDataDir, "jobs.json"),
      `${JSON.stringify([customJob], null, 2)}\n`, "utf8");
    const customJobsResponse = await fetch(`${BASE}/api/jobs`);
    const customJobs = customJobsResponse.ok ? await customJobsResponse.json().catch(() => []) : [];
    check("GET /api/jobs uses data/jobs.json when present (per-request read, no server restart)",
      customJobsResponse.ok
      && Array.isArray(customJobs)
      && customJobs.length === 1
      && customJobs[0].id === "job-custom-001"
      && customJobs[0].title === "Custom Role From Data Dir",
      `status=${customJobsResponse.status} body=${JSON.stringify(customJobs)}`);

    const customApply = await postApply({
      ...validPayload,
      job_id: "job-custom-001",
      job_title: "Bogus Title From Body",
      full_name: "Edge Custom Job", email: "edge.custom@example.com",
    });
    const customId = customApply.body.external_id || "";
    check("POST /api/apply with job_id from data/jobs.json -> accepted (201)",
      customApply.response.status === 201 && Boolean(customId), `status=${customApply.response.status}`);

    const seedNowUnknown = await postApply(validPayload);
    check("after data/jobs.json override, former seed job_id is unknown -> 400",
      seedNowUnknown.response.status === 400, `status=${seedNowUnknown.response.status}`);

    const expiredJob = { ...customJob, id: "job-expired-001", title: "Expired Role", expires_on: "2000-01-01" };
    fs.writeFileSync(
      path.join(tempDataDir, "jobs.json"),
      `${JSON.stringify([expiredJob], null, 2)}\n`, "utf8");
    const expiredApply = await postApply({ ...validPayload, job_id: "job-expired-001" });
    check("POST /api/apply to expired job -> 400 (server-side expiry enforcement)",
      expiredApply.response.status === 400, `status=${expiredApply.response.status}`);

    const { body: finalExportBody } = await getExport();
    const finalApps = Array.isArray(finalExportBody.applications) ? finalExportBody.applications : [];
    const customExported = finalApps.find((app) => app.external_id === customId);
    check("exported custom-job application job_id/job_title come from data/jobs.json (not the body)",
      Boolean(customExported)
      && customExported.job_id === "job-custom-001"
      && customExported.job_title === "Custom Role From Data Dir",
      customExported ? `${customExported.job_id} / ${customExported.job_title}` : "not found");
  } catch (err) {
    failures += 1;
    console.log(`FAIL unexpected eval error — ${err && err.stack ? err.stack : err}`);
  } finally {
    await stopChild(child);
    try {
      fs.rmSync(tempDataDir, { recursive: true, force: true });
    } catch {
      // Best-effort temp cleanup; the OS temp dir is reclaimed eventually.
    }
  }

  if (failures > 0) {
    console.log(`\nEVAL FAIL (${failures} assertion(s) failed)`);
    if (serverOutput.trim()) console.log(`Server output:\n${serverOutput.trim()}`);
    process.exit(1);
  }
  console.log("\nEVAL PASS (all assertions passed)");
}

main();
