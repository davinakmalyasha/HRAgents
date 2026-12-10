// Command-surface parity guard (AST-based).
//
// Three sets must agree exactly:
//   1. Commands registered in the Tauri handler (apps/desktop/src/lib.rs)
//   2. Commands the UI invokes via command()/commandRaw() (src/, excluding
//      the mock backend and tests)
//   3. Cases implemented in the browser-preview mock (api.mock.ts)
//
// A UI call with no registered command fails silently in production
// (this is how the manager-lookup `employee` call shipped broken), and
// a registered command with no UI caller is unaudited attack surface.
// Both directions fail this check.
//
// Parsing is AST-based (@babel/parser): comments and string contents can
// never masquerade as invocations, renamed imports (`command as cmd`)
// resolve through the import statement, template/dynamic command names
// FAIL LOUDLY (house style is string literals; ternary-selected names
// are the one supported dynamic form), and handler entries may be
// namespaced (`ns::cmd`) or share a line.
import { readFileSync, readdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "@babel/parser";

const uiDir = join(dirname(fileURLToPath(import.meta.url)), "..");
const srcDir = join(uiDir, "src");
const libRs = readFileSync(join(uiDir, "..", "src", "lib.rs"), "utf8");

let failures = 0;
const report = (title, names) => {
  if (names.length === 0) return;
  failures += names.length;
  console.error(`${title}:\n${names.map((n) => `  ${n}`).join("\n")}`);
};

// ---------- 1. Registered handlers ----------
// Balanced-bracket scan of generate_handler![ ... ], split on top-level
// commas, last `::` segment wins (namespaced commands register by their
// tail name in Tauri).
function registeredCommands(source) {
  const start = source.indexOf("generate_handler![");
  if (start < 0) throw new Error("generate_handler! list not found in lib.rs");
  let depth = 0;
  let end = -1;
  for (let i = start + "generate_handler![".length - 1; i < source.length; i++) {
    if (source[i] === "[") depth += 1;
    else if (source[i] === "]") {
      depth -= 1;
      if (depth === 0) {
        end = i;
        break;
      }
    }
  }
  if (end < 0) throw new Error("generate_handler! list is not balanced in lib.rs");
  const body = source.slice(start + "generate_handler![".length, end);
  const entries = [];
  let chunk = "";
  let nest = 0;
  for (const ch of body) {
    if (ch === "(" || ch === "[") nest += 1;
    if (ch === ")" || ch === "]") nest -= 1;
    if (ch === "," && nest === 0) {
      entries.push(chunk);
      chunk = "";
    } else {
      chunk += ch;
    }
  }
  if (chunk.trim()) entries.push(chunk);
  const names = new Set();
  for (const raw of entries) {
    const line = raw
      .split("\n")
      .map((l) => l.replace(/\/\/.*$/, ""))
      .join(" ")
      .trim();
    if (!line) continue;
    const ident = line.split("::").pop().trim().replace(/\s+/g, " ");
    if (/^[a-z][a-z0-9_]*$/.test(ident)) names.add(ident);
    else if (ident.length > 0) {
      report(`Unparseable generate_handler! entry (fix the guard or the list)`, [ident]);
    }
  }
  return names;
}
const registered = registeredCommands(libRs);

// ---------- AST helpers ----------
function* walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* walk(path);
    else if (/\.(ts|tsx)$/.test(entry.name)) yield path;
  }
}

function parseSource(file) {
  return parse(readFileSync(file, "utf8"), {
    sourceType: "module",
    plugins: ["typescript", "jsx"],
    errorRecovery: false,
  });
}

function visit(node, cb) {
  if (!node || typeof node !== "object") return;
  if (typeof node.type === "string") cb(node);
  for (const value of Object.values(node)) {
    if (Array.isArray(value)) for (const item of value) visit(item, cb);
    else if (value && typeof value === "object" && typeof value.type === "string") visit(value, cb);
  }
}

const SNAKE = /^[a-z][a-z0-9_]*$/;

function collectNames(node, file, out, problems) {
  if (!node) return;
  switch (node.type) {
    case "StringLiteral":
      out.add(node.value);
      return;
    case "TemplateLiteral":
      if (node.expressions.length === 0 && node.quasis.length === 1) {
        out.add(node.quasis[0].value.cooked ?? "");
      } else {
        problems.push(`${file}:${node.loc?.start.line}: template-literal command name`);
      }
      return;
    case "ConditionalExpression":
      collectNames(node.consequent, file, out, problems);
      collectNames(node.alternate, file, out, problems);
      return;
    case "LogicalExpression":
      collectNames(node.left, file, out, problems);
      collectNames(node.right, file, out, problems);
      return;
    case "TSAsExpression":
    case "ParenthesizedExpression":
      collectNames(node.expression, file, out, problems);
      return;
    default:
      problems.push(
        `${file}:${node.loc?.start.line ?? "?"}: non-literal command name (${node.type}) — use a string literal (ternaries of literals are allowed)`,
      );
  }
}

// ---------- 2. UI-invoked ----------
const invoked = new Set();
const dynamicProblems = [];
for (const file of walk(srcDir)) {
  if (file.endsWith("api.mock.ts") || file.includes(".test.")) continue;
  const ast = parseSource(file);
  const calleeNames = new Set(["command", "commandRaw"]);
  visit(ast, (node) => {
    if (node.type === "ImportDeclaration" && /(^|\/)api$/.test(node.source.value)) {
      for (const spec of node.specifiers) {
        if (
          spec.type === "ImportSpecifier" &&
          (spec.imported.name === "command" || spec.imported.name === "commandRaw")
        ) {
          calleeNames.add(spec.local.name);
        }
      }
    }
  });
  visit(ast, (node) => {
    if (
      node.type === "CallExpression" &&
      node.callee.type === "Identifier" &&
      calleeNames.has(node.callee.name)
    ) {
      collectNames(node.arguments[0], file.replace(`${uiDir}/`, ""), invoked, dynamicProblems);
    }
  });
}
report("Dynamic command names the AST guard cannot verify", dynamicProblems);

// ---------- 3. Mock coverage ----------
const mockAst = parseSource(join(srcDir, "api.mock.ts"));
const mocked = new Set();
visit(mockAst, (node) => {
  if (node.type === "SwitchCase" && node.test?.type === "StringLiteral") {
    mocked.add(node.test.value);
  }
  // Default-block dispatch checks compare the command `name` variable;
  // other === comparisons (statuses, kinds) are data, not command cases.
  if (
    node.type === "BinaryExpression" &&
    (node.operator === "===" || node.operator === "!==" || node.operator === "==")
  ) {
    const sides = [node.left, node.right];
    const isNameVar = sides.some((s) => s.type === "Identifier" && s.name === "name");
    if (isNameVar) {
      for (const side of sides) {
        if (side.type === "StringLiteral" && SNAKE.test(side.value)) mocked.add(side.value);
      }
    }
  }
});
// The read_document_raw alias lives in api.ts's commandRaw wrapper; derive
// it from the source instead of hard-coding a second copy of the string.
visit(parseSource(join(srcDir, "api.ts")), (node) => {
  if (node.type === "StringLiteral" && node.value === "read_document_raw") {
    mocked.add("read_document_raw");
  }
});

const ALLOW_DEAD = new Set([]);
const ALLOW_UNMOCKED = new Set([]);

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
