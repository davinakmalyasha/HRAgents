#!/usr/bin/env node
// External-gates preflight: reports presence/absence by NAME only.
// Never prints secret values (not even lengths). Node stdlib only.
//
// Usage:
//   node tools/external-gates/preflight.mjs [--strict-secrets] [repo-root]
//     --strict-secrets  exit 1 when WINDOWS_CERTIFICATE_* env vars are absent
//     repo-root         defaults to the repo root relative to this script
//
// Exit codes: 0 all informational checks pass (missing secrets warn only),
//             1 an informational check failed, or --strict-secrets with
//               a missing signing secret,
//             2 usage error.
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SECRET_NAMES = ["WINDOWS_CERTIFICATE_BASE64", "WINDOWS_CERTIFICATE_PASSWORD"];

const args = process.argv.slice(2);
const strictSecrets = args.includes("--strict-secrets");
const positional = args.filter((a) => !a.startsWith("--"));
if (positional.length > 1 || args.some((a) => a.startsWith("--") && a !== "--strict-secrets")) {
  console.error("Usage: node tools/external-gates/preflight.mjs [--strict-secrets] [repo-root]");
  process.exit(2);
}

const scriptDir = dirname(fileURLToPath(import.meta.url));
const root = positional[0] ? resolve(positional[0]) : resolve(scriptDir, "..", "..");

let failures = 0;
const pass = (msg) => console.log(`PASS ${msg}`);
const warn = (msg) => console.log(`WARN ${msg}`);
const fail = (msg) => {
  failures += 1;
  console.log(`FAIL ${msg}`);
};
const readIfExists = (rel) => {
  const full = join(root, rel);
  return existsSync(full) ? readFileSync(full, "utf8") : null;
};

console.log(`external-gates preflight (root: ${root})`);

// 1. Signing secrets: presence by NAME only. Values are never read beyond
//    existence, never printed, never measured.
let missingSecrets = 0;
for (const name of SECRET_NAMES) {
  const present = typeof process.env[name] === "string" && process.env[name].length > 0;
  if (present) {
    pass(`env ${name}: present`);
  } else {
    missingSecrets += 1;
    warn(`env ${name}: absent (release workflow builds unsigned; see docs/plan/desktop-migration/19-external-gates/authenticode-preflight.md)`);
  }
}

// 2. Store schema version found in source (expect 31: v30 document
//    lineage + v31 messaging/interview/expiry/chain-index — report what is found).
const storeRel = "rust/crates/hragents-store/src/lib.rs";
const storeSrc = readIfExists(storeRel);
if (storeSrc === null) {
  fail(`schema: ${storeRel} missing`);
} else {
  const m = storeSrc.match(/pub const SCHEMA_VERSION:\s*i64\s*=\s*(\d+)\s*;/);
  if (!m) {
    fail(`schema: SCHEMA_VERSION const not found in ${storeRel}`);
  } else {
    const version = Number.parseInt(m[1], 10);
    if (version === 31) {
      pass(`schema: SCHEMA_VERSION = ${version} (found in ${storeRel})`);
    } else {
      warn(`schema: SCHEMA_VERSION = ${version} (found in ${storeRel}; expected 31 — confirm this build is the one you mean to ship)`);
    }
  }
}

// 3. i18n catalog status: count + hash from the generated status file.
const i18nRel = "rust/apps/desktop/ui/src/i18n.status.json";
const i18nRaw = readIfExists(i18nRel);
if (i18nRaw === null) {
  fail(`i18n: ${i18nRel} missing`);
} else {
  try {
    const status = JSON.parse(i18nRaw);
    if (typeof status.count === "number" && /^[0-9a-f]{64}$/.test(status.hash ?? "")) {
      pass(`i18n: ${status.count} keys, catalog SHA-256 ${status.hash} (${i18nRel})`);
    } else {
      fail(`i18n: ${i18nRel} has unexpected shape (expected numeric count + 64-hex hash)`);
    }
  } catch {
    fail(`i18n: ${i18nRel} is not valid JSON`);
  }
}

// 4. Tauri command registrations: file + handler marker (authoritative
//    parity counts come from `npm run check:commands`; this stays simple).
const libRel = "rust/apps/desktop/src/lib.rs";
const libSrc = readIfExists(libRel);
if (libSrc === null) {
  fail(`tauri-commands: ${libRel} missing`);
} else if (!libSrc.includes("generate_handler![")) {
  fail(`tauri-commands: no generate_handler![ ... ] registration found in ${libRel}`);
} else {
  const body = libSrc.slice(libSrc.indexOf("generate_handler![") + "generate_handler![".length);
  const end = body.indexOf("\n        ]");
  const inside = end >= 0 ? body.slice(0, end) : body;
  const names = inside
    .split(",")
    .map((chunk) => chunk.replace(/\/\/.*$/, " ").trim().split("::").pop().trim())
    .filter((name) => /^[a-z][a-z0-9_]*$/.test(name));
  pass(`tauri-commands: ${libRel} present, generate_handler! found, ${names.length} registration entries parsed`);
}

// 5. Release workflow signing branch (string checks only).
const workflowRel = ".github/workflows/release-desktop.yml";
const workflow = readIfExists(workflowRel);
if (workflow === null) {
  fail(`release-workflow: ${workflowRel} missing`);
} else {
  const markers = [
    "WINDOWS_CERTIFICATE_BASE64",
    "WINDOWS_CERTIFICATE_PASSWORD",
    "certificateThumbprint",
    "Authenticode signing enabled in release config",
  ];
  const missing = markers.filter((marker) => !workflow.includes(marker));
  if (missing.length === 0) {
    pass(`release-workflow: signing branch present in ${workflowRel} (secret names, certificateThumbprint, enable log line)`);
  } else {
    fail(`release-workflow: ${workflowRel} missing marker(s): ${missing.join(", ")}`);
  }
}

if (failures > 0) {
  console.log(`RESULT FAIL: ${failures} informational check(s) failed`);
  process.exit(1);
}
if (strictSecrets && missingSecrets > 0) {
  console.log(`RESULT FAIL: ${missingSecrets} signing secret(s) absent and --strict-secrets given`);
  process.exit(1);
}
console.log(
  missingSecrets > 0
    ? `RESULT PASS (warnings above: ${missingSecrets} signing secret(s) absent; unsigned build path)`
    : "RESULT PASS (all informational checks pass, signing secrets present by name)",
);
