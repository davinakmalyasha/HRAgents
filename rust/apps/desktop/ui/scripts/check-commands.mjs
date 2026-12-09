// Command-surface parity guard.
//
// Three sets must agree exactly:
//   1. Commands registered in the Tauri handler (apps/desktop/src/lib.rs)
//   2. Commands the UI invokes (quoted command names in src/, excluding
//      the mock backend and tests)
//   3. Cases implemented in the browser-preview mock (api.mock.ts)
//
// A UI call with no registered command fails silently in production
// (this is how the manager-lookup `employee` call shipped broken), and
// a registered command with no UI caller is unaudited attack surface.
// Both directions fail this check. Intentional exceptions go in
// ALLOW_DEAD / ALLOW_UNMOCKED with a reason — never silently.
import { readFileSync, readdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const uiDir = join(dirname(fileURLToPath(import.meta.url)), "..");
const srcDir = join(uiDir, "src");
const libRs = readFileSync(join(uiDir, "..", "src", "lib.rs"), "utf8");

// Registered handlers: the generate_handler![ ... ] list.
const start = libRs.indexOf("generate_handler![");
const end = libRs.indexOf("])", start);
if (start < 0 || end < 0) throw new Error("generate_handler! list not found in lib.rs");
const registered = new Set(
  libRs
    .slice(start, end)
    .split("\n")
    .map((line) => line.trim().replace(/,$/, ""))
    .filter((line) => /^[a-z][a-z0-9_]*$/.test(line)),
);

// UI-invoked: for every command()/commandRaw() call, take the first
// quoted snake_case literal in the call head. That covers direct
// literals and ternary-selected names (the recovery enroll flow passes
// `enroll ? "recover_enroll_operator" : "recover_with_key"`).
function* walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* walk(path);
    else if (/\.(ts|tsx)$/.test(entry.name)) yield path;
  }
}
const invoked = new Set();
const callRe = /(?:command|commandRaw)\s*(?:<[\s\S]{0,160}?>)?\(/g;
const literalRe = /["']([a-z][a-z0-9_]*)["']/g;
for (const file of walk(srcDir)) {
  if (file.endsWith("api.mock.ts") || file.includes(".test.")) continue;
  const text = readFileSync(file, "utf8");
  for (const match of text.matchAll(callRe)) {
    // Call head = up to the args object (", {") or the closing paren of
    // a no-args call. Every quoted literal there is a command name
    // candidate (direct literal or ternary branches).
    let head = text.slice(match.index + match[0].length, match.index + match[0].length + 240);
    const argsAt = head.indexOf(", {");
    if (argsAt >= 0) head = head.slice(0, argsAt);
    const closeAt = head.indexOf(")");
    if (closeAt >= 0) head = head.slice(0, closeAt);
    for (const literal of head.matchAll(literalRe)) invoked.add(literal[1]);
  }
}

// Mock coverage: switch cases plus the default-block name checks, plus
// the read_document_raw alias handled in api.ts commandRaw.
const mock = readFileSync(join(srcDir, "api.mock.ts"), "utf8");
const mocked = new Set([
  ...[...mock.matchAll(/case "([a-z][a-z0-9_]*)":/g)].map((m) => m[1]),
  ...[...mock.matchAll(/name === "([a-z][a-z0-9_]*)"/g)].map((m) => m[1]),
  "read_document_raw",
]);

const ALLOW_DEAD = new Set([]);
const ALLOW_UNMOCKED = new Set([]);

let failures = 0;
const report = (title, names) => {
  if (names.length === 0) return;
  failures += names.length;
  console.error(`${title}:\n${names.map((n) => `  ${n}`).join("\n")}`);
};

report(
  "UI invokes a command that is NOT registered in Tauri (silent production failure)",
  [...invoked].filter((n) => !registered.has(n)),
);
report(
  "Registered Tauri commands never invoked by the UI (dead surface; wire or remove)",
  [...registered].filter((n) => !invoked.has(n) && !ALLOW_DEAD.has(n)),
);
report(
  "UI-invoked commands with no mock case (browser preview breaks)",
  [...registered].filter((n) => invoked.has(n) && !mocked.has(n) && !ALLOW_UNMOCKED.has(n)),
);
report(
  "Mock cases for commands that do not exist (mock/prod divergence)",
  [...mocked].filter((n) => !registered.has(n)),
);

if (failures > 0) {
  console.error(`\ncheck-commands: ${failures} parity problem(s)`);
  process.exit(1);
}
console.log(
  `check-commands: ${registered.size} registered, ${[...invoked].filter((n) => registered.has(n)).length} invoked, ${mocked.size} mocked — parity OK`,
);
