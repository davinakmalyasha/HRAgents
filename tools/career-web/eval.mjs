// eval.mjs — end-to-end smoke test for the career-web harness.
// Starts the server on a random port with a temp data dir, asserts the
// jobs -> apply -> psikotes -> export flow, then cleans up.
// Prints PASS/FAIL per assertion and exits non-zero on any failure.
import { spawn } from "node:child_process";
import fs from "node:fs";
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

  try {
    const healthy = await waitForHealth(child);
    check("health endpoint responds {ok:true}", healthy, serverOutput.trim());
    if (!healthy) return;

    // 1) Jobs list has the 2 seed jobs.
    const jobsResponse = await fetch(`${BASE}/api/jobs`);
    const jobs = jobsResponse.ok ? await jobsResponse.json() : [];
    check("GET /api/jobs returns 200 with 2 seed jobs",
      jobsResponse.ok && Array.isArray(jobs) && jobs.length === 2,
      `status=${jobsResponse.status}`);
    const job001 = Array.isArray(jobs) ? jobs.find((job) => job.id === "job-seed-001") : undefined;
    const job002 = Array.isArray(jobs) ? jobs.find((job) => job.id === "job-seed-002") : undefined;
    check("job-seed-001 is Software Engineer", Boolean(job001) && job001.title === "Software Engineer");
    check("job-seed-002 is HR Officer", Boolean(job002) && job002.title === "HR Officer");

    // 2) POST one application built from seed CV-01.
    const seedExport = JSON.parse(
      fs.readFileSync(path.join(rootDir, "seed", "seed-applications.json"), "utf8"),
    );
    const candidate01 = seedExport.applications[0];
    check("seed candidate 01 uses CV-01.txt", candidate01.cv_filename === "CV-01.txt", candidate01.cv_filename);
    const cv01Text = fs.readFileSync(path.join(rootDir, "seed", "cvs", "CV-01.txt"), "utf8");
    check("CV-01.txt content matches seed application cv_text", cv01Text === candidate01.cv_text);

    const applyPayload = {
      job_id: candidate01.job_id,
      job_title: candidate01.job_title,
      full_name: candidate01.full_name,
      email: candidate01.email,
      phone: candidate01.phone,
      source: candidate01.source,
      major: candidate01.major,
      university: candidate01.university,
      accreditation: candidate01.accreditation,
      gpa: candidate01.gpa_centi / 100,
      experience_months: candidate01.experience_months,
      address: candidate01.address,
      headline: candidate01.headline,
      cv_filename: candidate01.cv_filename,
      cv_text: cv01Text,
      consent: true,
    };
    const applyResponse = await fetch(`${BASE}/api/apply`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(applyPayload),
    });
    const applyResult = await applyResponse.json().catch(() => ({}));
    const externalId = applyResult.external_id || "";
    check("POST /api/apply returns 201 with an id",
      applyResponse.ok && Boolean(applyResult.id) && Boolean(externalId),
      `status=${applyResponse.status} body=${JSON.stringify(applyResult)}`);
    check("assigned external_id looks like WEB-0001", /^WEB-\d{4,}$/.test(externalId), externalId);

    // 3) POST psikotes for that application.
    const psikotesResponse = await fetch(`${BASE}/api/apply/${encodeURIComponent(externalId)}/psikotes`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ dominant_bucket: "D", aptitude_bp: 8000, passed_standard: true }),
    });
    const psikotesResult = await psikotesResponse.json().catch(() => ({}));
    check("POST psikotes returns 200", psikotesResponse.ok, `status=${psikotesResponse.status}`);
    check("stored psikotes has web_simulation source and external_ref",
      Boolean(psikotesResult.psikotes)
      && psikotesResult.psikotes.source === "web_simulation"
      && psikotesResult.psikotes.external_ref === `${externalId}-psikotes`,
      JSON.stringify(psikotesResult.psikotes || {}));
    check("stored psikotes passed_standard is true for 8000 bp",
      Boolean(psikotesResult.psikotes) && psikotesResult.psikotes.passed_standard === true);

    // 4) Export contains the application with its psikotes.
    const exportResponse = await fetch(`${BASE}/api/export`);
    const exportBody = exportResponse.ok ? await exportResponse.json() : {};
    check("GET /api/export returns the hragents-web-applications/1 format",
      exportResponse.ok && exportBody.format === "hragents-web-applications/1",
      `status=${exportResponse.status}`);
    const exported = Array.isArray(exportBody.applications)
      ? exportBody.applications.find((app) => app.external_id === externalId)
      : undefined;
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
