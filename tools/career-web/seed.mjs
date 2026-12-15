// seed.mjs — deterministic synthetic seed data (mulberry32, seed 42).
// ALL DATA IS SYNTHETIC: invented names, example.com emails, fictional details.
// Writes seed/jobs.json, seed/cvs/CV-01.txt..CV-20.txt,
// seed/seed-applications.json (web export format) and seed/seed-expected.json.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.dirname(fileURLToPath(import.meta.url));
const seedDir = path.join(rootDir, "seed");
const cvsDir = path.join(seedDir, "cvs");

function mulberry32(seed) {
  let state = seed >>> 0;
  return function next() {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const rand = mulberry32(42);
function randInt(minInclusive, maxInclusive) {
  return minInclusive + Math.floor(rand() * (maxInclusive - minInclusive + 1));
}
function pick(items) {
  return items[Math.floor(rand() * items.length)];
}
function pickSkills(pool, count) {
  const copy = [...pool];
  for (let i = copy.length - 1; i > 0; i -= 1) {
    const j = Math.floor(rand() * (i + 1));
    [copy[i], copy[j]] = [copy[j], copy[i]];
  }
  return copy.slice(0, count);
}

const JOBS = [
  {
    id: "job-seed-001",
    title: "Software Engineer",
    org_unit: "Teknologi",
    location: "Jakarta",
    employment_type: "full_time",
    description:
      "Merancang, membangun, dan memelihara aplikasi web serta layanan backend. Bekerja sama dengan tim produk dan QA dalam siklus pengembangan perangkat lunak.",
    fad: {
      min_gpa_centi: 300,
      required_majors: ["Informatika", "Sistem Informasi", "Teknik Komputer"],
      min_experience_months: 12,
      min_accreditation: "B",
    },
  },
  {
    id: "job-seed-002",
    title: "HR Officer",
    org_unit: "Human Resources",
    location: "Jakarta",
    employment_type: "full_time",
    description:
      "Menangani rekrutmen, seleksi, onboarding, dan administrasi HR sehari-hari, termasuk dokumentasi karyawan dan koordinasi dengan unit terkait.",
    fad: {
      min_gpa_centi: 300,
      required_majors: ["Psikologi", "Manajemen", "Hukum"],
      min_experience_months: 0,
      min_accreditation: "B",
    },
  },
];
const jobsById = new Map(JOBS.map((job) => [job.id, job]));

// Deliberate coverage (see README for the full matrix):
// strong passes, boundary GPA == 300, GPA fail, major fail, experience fail,
// accreditation fail, incomplete DCK (phone/address/GPA missing), psikotes fails.
// Split: 12 candidates for job-seed-001 (IT), 8 for job-seed-002 (HR).
// psikotes: [dominant_bucket, aptitude_bp] or null. Pass = aptitude_bp >= 6000.
const CANDIDATE_DEFS = [
  // --- Information technology / Software Engineer (job-seed-001), CV-01..CV-12 ---
  { name: "Budi Santoso", job_id: "job-seed-001", major: "Informatika", university: "Universitas Indonesia", accreditation: "Unggul", gpa_centi: 375, experience_months: 36, headline: "Insinyur perangkat lunak fokus API web dan layanan backend", psikotes: ["D", 8000] },
  { name: "Siti Rahmawati", job_id: "job-seed-001", major: "Sistem Informasi", university: "Institut Teknologi Bandung", accreditation: "A", gpa_centi: 350, experience_months: 24, headline: "Analis sistem informasi dengan pengalaman aplikasi bisnis", psikotes: ["I", 7500] },
  { name: "Andi Pratama", job_id: "job-seed-001", major: "Teknik Komputer", university: "Universitas Gadjah Mada", accreditation: "B", gpa_centi: 300, experience_months: 12, headline: "Lulusan teknik komputer yang tertarik pengembangan perangkat lunak", psikotes: ["S", 6000] },
  { name: "Dewi Lestari", job_id: "job-seed-001", major: "Informatika", university: "Universitas Diponegoro", accreditation: "A", gpa_centi: 275, experience_months: 30, headline: "Pengembang web dengan pengalaman proyek kampus dan magang", psikotes: null },
  { name: "Rina Wulandari", job_id: "job-seed-001", major: "Ilmu Komunikasi", university: "Universitas Padjadjaran", accreditation: "A", gpa_centi: 360, experience_months: 24, headline: "Spesialis komunikasi dengan minat pada produk digital", psikotes: null },
  { name: "Fajar Nugroho", job_id: "job-seed-001", major: "Informatika", university: "Universitas Sebelas Maret", accreditation: "B", gpa_centi: 340, experience_months: 6, headline: "Pengembang perangkat lunak junior", psikotes: ["I", 4500] },
  { name: "Maya Kusuma", job_id: "job-seed-001", major: "Informatika", university: "Universitas Airlangga", accreditation: "C", gpa_centi: 355, experience_months: 36, headline: "Pengembang aplikasi web full-stack", psikotes: null },
  { name: "Rizky Ramadhan", job_id: "job-seed-001", major: "Sistem Informasi", university: "Universitas Brawijaya", accreditation: "Unggul", gpa_centi: 365, experience_months: 48, headline: "Insinyur perangkat lunak untuk sistem skala besar", psikotes: ["C", 4000] },
  { name: "Yoga Permana", job_id: "job-seed-001", major: "Informatika", university: "Universitas Hasanuddin", accreditation: "A", gpa_centi: 345, experience_months: 24, headline: "Pengembang aplikasi web dan mobile", psikotes: null, missingPhone: true },
  { name: "Intan Permatasari", job_id: "job-seed-001", major: "Teknik Komputer", university: "Institut Teknologi Sepuluh Nopember", accreditation: "B", gpa_centi: 330, experience_months: 18, headline: "Insinyur teknik komputer dengan fokus jaringan dan sistem", psikotes: ["C", 7000], missingAddress: true },
  { name: "Dimas Saputra", job_id: "job-seed-001", major: "Informatika", university: "Universitas Sumatera Utara", accreditation: "A", gpa_centi: null, experience_months: 24, headline: "Lulusan informatika yang tertarik rekayasa perangkat lunak", psikotes: null },
  { name: "Putri Ayu Ningrum", job_id: "job-seed-001", major: "S1 Teknik Komputer dan Jaringan", university: "Universitas Telkom", accreditation: "A", gpa_centi: 320, experience_months: 20, headline: "Lulusan teknik komputer dan jaringan", psikotes: null },
  // --- Human resources / HR Officer (job-seed-002), CV-13..CV-20 ---
  { name: "Nadia Kirana", job_id: "job-seed-002", major: "Psikologi", university: "Universitas Indonesia", accreditation: "A", gpa_centi: 370, experience_months: 36, headline: "Psikolog dengan fokus rekrutmen dan seleksi", psikotes: ["D", 8500] },
  { name: "Bambang Sutrisno", job_id: "job-seed-002", major: "Manajemen", university: "Universitas Gadjah Mada", accreditation: "Unggul", gpa_centi: 340, experience_months: 18, headline: "Spesialis HR dengan pengalaman pengelolaan karyawan", psikotes: ["I", 7000] },
  { name: "Ratna Sari", job_id: "job-seed-002", major: "Hukum", university: "Universitas Padjadjaran", accreditation: "B", gpa_centi: 335, experience_months: 12, headline: "Sarjana hukum dengan fokus hubungan industrial", psikotes: ["S", 5000] },
  { name: "Agus Salim", job_id: "job-seed-002", major: "Psikologi", university: "Universitas Diponegoro", accreditation: "A", gpa_centi: 290, experience_months: 24, headline: "Psikolog asisten rekrutmen", psikotes: null },
  { name: "Fitri Handayani", job_id: "job-seed-002", major: "Akuntansi", university: "Universitas Airlangga", accreditation: "B", gpa_centi: 350, experience_months: 12, headline: "Staf administrasi dengan latar belakang akuntansi", psikotes: null },
  { name: "Eko Prasetyo", job_id: "job-seed-002", major: "Manajemen", university: "Universitas Sebelas Maret", accreditation: "B", gpa_centi: 300, experience_months: 3, headline: "Staf HR umum dan administrasi kepegawaian", psikotes: ["C", 6500] },
  { name: "Sri Wahyuni", job_id: "job-seed-002", major: "Hukum", university: "Universitas Hasanuddin", accreditation: "B", gpa_centi: 310, experience_months: 8, headline: "Sarjana hukum untuk fungsi HR dan kepatuhan", psikotes: ["D", 3500] },
  { name: "Hadi Kurniawan", job_id: "job-seed-002", major: "Psikologi", university: "Universitas Brawijaya", accreditation: "A", gpa_centi: 355, experience_months: 30, headline: "Psikolog dengan pengalaman asesmen kandidat", psikotes: ["S", 7500] },
];

const IT_SKILLS = [
  "JavaScript", "TypeScript", "React", "Node.js", "REST API", "SQL", "Git",
  "Docker", "HTML/CSS", "Python", "Linux", "Debugging", "Unit testing", "Agile/Scrum",
];
const HR_SKILLS = [
  "Rekrutmen", "Seleksi kandidat", "Wawancara kerja", "Onboarding",
  "Administrasi HR", "BPJS Kesehatan dan Ketenagakerjaan", "Microsoft Excel",
  "Komunikasi", "Dokumentasi SOP", "Penilaian kinerja", "Orientasi karyawan",
];
const STREETS = [
  "Jl. Merdeka", "Jl. Sudirman", "Jl. Kenanga", "Jl. Melati",
  "Jl. Gatot Subroto", "Jl. Diponegoro", "Jl. Ahmad Yani", "Jl. Cendana",
];
const CITIES = [
  "Jakarta Selatan", "Jakarta Timur", "Depok", "Bekasi",
  "Tangerang", "Jakarta Barat", "Jakarta Utara", "Bogor",
];
const SOURCE_CYCLE = ["Web Karir", "LinkedIn", "Jobstreet", "Web Karir", "Lainnya"];

function accreditationRank(value) {
  const normalized = String(value || "").trim().toLowerCase();
  if (normalized === "unggul" || normalized === "a") return 3;
  if (normalized === "b") return 2;
  if (normalized === "c") return 1;
  return 0;
}

function computeFadExpected(application, job) {
  const fad = job.fad;
  const candidateMajor = String(application.major || "").toLowerCase();
  const majorOk = (fad.required_majors || []).some((required) =>
    candidateMajor.includes(String(required).toLowerCase()),
  );
  const gpaOk = application.gpa_centi !== null
    && application.gpa_centi !== undefined
    && application.gpa_centi >= fad.min_gpa_centi;
  const accreditationOk = accreditationRank(application.accreditation) >= accreditationRank(fad.min_accreditation);
  const experienceOk = Number(application.experience_months || 0) >= fad.min_experience_months;
  return {
    eligible: Boolean(majorOk && gpaOk && accreditationOk && experienceOk),
    major_ok: majorOk,
    gpa_ok: gpaOk,
    accreditation_ok: accreditationOk,
    experience_ok: experienceOk,
  };
}

function isDckComplete(application) {
  // DCK completeness for this harness: phone, address, and GPA all present.
  return Boolean(
    String(application.phone || "").trim()
    && String(application.address || "").trim()
    && application.gpa_centi !== null
    && application.gpa_centi !== undefined,
  );
}

function experienceNarrative(def) {
  const months = def.experience_months;
  if (def.job_id === "job-seed-001") {
    if (months === 0) {
      return "Belum memiliki pengalaman kerja formal; berpengalaman mengerjakan proyek perkuliahan dan magang di bidang pengembangan perangkat lunak.";
    }
    return `Bekerja dalam tim pengembang selama ${months} bulan pengalaman: membangun dan memelihara fitur aplikasi web, memperbaiki bug, menulis unit test, serta berkolaborasi menggunakan Git dan REST API.`;
  }
  if (months === 0) {
    return "Belum memiliki pengalaman kerja formal; berpengalaman dalam kegiatan organisasi kampus terkait pengelolaan anggota dan administrasi.";
  }
  return `Menangani rekrutmen dan seleksi selama ${months} bulan pengalaman: menyusun kebutuhan posisi, menyaring CV, menjadwalkan wawancara, membantu onboarding karyawan baru, dan mengadministrasikan dokumen HR.`;
}

function buildCvText(def, fields) {
  const ipk = def.gpa_centi === null ? "-" : (def.gpa_centi / 100).toFixed(2);
  const lines = [
    "DATA CONTOH — SINTETIS (bukan orang nyata)",
    `Nama: ${def.name}`,
    `Email: ${fields.email}`,
    `Telepon: ${fields.phone || "-"}`,
    `Alamat: ${fields.address || "-"}`,
    `Headline: ${def.headline}`,
    "",
    "Ringkasan",
    def.headline,
    "",
    "Pendidikan",
    `Jurusan: ${def.major}`,
    `Universitas: ${def.university}`,
    `Akreditasi: ${def.accreditation}`,
    `IPK: ${ipk}`,
    `S1 ${def.major}, ${def.university} (Akreditasi ${def.accreditation}), IPK ${ipk}/4.00.`,
    "",
    "Pengalaman",
    `Pengalaman: ${def.experience_months} bulan`,
    `- ${experienceNarrative(def)}`,
    "",
    "Keahlian",
    `- ${fields.skills.join(", ")}`,
    "",
  ];
  return lines.join("\n");
}

function main() {
  fs.mkdirSync(cvsDir, { recursive: true });

  const jobPath = path.join(seedDir, "jobs.json");
  fs.writeFileSync(jobPath, `${JSON.stringify(JOBS, null, 2)}\n`, "utf8");

  const applications = [];
  const expected = [];

  CANDIDATE_DEFS.forEach((def, index) => {
    const n = index + 1;
    const externalId = `WEB-${String(n).padStart(4, "0")}`;
    const cvFilename = `CV-${String(n).padStart(2, "0")}.txt`;

    const generatedPhone = `0812-${String(randInt(0, 9999)).padStart(4, "0")}-${String(randInt(0, 9999)).padStart(4, "0")}`;
    const generatedAddress = `${pick(STREETS)} No. ${randInt(1, 200)}, ${pick(CITIES)}`;
    const skills = pickSkills(def.job_id === "job-seed-001" ? IT_SKILLS : HR_SKILLS, 6);

    const emailSlug = def.name.toLowerCase().replace(/\s+/g, ".");
    const fields = {
      email: `${emailSlug}${String(n).padStart(2, "0")}@example.com`,
      phone: def.missingPhone ? "" : generatedPhone,
      address: def.missingAddress ? "" : generatedAddress,
      skills,
    };

    const cvText = buildCvText(def, fields);
    fs.writeFileSync(path.join(cvsDir, cvFilename), cvText, "utf8");

    const psikotes = def.psikotes
      ? {
          source: "web_simulation",
          dominant_bucket: def.psikotes[0],
          aptitude_bp: def.psikotes[1],
          passed_standard: def.psikotes[1] >= 6000,
          external_ref: `${externalId}-psikotes`,
        }
      : null;

    const application = {
      external_id: externalId,
      job_id: def.job_id,
      job_title: jobsById.get(def.job_id).title,
      full_name: def.name,
      email: fields.email,
      phone: fields.phone,
      source: SOURCE_CYCLE[index % SOURCE_CYCLE.length],
      major: def.major,
      university: def.university,
      accreditation: def.accreditation,
      gpa_centi: def.gpa_centi,
      experience_months: def.experience_months,
      address: fields.address,
      headline: def.headline,
      cv_filename: cvFilename,
      cv_text: cvText,
      consent: true,
      submitted_at: new Date(Date.UTC(2026, 0, 5, 2, 0, 0) + index * 86400000).toISOString(),
      psikotes,
    };
    applications.push(application);

    expected.push({
      external_id: externalId,
      job_id: def.job_id,
      fad_expected: computeFadExpected(application, jobsById.get(def.job_id)),
      dck_complete: isDckComplete(application),
      psikotes_passed_expected: psikotes ? psikotes.passed_standard : null,
    });
  });

  const applicationsExport = {
    format: "hragents-web-applications/1",
    exported_at: "2026-02-01T00:00:00.000Z",
    applications,
  };
  fs.writeFileSync(
    path.join(seedDir, "seed-applications.json"),
    `${JSON.stringify(applicationsExport, null, 2)}\n`,
    "utf8",
  );
  fs.writeFileSync(
    path.join(seedDir, "seed-expected.json"),
    `${JSON.stringify(expected, null, 2)}\n`,
    "utf8",
  );

  const withPsikotes = applications.filter((app) => app.psikotes);
  const psikotesPass = withPsikotes.filter((app) => app.psikotes.passed_standard).length;
  const psikotesFail = withPsikotes.length - psikotesPass;
  const eligible = expected.filter((row) => row.fad_expected.eligible).length;
  const dckIncomplete = expected.filter((row) => !row.dck_complete).map((row) => row.external_id);
  const countWhere = (predicate) => expected.filter(predicate).length;

  console.log(`Wrote ${jobPath} (2 jobs)`);
  console.log(`Wrote ${CANDIDATE_DEFS.length} CV files to ${cvsDir} (CV-01.txt .. CV-20.txt)`);
  console.log(`Wrote seed/seed-applications.json (${applications.length} applications)`);
  console.log(`Wrote seed/seed-expected.json (${expected.length} candidates)`);
  console.log(
    `Summary: psikotes present=${withPsikotes.length} pass=${psikotesPass} fail=${psikotesFail} `
    + `null=${applications.length - withPsikotes.length}; `
    + `FAD eligible=${eligible} ineligible=${expected.length - eligible}; `
    + `major fail=${countWhere((r) => !r.fad_expected.major_ok)} `
    + `gpa fail=${countWhere((r) => !r.fad_expected.gpa_ok)} `
    + `accreditation fail=${countWhere((r) => !r.fad_expected.accreditation_ok)} `
    + `experience fail=${countWhere((r) => !r.fad_expected.experience_ok)}; `
    + `boundary GPA==300=${countWhere((r) => applications.find((a) => a.external_id === r.external_id)?.gpa_centi === 300)}; `
    + `DCK incomplete=${dckIncomplete.length} [${dckIncomplete.join(", ")}]`,
  );
}

main();
