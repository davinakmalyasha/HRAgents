// career-web test harness — frontend (Bahasa Indonesia). No external dependencies.
// Public flow: home (jobs) -> job detail -> "Lamar" reveals the application
// form. Candidate accounts power profile, application tracking and the
// psikotes; CV uploads are transcribed server-side (txt + PDF text layer)
// and only ever fill forms after the candidate reviews the proposal.
"use strict";

const DISC_QUESTIONS = [
  { prompt: "Dalam tim, saya lebih terlihat sebagai:", options: [{ label: "Tegas", bucket: "D" }, { label: "Ramah", bucket: "I" }] },
  { prompt: "Saat memeriksa pekerjaan, saya cenderung:", options: [{ label: "Teliti", bucket: "C" }, { label: "Tenang", bucket: "S" }] },
  { prompt: "Ketika harus memilih, saya:", options: [{ label: "Berani mengambil keputusan", bucket: "D" }, { label: "Sistematis", bucket: "C" }] },
  { prompt: "Dalam percakapan, saya:", options: [{ label: "Antusias", bucket: "I" }, { label: "Sabar", bucket: "S" }] },
  { prompt: "Tempo kerja saya:", options: [{ label: "Cepat bertindak", bucket: "D" }, { label: "Menyenangkan bagi orang lain", bucket: "I" }] },
  { prompt: "Di tempat kerja, saya dikenal:", options: [{ label: "Teratur", bucket: "C" }, { label: "Konsisten", bucket: "S" }] },
  { prompt: "Saat menghadapi perubahan, saya:", options: [{ label: "Stabil", bucket: "S" }, { label: "Analitis", bucket: "C" }] },
  { prompt: "Saya lebih mudah digambarkan sebagai:", options: [{ label: "Optimistis", bucket: "I" }, { label: "Berani", bucket: "D" }] },
  { prompt: "Dalam mengambil risiko, saya:", options: [{ label: "Hati-hati", bucket: "S" }, { label: "Kompetitif", bucket: "D" }] },
  { prompt: "Saat mempresentasikan ide, saya:", options: [{ label: "Persuasif", bucket: "I" }, { label: "Akurat", bucket: "C" }] },
  { prompt: "Kekuatan saya di tim adalah:", options: [{ label: "Gigih", bucket: "D" }, { label: "Setia", bucket: "S" }] },
  { prompt: "Saya lebih mengandalkan:", options: [{ label: "Logika", bucket: "C" }, { label: "Ekspresi diri", bucket: "I" }] },
];

const APTITUDE_QUESTIONS = [
  { sequence: [2, 4, 8, 16], answer: 32 },
  { sequence: [3, 6, 9, 12], answer: 15 },
  { sequence: [5, 10, 20, 40], answer: 80 },
  { sequence: [100, 90, 80, 70], answer: 60 },
  { sequence: [7, 14, 28, 56], answer: 112 },
];

const PROFILE_FIELDS = [
  ["full_name", "Nama lengkap"],
  ["email", "Email"],
  ["phone", "Telepon"],
  ["major", "Jurusan"],
  ["university", "Universitas"],
  ["accreditation", "Akreditasi"],
  ["gpa", "IPK"],
  ["experience_months", "Pengalaman (bulan)"],
  ["address", "Alamat"],
  ["headline", "Headline singkat"],
];

let jobsById = new Map();
let jobsLoaded = false;
let jobsLoading = false;
let currentJobClosed = false;
let myApplications = [];
let applicationsFilter = "all";
let me = null; // public account or null
let cvText = "";
let cvFilename = "";
let cvParser = "";
let psikotesRendered = false;

function $(id) {
  return document.getElementById(id);
}

function setMessage(element, text, kind) {
  if (!element) return;
  element.textContent = text || "";
  element.className = kind ? `message ${kind}` : "message";
}

function formatGpaCenti(centi) {
  if (centi === null || centi === undefined) return "-";
  return (Number(centi) / 100).toFixed(2);
}

function formatDate(iso) {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? "-" : date.toLocaleDateString("id-ID", { day: "numeric", month: "short", year: "numeric" });
}

function prefersReducedMotion() {
  return typeof window.matchMedia === "function"
    && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function todayLocalISO() {
  const now = new Date();
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return `${now.getFullYear()}-${month}-${day}`;
}

// expires_on may be a date ("YYYY-MM-DD") or a full ISO datetime; only the
// calendar date matters for the open/closed decision.
function expiryISODate(jobOrValue) {
  const raw = jobOrValue && typeof jobOrValue === "object" ? jobOrValue.expires_on : jobOrValue;
  if (!raw) return "";
  const text = String(raw).trim();
  const match = /^(\d{4})-(\d{2})-(\d{2})/.exec(text);
  if (match) return `${match[1]}-${match[2]}-${match[3]}`;
  const parsed = new Date(text);
  if (Number.isNaN(parsed.getTime())) return "";
  const month = String(parsed.getMonth() + 1).padStart(2, "0");
  const day = String(parsed.getDate()).padStart(2, "0");
  return `${parsed.getFullYear()}-${month}-${day}`;
}

function formatExpiryDate(jobOrValue) {
  const iso = expiryISODate(jobOrValue);
  if (!iso) return "-";
  const [year, month, day] = iso.split("-").map(Number);
  const date = new Date(year, month - 1, day);
  return Number.isNaN(date.getTime()) ? "-" : date.toLocaleDateString("id-ID", { day: "numeric", month: "short", year: "numeric" });
}

function isJobClosed(job) {
  const expiry = expiryISODate(job);
  return Boolean(expiry && expiry < todayLocalISO());
}

function toCount(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

function toPct(value) {
  const num = Number(value);
  if (!Number.isFinite(num)) return 0;
  return Math.max(0, Math.min(100, Math.round(num)));
}

async function fetchJson(url, options) {
  const response = await fetch(url, options);
  const body = await response.json().catch(() => ({}));
  if (!response.ok) {
    const err = new Error(body.error || `HTTP ${response.status}`);
    err.status = response.status;
    throw err;
  }
  return body;
}

// ---------------------------------------------------------------------------
// Routing + auth chrome
// ---------------------------------------------------------------------------

function routeName() {
  const path = window.location.pathname;
  if (path === "/" || path === "/index.html") return "home";
  if (path.startsWith("/jobs/")) return "job";
  if (path === "/login") return "login";
  if (path === "/register") return "register";
  if (path === "/dashboard") return "dashboard";
  if (path === "/profile") return "profile";
  if (path === "/my-applications") return "applications";
  if (path === "/psikotes") return "psikotes";
  return "home";
}

function showView(name) {
  document.querySelectorAll("[data-view]").forEach((section) => {
    section.hidden = section.getAttribute("data-view") !== name;
  });
  applyNavCurrent();
}

function applyNavCurrent() {
  const routeMap = {
    home: "home",
    job: "home",
    dashboard: "dashboard",
    profile: "profile",
    applications: "applications",
    psikotes: "psikotes",
    login: "login",
    register: "register",
  };
  const current = routeMap[routeName()] || "home";
  document.querySelectorAll(".site-nav a[data-route]").forEach((link) => {
    if (link.getAttribute("data-route") === current) {
      link.setAttribute("aria-current", "page");
    } else {
      link.removeAttribute("aria-current");
    }
  });
}

function storeNextFromLink(event) {
  const link = event.currentTarget;
  const next = link.getAttribute("data-next");
  if (next) sessionStorage.setItem("cw_next", next);
}

function consumeNext(fallback) {
  const next = sessionStorage.getItem("cw_next");
  sessionStorage.removeItem("cw_next");
  return next && next.startsWith("/") && !next.startsWith("//") ? next : fallback;
}

function renderAuthNav() {
  const nav = $("authNav");
  nav.textContent = "";
  if (!me) {
    const login = document.createElement("a");
    login.href = "/login";
    login.textContent = "Masuk";
    login.className = "btn ghost small";
    login.setAttribute("data-route", "login");
    const register = document.createElement("a");
    register.href = "/register";
    register.textContent = "Daftar";
    register.className = "btn small";
    register.setAttribute("data-route", "register");
    nav.append(login, document.createTextNode(" "), register);
    applyNavCurrent();
    return;
  }
  const dashboard = document.createElement("a");
  dashboard.href = "/dashboard";
  dashboard.textContent = "Dashboard";
  dashboard.setAttribute("data-route", "dashboard");
  const name = document.createElement("a");
  name.href = "/profile";
  name.textContent = me.profile.full_name || me.email;
  name.className = "nav-user";
  name.setAttribute("data-route", "profile");
  const apps = document.createElement("a");
  apps.href = "/my-applications";
  apps.textContent = "Lamaran Saya";
  apps.setAttribute("data-route", "applications");
  const test = document.createElement("a");
  test.href = "/psikotes";
  test.textContent = "Psikotes";
  test.setAttribute("data-route", "psikotes");
  const logout = document.createElement("button");
  logout.type = "button";
  logout.textContent = "Keluar";
  logout.className = "btn ghost small";
  logout.addEventListener("click", handleLogout);
  nav.append(dashboard, name, apps, test, logout);
  applyNavCurrent();
}

async function loadMe() {
  try {
    const body = await fetchJson("/api/auth/me");
    me = body.account || null;
  } catch {
    me = null;
  }
  renderAuthNav();
  return me;
}

async function handleLogout() {
  try {
    await fetchJson("/api/auth/logout", { method: "POST" });
  } catch {
    // Even if the call fails, drop local state and go home.
  }
  me = null;
  renderAuthNav();
  window.location.href = "/";
}

// ---------------------------------------------------------------------------
// Home: job list with search/filter + states
// ---------------------------------------------------------------------------

function fadParts(job) {
  if (!job.fad) return [];
  const fad = job.fad;
  return [
    `IPK minimum ${formatGpaCenti(fad.min_gpa_centi)}`,
    Array.isArray(fad.required_majors) && fad.required_majors.length ? `Jurusan: ${fad.required_majors.join(", ")}` : "",
    `Pengalaman minimum ${fad.min_experience_months ?? 0} bulan`,
    fad.min_accreditation ? `Akreditasi minimum ${fad.min_accreditation}` : "",
  ].filter(Boolean);
}

function jobMatches(job) {
  const search = $("jobSearch").value.trim().toLowerCase();
  const location = $("filterLocation").value;
  const type = $("filterType").value;
  if (location && job.location !== location) return false;
  if (type && job.employment_type !== type) return false;
  if (!search) return true;
  const haystack = [job.title, job.org_unit, job.location, job.employment_type, job.description]
    .filter(Boolean).join(" ").toLowerCase();
  return haystack.includes(search);
}

function compareText(a, b) {
  return String(a || "").localeCompare(String(b || ""), "id", { sensitivity: "base" });
}

function sortedJobs(list) {
  const mode = $("sortJobs") ? $("sortJobs").value : "title-asc";
  const byTitle = (a, b) => compareText(a.title, b.title) || compareText(a.location, b.location);
  const byLocation = (a, b) => compareText(a.location, b.location) || compareText(a.title, b.title);
  return [...list].sort(mode === "location-asc" ? byLocation : byTitle);
}

function updateHeroStats() {
  const openCountEl = $("heroOpenJobsCount");
  const locationCountEl = $("heroLocationCount");
  if (!openCountEl && !locationCountEl) return;
  if (!jobsLoaded) {
    const placeholder = jobsLoading ? "…" : "—";
    if (openCountEl) openCountEl.textContent = placeholder;
    if (locationCountEl) locationCountEl.textContent = placeholder;
    return;
  }
  const openJobs = [...jobsById.values()].filter((job) => !isJobClosed(job));
  if (openCountEl) openCountEl.textContent = String(openJobs.length);
  if (locationCountEl) {
    const locations = new Set(openJobs.map((job) => job.location).filter(Boolean));
    locationCountEl.textContent = String(locations.size);
  }
}

function renderJobSkeletons(count = 6) {
  const container = $("jobs");
  if (!container) return;
  container.textContent = "";
  container.setAttribute("aria-busy", "true");
  container.setAttribute("aria-label", "Memuat lowongan");
  for (let i = 0; i < count; i += 1) {
    const card = document.createElement("article");
    card.className = "job-card skeleton-card";
    card.setAttribute("aria-hidden", "true");
    ["skeleton-title", "skeleton-line", "skeleton-line short", "skeleton-btn"].forEach((cls) => {
      const bar = document.createElement("div");
      bar.className = `skeleton ${cls}`;
      card.appendChild(bar);
    });
    container.appendChild(card);
  }
}

function renderJobs() {
  const container = $("jobs");
  const status = $("jobsStatus");
  const empty = $("jobsEmpty");
  const errorBox = $("jobsError");
  errorBox.hidden = true;

  if (!jobsLoaded) {
    status.textContent = "Memuat lowongan…";
    updateHeroStats();
    return;
  }

  container.textContent = "";
  container.setAttribute("aria-busy", "false");
  container.removeAttribute("aria-label");

  const visible = sortedJobs([...jobsById.values()].filter(jobMatches));
  status.textContent = jobsById.size === 0
    ? "Belum ada lowongan yang tersedia."
    : visible.length === jobsById.size
      ? `Menampilkan ${visible.length} lowongan`
      : `Menampilkan ${visible.length} dari ${jobsById.size} lowongan`;

  empty.hidden = visible.length > 0;
  if (visible.length === 0) {
    const emptyTitle = $("jobsEmptyTitle");
    const emptyText = $("jobsEmptyText");
    const clearBtn = $("clearFiltersBtn");
    if (jobsById.size === 0) {
      if (emptyTitle) emptyTitle.textContent = "Belum ada lowongan tersedia";
      if (emptyText) emptyText.textContent = "Lowongan baru akan muncul di sini. Silakan kunjungi lagi nanti.";
      if (clearBtn) clearBtn.hidden = true;
    } else {
      if (emptyTitle) emptyTitle.textContent = "Tidak ada lowongan yang cocok";
      if (emptyText) emptyText.textContent = "Coba ubah kata kunci atau filter di atas.";
      if (clearBtn) clearBtn.hidden = false;
    }
  }

  updateHeroStats();

  visible.forEach((job) => {
    const closed = isJobClosed(job);
    const card = document.createElement("article");
    card.className = closed ? "job-card is-closed" : "job-card";

    const title = document.createElement("h3");
    const titleLink = document.createElement("a");
    titleLink.href = `/jobs/${encodeURIComponent(job.id)}`;
    titleLink.textContent = job.title;
    title.appendChild(titleLink);
    card.appendChild(title);

    if (closed) {
      const badgeLine = document.createElement("p");
      badgeLine.className = "closed-line";
      const badge = document.createElement("span");
      badge.className = "badge closed";
      const icon = document.createElement("span");
      icon.setAttribute("aria-hidden", "true");
      icon.textContent = "⛔";
      badge.append(icon, document.createTextNode(" Lowongan ditutup"));
      badgeLine.appendChild(badge);
      card.appendChild(badgeLine);
    }

    const meta = document.createElement("ul");
    meta.className = "job-meta";
    [
      job.org_unit ? `Unit: ${job.org_unit}` : "",
      job.location ? `Lokasi: ${job.location}` : "",
      job.employment_type ? `Jenis: ${job.employment_type}` : "",
      job.expires_on ? `Berakhir pada ${formatExpiryDate(job)}` : "",
    ].filter(Boolean).forEach((line) => {
      const item = document.createElement("li");
      item.textContent = line;
      meta.appendChild(item);
    });
    card.appendChild(meta);

    if (job.description) {
      const desc = document.createElement("p");
      desc.className = "job-desc";
      desc.textContent = job.description;
      card.appendChild(desc);
    }

    const parts = fadParts(job);
    if (parts.length) {
      const fad = document.createElement("p");
      fad.className = "fad-line";
      fad.textContent = parts.join(" · ");
      card.appendChild(fad);
    }

    if (closed) {
      const apply = document.createElement("button");
      apply.type = "button";
      apply.className = "btn";
      apply.textContent = "Lowongan ditutup";
      apply.disabled = true;
      card.appendChild(apply);
    } else {
      const apply = document.createElement("a");
      apply.href = `/jobs/${encodeURIComponent(job.id)}`;
      apply.className = "btn";
      apply.textContent = "Lamar Posisi Ini";
      card.appendChild(apply);
    }

    container.appendChild(card);
  });
}

function populateFilters(jobs) {
  const fill = (select, values) => {
    const current = select.value;
    select.textContent = "";
    const all = document.createElement("option");
    all.value = "";
    all.textContent = "Semua";
    select.appendChild(all);
    [...new Set(values.filter(Boolean))].sort().forEach((value) => {
      const option = document.createElement("option");
      option.value = value;
      option.textContent = value;
      select.appendChild(option);
    });
    select.value = current && [...select.options].some((o) => o.value === current) ? current : "";
  };
  fill($("filterLocation"), jobs.map((job) => job.location));
  fill($("filterType"), jobs.map((job) => job.employment_type));
  const loc = $("filterLocation");
  const typ = $("filterType");
  if (loc.options.length > 1) loc.options[0].textContent = "Semua lokasi";
  if (typ.options.length > 1) typ.options[0].textContent = "Semua jenis";
}

async function loadJobs() {
  const status = $("jobsStatus");
  const errorBox = $("jobsError");
  jobsLoading = true;
  jobsLoaded = false;
  status.textContent = "Memuat lowongan…";
  errorBox.hidden = true;
  $("jobsEmpty").hidden = true;
  updateHeroStats();
  renderJobSkeletons();
  try {
    const response = await fetch("/api/jobs");
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const jobs = await response.json();
    jobsById = new Map((Array.isArray(jobs) ? jobs : []).map((job) => [job.id, job]));
    jobsLoaded = true;
    populateFilters([...jobsById.values()]);
    renderJobs();
  } catch (err) {
    jobsById = new Map();
    jobsLoaded = false;
    jobsLoading = false;
    status.textContent = "";
    const container = $("jobs");
    container.textContent = "";
    container.setAttribute("aria-busy", "false");
    container.removeAttribute("aria-label");
    $("jobsEmpty").hidden = true;
    $("jobsErrorText").textContent = `Gagal memuat lowongan: ${err.message}`;
    errorBox.hidden = false;
    updateHeroStats();
  } finally {
    jobsLoading = false;
  }
}

// ---------------------------------------------------------------------------
// Job detail + application form
// ---------------------------------------------------------------------------

function fillApplicationFromProfile() {
  if (!me) return;
  const profile = me.profile;
  const map = {
    full_name: profile.full_name,
    email: profile.email,
    phone: profile.phone,
    major: profile.major,
    university: profile.university,
    accreditation: profile.accreditation,
    address: profile.address,
    headline: profile.headline,
  };
  for (const [id, value] of Object.entries(map)) {
    const input = $(id);
    if (input && value) input.value = value;
  }
  if (profile.gpa !== null && profile.gpa !== undefined) $("gpa").value = profile.gpa;
  if (profile.experience_months) $("experience_months").value = profile.experience_months;
}

async function loadJobDetail(jobId) {
  const errorBox = $("jobDetailError");
  const body = $("jobDetailBody");
  errorBox.hidden = true;
  body.hidden = true;
  $("applySection").hidden = true;
  try {
    const response = await fetch(`/api/jobs/${encodeURIComponent(jobId)}`);
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const job = await response.json();

    document.title = `${job.title} — Karir Perusahaan Contoh`;
    $("jobDetailTitle").textContent = job.title;

    const meta = $("jobDetailMeta");
    meta.textContent = "";
    [
      job.org_unit ? `Unit: ${job.org_unit}` : "",
      job.location ? `Lokasi: ${job.location}` : "",
      job.employment_type ? `Jenis: ${job.employment_type}` : "",
      job.expires_on ? `Berakhir pada ${formatExpiryDate(job)}` : "",
    ].filter(Boolean).forEach((line) => {
      const item = document.createElement("li");
      item.textContent = line;
      meta.appendChild(item);
    });

    const closed = isJobClosed(job);
    currentJobClosed = closed;
    const closedNote = $("jobDetailClosed");
    if (closedNote) {
      closedNote.hidden = !closed;
      if (closed) {
        $("jobDetailClosedText").textContent = job.expires_on
          ? `Lowongan ini berakhir pada ${formatExpiryDate(job)} dan tidak lagi menerima lamaran.`
          : "Lowongan ini tidak lagi menerima lamaran.";
      }
    }
    const applyNowBtn = $("applyNowBtn");
    applyNowBtn.disabled = closed;
    applyNowBtn.textContent = closed ? "Lowongan Ditutup" : "Lamar";
    const applyNowHint = $("applyNowHint");
    if (applyNowHint) {
      applyNowHint.textContent = closed
        ? (job.expires_on
          ? `Lowongan ini berakhir pada ${formatExpiryDate(job)} dan tidak lagi menerima lamaran.`
          : "Lowongan ini tidak lagi menerima lamaran.")
        : "Klik untuk menampilkan formulir lamaran.";
    }
    if (closed) $("applySection").hidden = true;

    $("jobDetailDesc").textContent = job.description || "";

    const reqList = $("jobDetailRequirements");
    reqList.textContent = "";
    const parts = fadParts(job);
    if (parts.length) {
      parts.forEach((part) => {
        const item = document.createElement("li");
        item.textContent = part;
        reqList.appendChild(item);
      });
    } else {
      const item = document.createElement("li");
      item.textContent = "Tidak ada persyaratan khusus yang tercantum.";
      reqList.appendChild(item);
    }

    const summary = $("jobSummary");
    summary.textContent = "";
    [
      ["Posisi", job.title],
      ["Unit", job.org_unit],
      ["Lokasi", job.location],
      ["Jenis", job.employment_type],
      ["Kode lowongan", job.id],
      ["Berakhir pada", job.expires_on ? formatExpiryDate(job) : ""],
    ].filter(([, value]) => value).forEach(([label, value]) => {
      const dt = document.createElement("dt");
      dt.textContent = label;
      const dd = document.createElement("dd");
      dd.textContent = value;
      summary.append(dt, dd);
    });

    $("job_id").value = job.id;
    $("applyJobTitle").textContent = job.title;
    $("applyHintSignedIn").hidden = !me;
    if (me) $("applyHintName").textContent = me.profile.full_name || me.email;
    fillApplicationFromProfile();
    body.hidden = false;
  } catch {
    currentJobClosed = false;
    errorBox.hidden = false;
  }
}

// ---------------------------------------------------------------------------
// CV transcription shared by apply form + profile (same server endpoint)
// ---------------------------------------------------------------------------

function readFileAsArrayBuffer(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(reader.error || new Error("gagal membaca berkas"));
    reader.readAsArrayBuffer(file);
  });
}

function readFileAsText(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(reader.error || new Error("gagal membaca berkas"));
    reader.readAsText(file);
  });
}

function arrayBufferToBase64(buffer) {
  const bytes = new Uint8Array(buffer);
  let binary = "";
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + CHUNK));
  }
  return btoa(binary);
}

async function transcribeCv(file) {
  const ext = (file.name.split(".").pop() || "").toLowerCase();
  const payload = { filename: file.name };
  if (ext === "pdf") {
    payload.cv_base64 = arrayBufferToBase64(await readFileAsArrayBuffer(file));
  } else {
    payload.cv_text = await readFileAsText(file);
  }
  return fetchJson("/api/cv/extract", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(payload),
  });
}

function fieldLabel(field) {
  const found = PROFILE_FIELDS.find(([key]) => key === field);
  return found ? found[1] : field;
}

function formatFieldValue(field, value) {
  if (field === "gpa") return Number(value).toFixed(2);
  return String(value);
}

// Render a review panel; onApply receives the found fields. Nothing is
// written into any form until the candidate presses "Terapkan".
function renderAutofillPreview(container, fields, onApply) {
  container.textContent = "";
  container.hidden = false;
  const keys = Object.keys(fields || {});
  const heading = document.createElement("p");
  heading.className = "hint";
  heading.textContent = keys.length
    ? `Transkripsi CV menemukan ${keys.length} bidang — tinjau sebelum menerapkan:`
    : "Transkripsi CV tidak menemukan bidang profil yang dikenali. Isi formulir secara manual.";
  container.appendChild(heading);
  if (!keys.length) return;

  const list = document.createElement("dl");
  list.className = "autofill-list";
  keys.forEach((key) => {
    const dt = document.createElement("dt");
    dt.textContent = fieldLabel(key);
    const dd = document.createElement("dd");
    dd.textContent = formatFieldValue(key, fields[key]);
    list.append(dt, dd);
  });
  container.appendChild(list);

  const actions = document.createElement("div");
  actions.className = "row-actions";
  const applyBtn = document.createElement("button");
  applyBtn.type = "button";
  applyBtn.className = "btn small";
  applyBtn.textContent = "Terapkan ke formulir";
  applyBtn.addEventListener("click", () => {
    onApply(fields);
    container.hidden = true;
  });
  const cancelBtn = document.createElement("button");
  cancelBtn.type = "button";
  cancelBtn.className = "btn ghost small";
  cancelBtn.textContent = "Batalkan";
  cancelBtn.addEventListener("click", () => {
    container.hidden = true;
  });
  actions.append(applyBtn, cancelBtn);
  container.appendChild(actions);
}

function applyFieldsToForm(fields, prefix) {
  for (const [key] of PROFILE_FIELDS) {
    if (!(key in fields)) continue;
    const input = $(`${prefix}${key}`);
    if (input) input.value = fields[key];
  }
  if (prefix === "pf_") updateProfileCompleteness();
}

async function handleApplyCvChange(event) {
  const info = $("cvFileInfo");
  const file = event.target.files && event.target.files[0] ? event.target.files[0] : null;
  cvText = "";
  cvFilename = "";
  cvParser = "";
  $("applyAutofillPreview").hidden = true;
  $("applyAutofillBtn").hidden = true;
  if (!file) {
    info.textContent = "";
    return;
  }
  const autofillBtn = $("applyAutofillBtn");
  autofillBtn.hidden = false;
  autofillBtn.onclick = async () => {
    autofillBtn.disabled = true;
    info.textContent = "Ment transkripsikan CV…";
    try {
      const result = await transcribeCv(file);
      cvText = result.cv_text || "";
      cvFilename = file.name;
      cvParser = result.parser || "";
      info.textContent = `Berkas terpilih: ${file.name} — ${result.char_count} karakter terbaca (${result.parser === "pdf-minimal" ? "teks PDF" : "teks"}).`;
      renderAutofillPreview($("applyAutofillPreview"), result.fields, (fields) => {
        applyFieldsToForm(fields, "");
        setMessage($("formMessage"), "Isian dari CV diterapkan — silakan periksa dan lengkapi sebelum mengirim.", "ok");
      });
    } catch (err) {
      info.textContent = `Gagal mentranskripsikan CV: ${err.message}`;
    } finally {
      autofillBtn.disabled = false;
    }
  };
  info.textContent = `Berkas terpilih: ${file.name}. Klik “Isi formulir dari CV ini” untuk mentranskripsikan, atau langsung kirim.`;
}

async function handleApplySubmit(event) {
  event.preventDefault();
  const message = $("formMessage");
  setMessage(message, "", "");

  const jobId = $("job_id").value.trim();
  const fullName = $("full_name").value.trim();
  const email = $("email").value.trim();
  const consent = $("consent").checked;
  const fileInput = $("cv_file");
  const file = fileInput.files && fileInput.files[0] ? fileInput.files[0] : null;

  if (!jobId) return setMessage(message, "Posisi lamaran tidak diketahui. Kembali ke daftar lowongan lalu pilih “Lamar Posisi Ini”.", "error");
  if (currentJobClosed) return setMessage(message, "Lowongan ini sudah ditutup dan tidak lagi menerima lamaran. Silakan lihat lowongan lain yang masih terbuka.", "error");
  if (!fullName) return setMessage(message, "Nama lengkap wajib diisi.", "error");
  if (!email) return setMessage(message, "Email wajib diisi.", "error");
  if (!file) return setMessage(message, "Unggah berkas CV (.txt atau .pdf) terlebih dahulu.", "error");
  if (!consent) return setMessage(message, "Persetujuan pemrosesan data wajib dicentang.", "error");

  try {
    if (!cvText || cvFilename !== file.name) {
      const result = await transcribeCv(file);
      cvText = result.cv_text || "";
      cvFilename = file.name;
      cvParser = result.parser || "";
    }
  } catch (err) {
    return setMessage(message, `Gagal membaca berkas CV: ${err.message}`, "error");
  }
  if (!cvText.trim()) {
    return setMessage(message, "Isi teks CV kosong atau tidak dapat dibaca. Untuk PDF hasil pindai, gunakan berkas .txt.", "error");
  }

  const gpaRaw = $("gpa").value;
  const experienceRaw = $("experience_months").value;

  const payload = {
    job_id: jobId,
    full_name: fullName,
    email,
    phone: $("phone").value.trim(),
    major: $("major").value.trim(),
    university: $("university").value.trim(),
    accreditation: $("accreditation").value,
    gpa: gpaRaw === "" ? null : Number(gpaRaw),
    experience_months: experienceRaw === "" ? 0 : Number.parseInt(experienceRaw, 10),
    address: $("address").value.trim(),
    headline: $("headline").value.trim(),
    source: $("source").value,
    cv_filename: cvFilename,
    cv_text: cvText,
    consent: true,
  };

  const button = $("submitButton");
  button.disabled = true;
  try {
    const result = await fetchJson("/api/apply", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    const externalId = result.external_id || result.id || "";
    setMessage(message, `Lamaran terkirim. ID lamaran Anda: ${externalId}`, "ok");

    const success = $("applySuccess");
    success.textContent = "";
    success.hidden = false;
    const title = document.createElement("h3");
    title.textContent = "Langkah berikutnya: psikotes";
    const bodyText = document.createElement("p");
    if (me) {
      bodyText.textContent = `Terima kasih, ${fullName}. Lamaran ${externalId} tercatat pada akun Anda. Kerjakan psikotes simulasi agar hasilnya melekat pada lamaran ini.`;
      const link = document.createElement("a");
      link.href = `/psikotes?application=${encodeURIComponent(externalId)}`;
      link.className = "btn";
      link.textContent = "Kerjakan Psikotes";
      success.append(title, bodyText, link);
    } else {
      bodyText.textContent = `Terima kasih, ${fullName}. Lamaran ${externalId} tercatat. Psikotes dikerjakan setelah masuk — daftar/masuk dengan email yang sama agar lamaran ini otomatis tertaut ke akun Anda.`;
      const login = document.createElement("a");
      login.href = "/login";
      login.className = "btn";
      login.textContent = "Masuk";
      login.setAttribute("data-next", `/psikotes?application=${externalId}`);
      login.addEventListener("click", storeNextFromLink);
      const register = document.createElement("a");
      register.href = "/register";
      register.className = "btn ghost";
      register.textContent = "Daftar akun";
      register.setAttribute("data-next", `/psikotes?application=${externalId}`);
      register.addEventListener("click", storeNextFromLink);
      success.append(title, bodyText, login, document.createTextNode(" "), register);
    }
    success.scrollIntoView({ behavior: prefersReducedMotion() ? "auto" : "smooth", block: "start" });
  } catch (err) {
    setMessage(message, `Gagal mengirim lamaran: ${err.message}`, "error");
  } finally {
    button.disabled = false;
  }
  return undefined;
}

// ---------------------------------------------------------------------------
// Login / register
// ---------------------------------------------------------------------------

async function handleLoginSubmit(event) {
  event.preventDefault();
  const message = $("loginMessage");
  setMessage(message, "", "");
  const button = $("loginSubmit");
  button.disabled = true;
  try {
    const body = await fetchJson("/api/auth/login", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        email: $("login_email").value.trim(),
        password: $("login_password").value,
      }),
    });
    me = body.account || null;
    renderAuthNav();
    window.location.href = consumeNext("/dashboard");
  } catch (err) {
    setMessage(message, err.message, "error");
  } finally {
    button.disabled = false;
  }
}

async function handleRegisterSubmit(event) {
  event.preventDefault();
  const message = $("registerMessage");
  setMessage(message, "", "");
  const password = $("reg_password").value;
  if (password.length < 8) return setMessage(message, "Kata sandi minimal 8 karakter.", "error");
  if (password !== $("reg_password_confirm").value) {
    return setMessage(message, "Konfirmasi kata sandi tidak cocok.", "error");
  }
  const button = $("registerSubmit");
  button.disabled = true;
  try {
    const body = await fetchJson("/api/auth/register", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        full_name: $("reg_full_name").value.trim(),
        email: $("reg_email").value.trim(),
        password,
      }),
    });
    me = body.account || null;
    renderAuthNav();
    window.location.href = consumeNext("/dashboard");
  } catch (err) {
    setMessage(message, err.message, "error");
  } finally {
    button.disabled = false;
  }
}

// ---------------------------------------------------------------------------
// Profile
// ---------------------------------------------------------------------------

function fillProfileForm(profile) {
  for (const [key] of PROFILE_FIELDS) {
    const input = $(`pf_${key}`);
    if (!input) continue;
    const value = profile[key];
    input.value = value === null || value === undefined ? "" : value;
  }
  updateProfileCompleteness();
}

// Client-side mirror of the server completeness weights: each of the 10
// profile fields counts equally; gpa counts when non-empty, and
// experience_months counts only when greater than zero.
function profileFieldIsFilled(key, rawValue) {
  const value = rawValue === null || rawValue === undefined ? "" : String(rawValue).trim();
  if (key === "experience_months") return Number(value) > 0;
  return value !== "";
}

function updateProfileCompleteness() {
  const fillEl = $("profileProgressFill");
  const barEl = $("profileProgressBar");
  const pctEl = $("profileCompletenessPct");
  const hintEl = $("profileMissingHint");
  if (!fillEl || !barEl || !pctEl) return;
  const missing = [];
  let filled = 0;
  for (const [key, label] of PROFILE_FIELDS) {
    const input = $(`pf_${key}`);
    const isFilled = input ? profileFieldIsFilled(key, input.value) : false;
    if (isFilled) filled += 1;
    else missing.push(label);
  }
  const pct = PROFILE_FIELDS.length ? Math.round((filled / PROFILE_FIELDS.length) * 100) : 0;
  fillEl.style.width = `${pct}%`;
  barEl.setAttribute("aria-valuenow", String(pct));
  pctEl.textContent = `${pct}%`;
  if (hintEl) {
    hintEl.textContent = missing.length
      ? `Belum terisi: ${missing.join(", ")}.`
      : `Semua ${PROFILE_FIELDS.length} bidang sudah terisi — profil lengkap.`;
  }
}

async function loadProfile() {
  $("profileNeedLogin").hidden = Boolean(me);
  $("profileForm").hidden = !me;
  if (!me) return;
  try {
    const body = await fetchJson("/api/profile");
    if (body.account) {
      me = body.account;
      renderAuthNav();
      fillProfileForm(me.profile);
    }
  } catch (err) {
    setMessage($("profileMessage"), err.message, "error");
  }
}

async function handleProfileSave(event) {
  event.preventDefault();
  const message = $("profileMessage");
  setMessage(message, "", "");
  const gpaRaw = $("pf_gpa").value;
  const experienceRaw = $("pf_experience_months").value;
  const payload = {
    full_name: $("pf_full_name").value.trim(),
    email: $("pf_email").value.trim(),
    phone: $("pf_phone").value.trim(),
    major: $("pf_major").value.trim(),
    university: $("pf_university").value.trim(),
    accreditation: $("pf_accreditation").value,
    gpa: gpaRaw === "" ? null : Number(gpaRaw),
    experience_months: experienceRaw === "" ? 0 : Number.parseInt(experienceRaw, 10),
    address: $("pf_address").value.trim(),
    headline: $("pf_headline").value.trim(),
  };
  const button = $("profileSubmit");
  button.disabled = true;
  try {
    const body = await fetchJson("/api/profile", {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    me = body.account || me;
    renderAuthNav();
    setMessage(message, "Profil tersimpan. Isian ini akan otomatis terisi pada formulir lamaran berikutnya.", "ok");
  } catch (err) {
    setMessage(message, `Gagal menyimpan profil: ${err.message}`, "error");
  } finally {
    button.disabled = false;
  }
}

async function handleProfileCvChange(event) {
  const info = $("pfCvInfo");
  const file = event.target.files && event.target.files[0] ? event.target.files[0] : null;
  $("pfAutofillPreview").hidden = true;
  if (!file) {
    info.textContent = "";
    return;
  }
  info.textContent = "Ment transkripsikan CV…";
  try {
    const result = await transcribeCv(file);
    info.textContent = `Berkas ${file.name} terbaca (${result.char_count} karakter, ${result.parser === "pdf-minimal" ? "teks PDF" : "teks"}). Tinjau hasilnya:`;
    renderAutofillPreview($("pfAutofillPreview"), result.fields, (fields) => {
      applyFieldsToForm(fields, "pf_");
      setMessage($("profileMessage"), "Usulan dari CV diterapkan ke formulir — periksa, lalu tekan “Simpan Profil”.", "ok");
    });
  } catch (err) {
    info.textContent = `Gagal mentranskripsikan CV: ${err.message}`;
  }
}

// ---------------------------------------------------------------------------
// My applications
// ---------------------------------------------------------------------------

function setApplicationsFilter(filter) {
  applicationsFilter = ["all", "pending", "done"].includes(filter) ? filter : "all";
  document.querySelectorAll("[data-app-filter]").forEach((chip) => {
    const active = chip.getAttribute("data-app-filter") === applicationsFilter;
    chip.classList.toggle("is-active", active);
    chip.setAttribute("aria-pressed", active ? "true" : "false");
  });
  renderApplications();
}

function renderApplications() {
  const list = $("applicationsList");
  if (!list) return;
  list.textContent = "";

  const filtersBox = $("applicationsFilters");
  const countEl = $("applicationsCount");
  const emptyBox = $("applicationsEmpty");
  const filteredEmptyBox = $("applicationsFilteredEmpty");

  const total = myApplications.length;
  const filtered = applicationsFilter === "pending"
    ? myApplications.filter((app) => !app.has_psikotes)
    : applicationsFilter === "done"
      ? myApplications.filter((app) => Boolean(app.has_psikotes))
      : myApplications;

  if (filtersBox) filtersBox.hidden = total === 0;
  if (emptyBox) emptyBox.hidden = total > 0;
  if (countEl) {
    countEl.textContent = total === 0
      ? ""
      : filtered.length === total
        ? `Menampilkan ${total} lamaran`
        : `Menampilkan ${filtered.length} dari ${total} lamaran`;
  }

  if (filteredEmptyBox) {
    const showFilteredEmpty = total > 0 && filtered.length === 0;
    filteredEmptyBox.hidden = !showFilteredEmpty;
    if (showFilteredEmpty) {
      const titleEl = $("applicationsFilteredEmptyTitle");
      const textEl = $("applicationsFilteredEmptyText");
      if (applicationsFilter === "pending") {
        if (titleEl) titleEl.textContent = "Tidak ada lamaran yang menunggu psikotes";
        if (textEl) textEl.textContent = "Semua lamaran Anda sudah mengerjakan psikotes. Lamaran baru yang belum psikotes akan muncul di sini.";
      } else if (applicationsFilter === "done") {
        if (titleEl) titleEl.textContent = "Belum ada psikotes yang dikerjakan";
        if (textEl) textEl.textContent = "Lamaran yang sudah mengerjakan psikotes akan muncul di sini. Kerjakan psikotes dari lamaran Anda untuk melihatnya.";
      } else {
        if (titleEl) titleEl.textContent = "Tidak ada lamaran pada filter ini";
        if (textEl) textEl.textContent = "Coba tampilkan semua lamaran.";
      }
    }
  }

  filtered.forEach((app) => {
    const card = document.createElement("article");
    card.className = "card application-card";

    const title = document.createElement("h3");
    title.textContent = app.job_title || app.job_id;
    const meta = document.createElement("p");
    meta.className = "hint";
    meta.textContent = `${app.external_id} · terkirim ${formatDate(app.submitted_at)}`;
    card.append(title, meta);

    const badge = document.createElement("p");
    if (app.has_psikotes && app.psikotes) {
      badge.innerHTML = "";
      const pill = document.createElement("span");
      pill.className = `badge ${app.psikotes.passed_standard ? "ok" : "warn"}`;
      pill.textContent = app.psikotes.passed_standard
        ? `Psikotes selesai · dominan ${app.psikotes.dominant_bucket} · memenuhi standar`
        : `Psikotes selesai · dominan ${app.psikotes.dominant_bucket} · di bawah standar simulasi`;
      badge.appendChild(pill);
    } else {
      const pill = document.createElement("span");
      pill.className = "badge neutral";
      pill.textContent = "Psikotes belum dikerjakan";
      badge.appendChild(pill);
    }
    card.appendChild(badge);

    const link = document.createElement("a");
    link.href = `/psikotes?application=${encodeURIComponent(app.external_id)}`;
    link.className = "btn";
    link.textContent = app.has_psikotes ? "Ulangi Psikotes" : "Kerjakan Psikotes";
    const cvLink = document.createElement("a");
    cvLink.href = `/api/apply/${encodeURIComponent(app.external_id)}/cv`;
    cvLink.className = "btn ghost";
    cvLink.textContent = "Unduh CV Saya";
    const actions = document.createElement("p");
    actions.className = "row-actions";
    actions.append(link, cvLink);
    card.appendChild(actions);
    list.appendChild(card);
  });
}

async function loadMyApplications() {
  $("applicationsNeedLogin").hidden = Boolean(me);
  $("applicationsEmpty").hidden = true;
  if ($("applicationsFilteredEmpty")) $("applicationsFilteredEmpty").hidden = true;
  if ($("applicationsFilters")) $("applicationsFilters").hidden = true;
  if ($("applicationsCount")) $("applicationsCount").textContent = "";
  const list = $("applicationsList");
  list.textContent = "";
  myApplications = [];
  if (!me) return;
  setMessage($("applicationsMessage"), "Memuat lamaran…", "");
  try {
    const body = await fetchJson("/api/my-applications");
    myApplications = Array.isArray(body.applications) ? body.applications : [];
    setMessage($("applicationsMessage"), "", "");
    renderApplications();
  } catch (err) {
    myApplications = [];
    renderApplications();
    $("applicationsEmpty").hidden = true;
    setMessage($("applicationsMessage"), err.message, "error");
  }
}

// ---------------------------------------------------------------------------
// Dashboard (login required; degrades gracefully if overview is unavailable)
// ---------------------------------------------------------------------------

function renderDashboard(data) {
  const payload = data && data.overview && typeof data.overview === "object" ? data.overview : data || {};
  const pct = toPct(payload.profile_completeness_pct);
  const profile = payload.profile || (me ? me.profile : {}) || {};

  const greetingName = profile.full_name || (me && me.profile ? me.profile.full_name : "") || "";
  const greeting = $("dashboardGreeting");
  if (greeting) {
    greeting.textContent = greetingName
      ? `Halo, ${greetingName} — berikut ringkasan lamaran dan psikotes Anda.`
      : "Ringkasan lamaran dan psikotes Anda.";
  }

  if ($("dashboardCompletenessPct")) $("dashboardCompletenessPct").textContent = `${pct}%`;
  const bar = $("dashboardProgressBar");
  if (bar) bar.setAttribute("aria-valuenow", String(pct));
  const fill = $("dashboardProgressFill");
  if (fill) fill.style.width = `${pct}%`;
  const completeCta = $("dashboardCompletenessCta");
  if (completeCta) {
    completeCta.hidden = pct >= 100;
    completeCta.textContent = "Lengkapi profil";
  }
  const completeDone = $("dashboardCompletenessDone");
  if (completeDone) completeDone.hidden = pct < 100;

  if ($("dashboardApplicationsTotal")) {
    $("dashboardApplicationsTotal").textContent = String(toCount(payload.applications_total));
  }
  if ($("dashboardPsikotesPending")) {
    $("dashboardPsikotesPending").textContent = String(toCount(payload.psikotes_pending));
  }
  if ($("dashboardPsikotesDone")) {
    $("dashboardPsikotesDone").textContent = String(toCount(payload.psikotes_done));
  }
  const psikotesHint = $("dashboardPsikotesHint");
  if (psikotesHint) {
    psikotesHint.textContent = toCount(payload.psikotes_pending) > 0
      ? "Ada lamaran yang menunggu psikotes — kerjakan dari halaman Psikotes agar hasilnya melekat pada lamaran Anda."
      : "Tidak ada lamaran yang menunggu psikotes.";
  }

  const latest = payload.latest_application || null;
  const hasLatest = Boolean(latest && latest.external_id);
  const filledBox = $("dashboardLatestFilled");
  const emptyBox = $("dashboardLatestEmpty");
  if (filledBox) filledBox.hidden = !hasLatest;
  if (emptyBox) emptyBox.hidden = hasLatest;
  if (hasLatest) {
    if ($("dashboardLatestTitle")) {
      $("dashboardLatestTitle").textContent = latest.job_title || latest.external_id;
    }
    if ($("dashboardLatestMeta")) {
      $("dashboardLatestMeta").textContent = `${latest.external_id} · terkirim ${formatDate(latest.submitted_at)}`;
    }
    const badge = $("dashboardLatestBadge");
    if (badge) {
      if (latest.has_psikotes) {
        badge.className = "badge ok";
        badge.textContent = "✓ Psikotes sudah dikerjakan";
      } else {
        badge.className = "badge neutral";
        badge.textContent = "Psikotes belum dikerjakan";
      }
    }
    const psikotesLink = $("dashboardLatestPsikotesLink");
    if (psikotesLink) {
      psikotesLink.href = `/psikotes?application=${encodeURIComponent(latest.external_id)}`;
      psikotesLink.textContent = latest.has_psikotes ? "Ulangi Psikotes" : "Kerjakan Psikotes";
    }
  }

  $("dashboardLoading").hidden = true;
  $("dashboardError").hidden = true;
  $("dashboardContent").hidden = false;
  $("dashboardContent").setAttribute("aria-busy", "false");
}

async function loadDashboard() {
  const needLogin = $("dashboardNeedLogin");
  const bodyBox = $("dashboardBody");
  const loading = $("dashboardLoading");
  const errorBox = $("dashboardError");
  const content = $("dashboardContent");

  if (!me) {
    if (needLogin) needLogin.hidden = false;
    if (bodyBox) bodyBox.hidden = true;
    const greeting = $("dashboardGreeting");
    if (greeting) greeting.textContent = "Ringkasan lamaran dan psikotes Anda.";
    return;
  }

  if (needLogin) needLogin.hidden = true;
  if (bodyBox) bodyBox.hidden = false;
  if (loading) loading.hidden = false;
  if (errorBox) errorBox.hidden = true;
  if (content) {
    content.hidden = true;
    content.setAttribute("aria-busy", "true");
  }

  try {
    const data = await fetchJson("/api/me/overview");
    renderDashboard(data);
  } catch (err) {
    if (loading) loading.hidden = true;
    if (content) content.setAttribute("aria-busy", "false");
    if (err && err.status === 401) {
      me = null;
      renderAuthNav();
      if (bodyBox) bodyBox.hidden = true;
      if (needLogin) needLogin.hidden = false;
      return;
    }
    if ($("dashboardErrorText")) {
      $("dashboardErrorText").textContent = err && err.status === 404
        ? "Ringkasan dashboard belum tersedia. Silakan coba lagi sebentar lagi — lamaran dan profil Anda tetap dapat dibuka dari menu di atas."
        : `Ringkasan dashboard gagal dimuat: ${err.message}`;
    }
    if (errorBox) errorBox.hidden = false;
  }
}

// ---------------------------------------------------------------------------
// Psikotes (login required, bound to one of my applications)
// ---------------------------------------------------------------------------

function renderPsikotes() {
  if (psikotesRendered) return;
  psikotesRendered = true;
  const discContainer = $("discQuestions");
  DISC_QUESTIONS.forEach((question, index) => {
    const wrapper = document.createElement("div");
    wrapper.className = "disc-question";
    const prompt = document.createElement("p");
    prompt.textContent = `${index + 1}. ${question.prompt}`;
    wrapper.appendChild(prompt);
    const options = document.createElement("div");
    options.className = "disc-options";
    question.options.forEach((option, optionIndex) => {
      const label = document.createElement("label");
      const radio = document.createElement("input");
      radio.type = "radio";
      radio.name = `disc-${index}`;
      radio.value = option.bucket;
      const text = document.createElement("span");
      text.textContent = `${optionIndex === 0 ? "A" : "B"}. ${option.label}`;
      label.appendChild(radio);
      label.appendChild(text);
      options.appendChild(label);
    });
    wrapper.appendChild(options);
    discContainer.appendChild(wrapper);
  });

  const aptitudeContainer = $("aptitudeQuestions");
  APTITUDE_QUESTIONS.forEach((question, index) => {
    const wrapper = document.createElement("div");
    wrapper.className = "aptitude-question";
    const label = document.createElement("label");
    label.htmlFor = `aptitude-${index}`;
    const prompt = document.createElement("p");
    prompt.textContent = `${index + 1}. Lanjutkan deret berikut:`;
    label.appendChild(prompt);
    const sequence = document.createElement("span");
    sequence.className = "sequence";
    sequence.textContent = `${question.sequence.join(", ")}, ?`;
    label.appendChild(sequence);
    wrapper.appendChild(label);
    const input = document.createElement("input");
    input.id = `aptitude-${index}`;
    input.name = `aptitude-${index}`;
    input.type = "number";
    input.step = "1";
    input.setAttribute("aria-label", `Jawaban soal deret angka nomor ${index + 1}`);
    wrapper.appendChild(document.createElement("br"));
    wrapper.appendChild(input);
    aptitudeContainer.appendChild(wrapper);
  });
}

async function loadPsikotes() {
  $("psikotesNeedLogin").hidden = Boolean(me);
  $("psikotesBody").hidden = !me;
  if (!me) return;
  renderPsikotes();
  const select = $("psikotesApplication");
  select.textContent = "";
  try {
    const body = await fetchJson("/api/my-applications");
    const applications = Array.isArray(body.applications) ? body.applications : [];
    if (!applications.length) {
      const option = document.createElement("option");
      option.value = "";
      option.textContent = "Belum ada lamaran — lamar posisi terlebih dahulu";
      select.appendChild(option);
      $("psikotesIntro").textContent = "Anda belum memiliki lamaran. Buka daftar lowongan, pilih posisi, lalu klik “Lamar”.";
      return;
    }
    const wanted = new URLSearchParams(window.location.search).get("application");
    applications.forEach((app) => {
      const option = document.createElement("option");
      option.value = app.external_id;
      option.textContent = `${app.job_title || app.job_id} (${app.external_id})${app.has_psikotes ? " — psikotes sudah dikerjakan" : ""}`;
      select.appendChild(option);
    });
    if (wanted && applications.some((app) => app.external_id === wanted)) select.value = wanted;
    $("psikotesIntro").textContent = "Pilih lamaran, jawab semua soal, lalu kirim. Hasil simulasi tersimpan pada lamaran terpilih dan dapat diulang (hasil terakhir yang berlaku).";
  } catch (err) {
    $("psikotesIntro").textContent = `Gagal memuat lamaran: ${err.message}`;
  }
}

async function handlePsikotesSubmit(event) {
  event.preventDefault();
  const message = $("psikotesMessage");
  setMessage(message, "", "");

  const externalId = $("psikotesApplication").value;
  if (!externalId) {
    return setMessage(message, "Pilih lamaran terlebih dahulu. Jika belum ada, kirim lamaran dari halaman detail lowongan.", "error");
  }

  const tally = { D: 0, I: 0, S: 0, C: 0 };
  for (let i = 0; i < DISC_QUESTIONS.length; i += 1) {
    const checked = document.querySelector(`input[name="disc-${i}"]:checked`);
    if (!checked) {
      return setMessage(message, "Jawab semua 12 pertanyaan gaya kerja terlebih dahulu.", "error");
    }
    tally[checked.value] = (tally[checked.value] || 0) + 1;
  }
  const dominantBucket = ["D", "I", "S", "C"].reduce(
    (best, bucket) => (tally[bucket] > tally[best] ? bucket : best),
    "D",
  );

  let correct = 0;
  for (let i = 0; i < APTITUDE_QUESTIONS.length; i += 1) {
    const input = $(`aptitude-${i}`);
    const raw = input && input.value !== undefined ? String(input.value).trim() : "";
    if (raw === "") {
      return setMessage(message, "Isi semua 5 jawaban deret angka terlebih dahulu.", "error");
    }
    const value = Number(raw);
    if (!Number.isFinite(value)) {
      return setMessage(message, `Jawaban deret angka nomor ${i + 1} harus berupa angka.`, "error");
    }
    if (value === APTITUDE_QUESTIONS[i].answer) correct += 1;
  }

  const aptitudeBp = Math.round((correct / APTITUDE_QUESTIONS.length) * 10000);

  const button = $("psikotesButton");
  button.disabled = true;
  try {
    const result = await fetchJson(`/api/apply/${encodeURIComponent(externalId)}/psikotes`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        dominant_bucket: dominantBucket,
        aptitude_bp: aptitudeBp,
      }),
    });
    const stored = result.psikotes || {};
    setMessage(
      message,
      `Hasil psikotes simulasi terkirim untuk ${externalId}: dominan ${stored.dominant_bucket || dominantBucket}, skor aptitudo ${stored.aptitude_bp ?? aptitudeBp} bp (${stored.passed_standard ? "memenuhi standar" : "di bawah standar"}).`,
      "ok",
    );
  } catch (err) {
    setMessage(message, `Gagal mengirim hasil psikotes: ${err.message}`, "error");
  } finally {
    button.disabled = false;
  }
  return undefined;
}

// ---------------------------------------------------------------------------
// Wiring + init
// ---------------------------------------------------------------------------

$("applyForm").addEventListener("submit", handleApplySubmit);
$("psikotesForm").addEventListener("submit", handlePsikotesSubmit);
$("loginForm").addEventListener("submit", handleLoginSubmit);
$("registerForm").addEventListener("submit", handleRegisterSubmit);
$("profileForm").addEventListener("submit", handleProfileSave);
$("cv_file").addEventListener("change", handleApplyCvChange);
$("pf_cv_file").addEventListener("change", handleProfileCvChange);
$("applyNowBtn").addEventListener("click", () => {
  if (currentJobClosed) return;
  const section = $("applySection");
  section.hidden = false;
  section.scrollIntoView({ behavior: prefersReducedMotion() ? "auto" : "smooth", block: "start" });
  const firstField = $("full_name");
  if (firstField) firstField.focus({ preventScroll: true });
});
$("jobSearch").addEventListener("input", renderJobs);
$("filterLocation").addEventListener("change", renderJobs);
$("filterType").addEventListener("change", renderJobs);
if ($("sortJobs")) $("sortJobs").addEventListener("change", renderJobs);
$("clearFiltersBtn").addEventListener("click", () => {
  $("jobSearch").value = "";
  $("filterLocation").value = "";
  $("filterType").value = "";
  if ($("sortJobs")) $("sortJobs").value = "title-asc";
  renderJobs();
});
$("retryJobsBtn").addEventListener("click", loadJobs);
if ($("retryDashboardBtn")) $("retryDashboardBtn").addEventListener("click", loadDashboard);
document.querySelectorAll("[data-app-filter]").forEach((chip) => {
  chip.addEventListener("click", () => setApplicationsFilter(chip.getAttribute("data-app-filter")));
});
if ($("clearAppFilterBtn")) {
  $("clearAppFilterBtn").addEventListener("click", () => setApplicationsFilter("all"));
}
PROFILE_FIELDS.forEach(([key]) => {
  const input = $(`pf_${key}`);
  if (!input) return;
  input.addEventListener("input", updateProfileCompleteness);
  input.addEventListener("change", updateProfileCompleteness);
});
updateProfileCompleteness();
document.querySelectorAll("[data-next]").forEach((link) => {
  link.addEventListener("click", storeNextFromLink);
});

async function init() {
  await loadMe();
  const route = routeName();
  showView(route);
  if (route === "home") {
    loadJobs();
  } else if (route === "job") {
    const jobId = decodeURIComponent(window.location.pathname.slice("/jobs/".length));
    loadJobDetail(jobId);
  } else if (route === "dashboard") {
    loadDashboard();
  } else if (route === "profile") {
    loadProfile();
  } else if (route === "applications") {
    loadMyApplications();
  } else if (route === "psikotes") {
    loadPsikotes();
  }
}

init();
