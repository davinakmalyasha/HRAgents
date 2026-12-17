// live-export.mjs — boot the real career-web server on a free port with a
// temp data dir, register a synthetic candidate, apply with the seed
// CV-01 submission, submit a passing psikotes, then save GET /api/export
// to a file for the HRAgents app import test. Prints only
// {path, external_id, applications} (no candidate PII), kills the server,
// and removes the temp data dir. Zero deps (Node stdlib only).
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.dirname(fileURLToPath(import.meta.url));

function getFreePort() {
  return new Promise((resolve, reject) => {
    const probe = net.createServer();
    probe.once("error", reject);
    probe.listen(0, "127.0.0.1", () => {
      const address = probe.address();
      const port = address && typeof address === "object" ? address.port : null;
      probe.close(() => (port ? resolve(port) : reject(new Error("could not allocate a free port"))));
    });
  });
}

async function waitForHealth(child, base, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) return false;
    try {
      const response = await fetch(`${base}/api/health`);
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
  const outputPath = process.argv[2]
    ? path.resolve(process.argv[2])
    : path.join(os.tmpdir(), "hragents-live-export.json");

  const seedExport = JSON.parse(
    fs.readFileSync(path.join(rootDir, "seed", "seed-applications.json"), "utf8"),
  );
  const candidate = seedExport.applications[0];
  const cvText = fs.readFileSync(path.join(rootDir, "seed", "cvs", "CV-01.txt"), "utf8");
  if (!candidate || candidate.cv_filename !== "CV-01.txt" || candidate.cv_text !== cvText) {
    throw new Error("seed candidate 1 / CV-01.txt mismatch");
  }
  if (candidate.job_id !== "job-seed-001") {
    throw new Error("seed candidate 1 job_id is not job-seed-001");
  }

  const tempDataDir = fs.mkdtempSync(path.join(os.tmpdir(), "career-web-live-"));
  const port = await getFreePort();
  const base = `http://127.0.0.1:${port}`;
  let serverOutput = "";
  const child = spawn(process.execPath, [path.join(rootDir, "server.mjs")], {
    cwd: rootDir,
    env: {
      ...process.env,
      CAREER_WEB_PORT: String(port),
      CAREER_WEB_DATA: tempDataDir,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (chunk) => { serverOutput += chunk.toString(); });
  child.stderr.on("data", (chunk) => { serverOutput += chunk.toString(); });

  try {
    const healthy = await waitForHealth(child, base);
    if (!healthy) {
      throw new Error(`career-web server did not become healthy: ${serverOutput.trim()}`);
    }

    async function postJson(pathname, payload, cookie = "") {
      const headers = { "Content-Type": "application/json" };
      if (cookie) headers.Cookie = cookie;
      const response = await fetch(`${base}${pathname}`, {
        method: "POST",
        headers,
        body: JSON.stringify(payload),
      });
      const body = await response.json().catch(() => ({}));
      return { response, body };
    }

    const register = await postJson("/api/auth/register", {
      full_name: candidate.full_name,
      email: candidate.email,
      password: "live-export-password-1",
    });
    const setCookie = register.response.headers.get("set-cookie") || "";
    const authCookie = setCookie && !setCookie.startsWith("cw_session=;")
      ? setCookie.split(";")[0]
      : "";
    if (register.response.status !== 201 || !authCookie) {
      throw new Error(`register failed (status ${register.response.status})`);
    }

    const apply = await postJson("/api/apply", {
      job_id: "job-seed-001",
      full_name: candidate.full_name,
      email: candidate.email,
      phone: candidate.phone,
      source: candidate.source,
      major: candidate.major,
      university: candidate.university,
      accreditation: candidate.accreditation,
      gpa_centi: candidate.gpa_centi,
      experience_months: candidate.experience_months,
      address: candidate.address,
      headline: candidate.headline,
      cv_filename: candidate.cv_filename,
      cv_text: cvText,
      consent: true,
    }, authCookie);
    const externalId = apply.body.external_id || "";
    if (apply.response.status !== 201 || !externalId) {
      throw new Error(`apply failed (status ${apply.response.status})`);
    }

    const psikotes = await postJson(
      `/api/apply/${encodeURIComponent(externalId)}/psikotes`,
      { dominant_bucket: "D", aptitude_bp: 8000 },
      authCookie,
    );
    if (psikotes.response.status !== 200) {
      throw new Error(`psikotes failed (status ${psikotes.response.status})`);
    }

    const exportResponse = await fetch(`${base}/api/export`);
    const exportBody = exportResponse.ok ? await exportResponse.json().catch(() => ({})) : {};
    const applications = Array.isArray(exportBody.applications) ? exportBody.applications : [];
    if (!exportResponse.ok || exportBody.format !== "hragents-web-applications/1"
      || applications.length !== 1 || applications[0].external_id !== externalId) {
      throw new Error(
        `export failed (status ${exportResponse.status}, format ${String(exportBody.format)}, `
        + `applications ${applications.length})`,
      );
    }

    fs.mkdirSync(path.dirname(outputPath), { recursive: true });
    fs.writeFileSync(outputPath, `${JSON.stringify(exportBody, null, 2)}\n`, "utf8");
    console.log(JSON.stringify({ path: outputPath, external_id: externalId, applications: 1 }));
  } finally {
    await stopChild(child);
    try {
      fs.rmSync(tempDataDir, { recursive: true, force: true });
    } catch {
      // Best-effort temp cleanup; the OS temp dir is reclaimed eventually.
    }
  }
}

main().catch((err) => {
  console.error(err && err.message ? err.message : String(err));
  process.exit(1);
});
