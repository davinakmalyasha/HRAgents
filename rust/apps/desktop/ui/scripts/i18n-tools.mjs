import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parse } from "@babel/parser";

const here = path.dirname(fileURLToPath(import.meta.url));
const uiRoot = path.resolve(here, "..");
const sourcePath = path.join(uiRoot, "src/i18n.tsx");
const statusPath = path.join(uiRoot, "src/i18n.status.json");
const reviewPath = path.join(uiRoot, "src/i18n.review.json");

const identicalAllowlist = new Set([
  "NPWP", "KTP", "BPJS", "PPh 21", "THR", "LinkedIn", "Email", "Flat", "HR", "IT", "CV", "PDF", "XLSX", "JSON", "MAC", "PIN", "QRIS", "BCA",
  "Keychain", "Slug", "Status", "status", "Slot", "Manual", "WhatsApp", "Bonus", "JHT + JP", "PTKP", "{kind} · {period}", "Bank", "TK/0, K/1, K/2, …", "{reason} · {start_date}", "Hash {hash}", "Mode", "ChaCha20-Poly1305", "Bahasa Indonesia", "Model", "info",
]);

function textOf(node) {
  return node?.type === "StringLiteral" ? node.value : null;
}

function loadCatalog() {
  const source = readFileSync(sourcePath, "utf8");
  const file = parse(source, { sourceType: "module", plugins: ["typescript", "jsx"] });
  let strings;
  const visit = (node) => {
    if (node.type === "VariableDeclarator" && node.id.type === "Identifier" && node.id.name === "STRINGS") {
      strings = node.init;
    }
    for (const value of Object.values(node)) {
      if (Array.isArray(value)) {
        for (const child of value) if (child && typeof child.type === "string") visit(child);
      } else if (value && typeof value.type === "string") {
        visit(value);
      }
    }
  };
  visit(file.program);
  if (strings?.type === "TSSatisfiesExpression") strings = strings.expression;
  if (!strings || strings.type !== "ObjectExpression") {
    throw new Error("Could not find the STRINGS catalog object");
  }
  const entries = [];
  const seen = new Set();
  for (const property of strings.properties) {
    if (property.type !== "ObjectProperty") continue;
    const key = property.key.name ?? property.key.value;
    if (seen.has(key)) throw new Error(`Duplicate catalog key: ${key}`);
    seen.add(key);
    const value = property.value;
    if (value.type !== "ObjectExpression") {
      throw new Error(`Catalog entry ${key} is not an object`);
    }
    const enNode = value.properties.find((item) => item.type === "ObjectProperty" && item.key.name === "en")?.value;
    const idNode = value.properties.find((item) => item.type === "ObjectProperty" && item.key.name === "id")?.value;
    const en = textOf(enNode);
    const id = textOf(idNode);
    if (en == null || id == null) throw new Error(`Catalog entry ${key} must have literal en/id strings`);
    entries.push({ key, en, id });
  }
  entries.sort((left, right) => left.key.localeCompare(right.key));
  return entries;
}

function placeholders(value) {
  return [...new Set([...value.matchAll(/\{(\w+)\}/g)].map((match) => match[1]))].sort();
}

function catalogHash(entries) {
  const canonical = JSON.stringify(Object.fromEntries(entries.map((entry) => [entry.key, { en: entry.en, id: entry.id }])));
  return createHash("sha256").update(canonical).digest("hex");
}

function verify(entries) {
  const issues = [];
  for (const entry of entries) {
    if (!entry.en.trim() || !entry.id.trim()) issues.push(`${entry.key}: empty translation`);
    const en = placeholders(entry.en);
    const id = placeholders(entry.id);
    if (JSON.stringify(en) !== JSON.stringify(id)) {
      issues.push(`${entry.key}: placeholder mismatch (${en.join(",")} vs ${id.join(",")})`);
    }
    // The generated error-code catalog (error_E_*) mirrors English into
    // the Indonesian column until the native-speaker review; those keys
    // are exempt from the identical-text rule (coverage is enforced
    // separately by check-error-codes.mjs). Hand-written error entries
    // already have real translations and are unaffected in practice.
    if (
      entry.en === entry.id &&
      !entry.key.startsWith("error_E_") &&
      !identicalAllowlist.has(entry.en.trim())
    ) {
      issues.push(`${entry.key}: untranslated identical text "${entry.en}"`);
    }
  }
  return issues;
}

function argsValue(name) {
  const index = process.argv.indexOf(`--${name}`);
  return index >= 0 ? process.argv[index + 1] : undefined;
}

const command = process.argv[2] ?? "verify";
const entries = loadCatalog();
const hash = catalogHash(entries);

if (command === "export") {
  const output = path.resolve(uiRoot, argsValue("out") ?? "review/i18n.csv");
  mkdirSync(path.dirname(output), { recursive: true });
  const escape = (value) => `"${value.replaceAll('"', '""')}"`;
  const rows = [
    ["key", "en", "id", "placeholders_en", "placeholders_id"].map(escape).join(","),
    ...entries.map((entry) => [
      entry.key,
      entry.en,
      entry.id,
      placeholders(entry.en).join("|"),
      placeholders(entry.id).join("|"),
    ].map(escape).join(",")),
  ];
  writeFileSync(output, `${rows.join("\n")}\n`);
  console.log(`Exported ${entries.length} strings to ${output}`);
  console.log(`Catalog SHA-256: ${hash}`);
} else if (command === "verify") {
  const issues = verify(entries);
  writeFileSync(statusPath, `${JSON.stringify({ hash, count: entries.length }, null, 2)}\n`);
  if (issues.length) {
    console.error(issues.join("\n"));
    process.exitCode = 1;
  } else {
    console.log(`i18n verified: ${entries.length} strings, SHA-256 ${hash}`);
  }
} else if (command === "record-review") {
  const name = argsValue("name");
  const date = argsValue("date");
  const reference = argsValue("reference");
  const reviewedHash = argsValue("hash");
  const notes = argsValue("notes") ?? "";
  if (!name || !date || !reference || !reviewedHash) {
    console.error("Usage: i18n:record-review -- --name NAME --date YYYY-MM-DD --reference REF --hash SHA256 [--notes TEXT]");
    process.exitCode = 2;
  } else if (reviewedHash !== hash) {
    console.error(`Review hash mismatch: current catalog is ${hash}`);
    process.exitCode = 1;
  } else {
    writeFileSync(reviewPath, `${JSON.stringify({
      review: {
        reviewer_name: name,
        reviewed_on: date,
        reference,
        catalog_hash: hash,
        notes,
      },
    }, null, 2)}\n`);
    console.log(`Recorded Bahasa review for ${hash}`);
  }
} else {
  console.error(`Unknown command: ${command}`);
  process.exitCode = 2;
}
