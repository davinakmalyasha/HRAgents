#!/usr/bin/env node
// Generate migrations/0002_seed_jobs.sql (+ seed/seed.sql copy) from jobs JSON.
// Default source: ../../tools/career-web/seed/jobs.json (reference harness) when
// present, else ../seed/jobs.json (career-web copy). Override: node seed-from-json.mjs <input.json>
// Re-running overwrites the generated SQL; the SQL itself is idempotent
// (ON CONFLICT (id) DO NOTHING), so re-applying never clobbers company edits.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url)); // career-web/migrations
const candidates = [
  path.resolve(here, "../../tools/career-web/seed/jobs.json"),
  path.resolve(here, "../seed/jobs.json"),
];
const input = process.argv[2]
  ? path.resolve(process.argv[2])
  : candidates.find((c) => fs.existsSync(c)) || candidates[0];

const sqlString = (v) => `'${String(v ?? "").replace(/'/g, "''")}'`;
const sqlNullable = (v) => (v === null || v === undefined || v === "" ? "NULL" : sqlString(v));

const jobs = JSON.parse(fs.readFileSync(input, "utf8"));
if (!Array.isArray(jobs)) throw new Error(`seed jobs bukan array: ${input}`);

const relSource = path.relative(path.resolve(here, "../.."), input).replaceAll("\\", "/");
const lines = [
  "-- Seed lowongan contoh — GENERATED, jangan edit manual.",
  `-- Sumber: ${relSource} (dibaca oleh migrations/seed-from-json.mjs)`,
  "-- Regenerate: node migrations/seed-from-json.mjs  (atau dengan path input eksplisit)",
  "-- Idempotent: baris dengan id yang sudah ada dilewati (tidak menimpa perubahan perusahaan).",
  "-- Kolom requirements (jsonb) menyimpan kriteria FAD persis seperti objek `fad` di JSON:",
  "--   {min_gpa_centi, required_majors[], min_experience_months, min_accreditation}",
  "-- posted_on/expires_on diisi NULL bila tidak ada di JSON (null = tidak ada batas kedaluwarsa).",
  "",
  "BEGIN;",
  "",
];
for (const job of jobs) {
  const requirements = job.requirements ?? job.fad ?? {};
  lines.push(
    "INSERT INTO jobs (id, title, org_unit, location, employment_type, description, requirements, posted_on, expires_on, status)",
    `VALUES (${sqlString(job.id)}, ${sqlString(job.title)}, ${sqlString(job.org_unit)}, ${sqlString(job.location)}, ${sqlString(job.employment_type)}, ${sqlString(job.description)}, ${sqlString(JSON.stringify(requirements))}::jsonb, ${sqlNullable(job.posted_on)}, ${sqlNullable(job.expires_on)}, ${sqlString(job.status || "open")})`,
    "ON CONFLICT (id) DO NOTHING;",
    "",
  );
}
lines.push("COMMIT;", "");
const sql = lines.join("\n");

const migrationOut = path.join(here, "0002_seed_jobs.sql");
fs.writeFileSync(migrationOut, sql, "utf8");
const seedOut = path.join(here, "..", "seed", "seed.sql");
fs.mkdirSync(path.dirname(seedOut), { recursive: true });
fs.writeFileSync(seedOut, sql, "utf8");
console.log(`seed-from-json: ${jobs.length} lowongan dari ${input}`);
console.log(`  -> ${migrationOut}`);
console.log(`  -> ${seedOut} (copy identik)`);
