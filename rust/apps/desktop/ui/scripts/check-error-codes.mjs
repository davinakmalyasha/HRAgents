// Error-code catalog guard: every E_* code emitted by the Rust crates
// (and the desktop shell's CommandError codes) must have a localized
// entry in i18n.tsx — either the exact `error_<CODE>` key or its family
// key `error_E_<FAMILY>` (errorMessage()'s prefix fallback). Run via
// `npm run check:error-codes` (also chained into i18n:verify).
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const uiDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const rustDir = resolve(uiDir, "..", "..", "..");
const i18nPath = join(uiDir, "src", "i18n.tsx");

function collectRustFiles(dir, out = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "target") continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) collectRustFiles(full, out);
    else if (entry.name.endsWith(".rs")) out.push(full);
  }
  return out;
}

const codes = new Set();
for (const base of [join(rustDir, "crates"), join(rustDir, "apps", "desktop", "src")]) {
  for (const file of collectRustFiles(base)) {
    const source = readFileSync(file, "utf8");
    for (const match of source.matchAll(/"(E_[A-Z][A-Z0-9_]+)"/g)) {
      codes.add(match[1]);
    }
  }
}

const catalog = readFileSync(i18nPath, "utf8");
const keys = new Set(
  [...catalog.matchAll(/^\s*(error_E_[A-Z0-9_]+):/gm)].map((match) => match[1]),
);

const familyOf = (code) => {
  const family = code.split("_")[1];
  return family ? `error_E_${family}` : null;
};

const uncovered = [...codes]
  .filter((code) => !keys.has(`error_${code}`) && !keys.has(familyOf(code)))
  .sort();

if (uncovered.length > 0) {
  console.error(`check-error-codes: ${uncovered.length} codes without a catalog entry:`);
  for (const code of uncovered) {
    console.error(`  ${code} (add error_${code} or ${familyOf(code)} to i18n.tsx)`);
  }
  process.exit(1);
}

console.log(
  `check-error-codes: ${codes.size} backend codes covered (${keys.size} error keys)`,
);
