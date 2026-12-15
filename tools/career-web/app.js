// career-web test harness — frontend (Bahasa Indonesia). No external dependencies.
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

let jobsById = new Map();
let currentExternalId = "";
let cvText = "";
let cvFilename = "";

function setMessage(element, text, kind) {
  element.textContent = text || "";
  element.className = kind ? `message ${kind}` : "message";
}

function formatGpaCenti(centi) {
  if (centi === null || centi === undefined) return "-";
  return (Number(centi) / 100).toFixed(2);
}

function renderJobs(jobs) {
  const container = document.getElementById("jobs");
  const status = document.getElementById("jobsStatus");
  const select = document.getElementById("job_id");
  container.textContent = "";
  jobsById = new Map();

  jobs.forEach((job) => {
    jobsById.set(job.id, job);

    const option = document.createElement("option");
    option.value = job.id;
    option.textContent = job.title;
    select.appendChild(option);

    const card = document.createElement("article");
    card.className = "job-card";

    const title = document.createElement("h3");
    title.textContent = job.title;
    card.appendChild(title);

    const meta = document.createElement("ul");
    meta.className = "job-meta";
    [
      job.org_unit ? `Unit: ${job.org_unit}` : "",
      job.location ? `Lokasi: ${job.location}` : "",
      job.employment_type ? `Jenis: ${job.employment_type}` : "",
    ].filter(Boolean).forEach((line) => {
      const item = document.createElement("li");
      item.textContent = line;
      meta.appendChild(item);
    });
    card.appendChild(meta);

    if (job.description) {
      const desc = document.createElement("p");
      desc.textContent = job.description;
      card.appendChild(desc);
    }

    if (job.fad) {
      const fad = document.createElement("p");
      const parts = [
        `IPK minimum ${formatGpaCenti(job.fad.min_gpa_centi)}`,
        Array.isArray(job.fad.required_majors) && job.fad.required_majors.length
          ? `Jurusan: ${job.fad.required_majors.join(", ")}`
          : "",
        `Pengalaman minimum ${job.fad.min_experience_months ?? 0} bulan`,
        job.fad.min_accreditation ? `Akreditasi minimum ${job.fad.min_accreditation}` : "",
      ].filter(Boolean);
      fad.textContent = parts.join(" · ");
      card.appendChild(fad);
    }

    const button = document.createElement("button");
    button.type = "button";
    button.textContent = "Lamar posisi ini";
    button.addEventListener("click", () => {
      select.value = job.id;
      select.focus();
      document.getElementById("applyForm").scrollIntoView({ behavior: "smooth", block: "start" });
    });
    card.appendChild(button);

    container.appendChild(card);
  });

  status.textContent = jobs.length ? "" : "Belum ada lowongan yang tersedia.";
}

async function loadJobs() {
  const status = document.getElementById("jobsStatus");
  try {
    const response = await fetch("/api/jobs");
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const jobs = await response.json();
    renderJobs(Array.isArray(jobs) ? jobs : []);
  } catch (err) {
    status.textContent = `Gagal memuat lowongan: ${err.message}`;
  }
}

function readFileAsText(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(reader.error || new Error("gagal membaca berkas"));
    reader.readAsText(file);
  });
}

function renderPsikotes() {
  const discContainer = document.getElementById("discQuestions");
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

  const aptitudeContainer = document.getElementById("aptitudeQuestions");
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

async function handleApplySubmit(event) {
  event.preventDefault();
  const message = document.getElementById("formMessage");
  setMessage(message, "", "");

  const form = event.currentTarget;
  const jobId = document.getElementById("job_id").value.trim();
  const fullName = document.getElementById("full_name").value.trim();
  const email = document.getElementById("email").value.trim();
  const consent = document.getElementById("consent").checked;
  const fileInput = document.getElementById("cv_file");
  const file = fileInput.files && fileInput.files[0] ? fileInput.files[0] : null;

  if (!jobId) return setMessage(message, "Pilih posisi yang dilamar terlebih dahulu.", "error");
  if (!fullName) return setMessage(message, "Nama lengkap wajib diisi.", "error");
  if (!email) return setMessage(message, "Email wajib diisi.", "error");
  if (!file) return setMessage(message, "Unggah berkas CV (.txt atau .pdf) terlebih dahulu.", "error");
  if (!consent) return setMessage(message, "Persetujuan pemrosesan data wajib dicentang.", "error");

  try {
    if (!cvText || cvFilename !== file.name) {
      cvText = await readFileAsText(file);
      cvFilename = file.name;
    }
  } catch (err) {
    return setMessage(message, `Gagal membaca berkas CV: ${err.message}`, "error");
  }
  if (!cvText.trim()) {
    return setMessage(message, "Isi teks CV kosong atau tidak dapat dibaca. Untuk PDF, coba gunakan berkas .txt.", "error");
  }

  const gpaRaw = document.getElementById("gpa").value;
  const experienceRaw = document.getElementById("experience_months").value;
  const selectedJob = jobsById.get(jobId);

  const payload = {
    job_id: jobId,
    job_title: selectedJob ? selectedJob.title : "",
    full_name: fullName,
    email,
    phone: document.getElementById("phone").value.trim(),
    major: document.getElementById("major").value.trim(),
    university: document.getElementById("university").value.trim(),
    accreditation: document.getElementById("accreditation").value,
    gpa: gpaRaw === "" ? null : Number(gpaRaw),
    experience_months: experienceRaw === "" ? 0 : Number.parseInt(experienceRaw, 10),
    address: document.getElementById("address").value.trim(),
    headline: document.getElementById("headline").value.trim(),
    source: document.getElementById("source").value,
    cv_filename: cvFilename,
    cv_text: cvText,
    consent: true,
  };

  const button = document.getElementById("submitButton");
  button.disabled = true;
  try {
    const response = await fetch("/api/apply", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(payload),
    });
    const result = await response.json().catch(() => ({}));
    if (!response.ok) {
      throw new Error(result.error || `HTTP ${response.status}`);
    }
    currentExternalId = result.external_id || result.id || "";
    setMessage(message, `Lamaran terkirim. ID lamaran Anda: ${currentExternalId}`, "ok");

    const panel = document.getElementById("psikotesPanel");
    panel.hidden = false;
    document.getElementById("psikotesIntro").textContent =
      `Terima kasih, ${fullName}. Lamaran Anda tercatat dengan ID ${currentExternalId}. Silakan lanjutkan Psikotes Simulasi di bawah ini (opsional untuk harness uji, tetapi hasil simulasi akan tersimpan pada lamaran ini).`;
    setMessage(document.getElementById("psikotesMessage"), "", "");
    panel.scrollIntoView({ behavior: "smooth", block: "start" });
  } catch (err) {
    setMessage(message, `Gagal mengirim lamaran: ${err.message}`, "error");
  } finally {
    button.disabled = false;
  }
  return undefined;
}

async function handlePsikotesSubmit(event) {
  event.preventDefault();
  const message = document.getElementById("psikotesMessage");
  setMessage(message, "", "");

  if (!currentExternalId) {
    return setMessage(message, "Kirim lamaran terlebih dahulu sebelum mengirim hasil psikotes.", "error");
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
    const input = document.getElementById(`aptitude-${i}`);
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
  const passedStandard = aptitudeBp >= 6000;

  const button = document.getElementById("psikotesButton");
  button.disabled = true;
  try {
    const response = await fetch(`/api/apply/${encodeURIComponent(currentExternalId)}/psikotes`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        dominant_bucket: dominantBucket,
        aptitude_bp: aptitudeBp,
        passed_standard: passedStandard,
      }),
    });
    const result = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(result.error || `HTTP ${response.status}`);
    const stored = result.psikotes || {};
    setMessage(
      message,
      `Hasil psikotes simulasi terkirim untuk ${currentExternalId}: dominan ${stored.dominant_bucket || dominantBucket}, skor aptitudo ${stored.aptitude_bp ?? aptitudeBp} bp (${stored.passed_standard ? "memenuhi standar" : "di bawah standar"}).`,
      "ok",
    );
  } catch (err) {
    setMessage(message, `Gagal mengirim hasil psikotes: ${err.message}`, "error");
  } finally {
    button.disabled = false;
  }
  return undefined;
}

document.getElementById("applyForm").addEventListener("submit", handleApplySubmit);
document.getElementById("psikotesForm").addEventListener("submit", handlePsikotesSubmit);

document.getElementById("cv_file").addEventListener("change", async (event) => {
  const info = document.getElementById("cvFileInfo");
  const file = event.target.files && event.target.files[0] ? event.target.files[0] : null;
  cvText = "";
  cvFilename = "";
  if (!file) {
    info.textContent = "";
    return;
  }
  try {
    cvText = await readFileAsText(file);
    cvFilename = file.name;
    info.textContent = `Berkas terpilih: ${file.name} (${cvText.length} karakter dibaca sebagai teks).`;
  } catch (err) {
    info.textContent = `Gagal membaca berkas: ${err.message}`;
  }
});

renderPsikotes();
loadJobs();
