import { useCallback, useEffect, useRef, useState } from "react";
import * as api from "../api";
import { useAuth, userDisplayName } from "../auth";
import { ErrorState, FieldError, SkeletonPanel, useToast } from "../components/ui";
import { fadParts, formatExpiryDate, isJobClosed, isPlausibleEmail, prefersReducedMotion } from "../format";
import { Link } from "../router";
import type { CvExtractResult, Job, Profile } from "../types";

const PROFILE_LABELS: Record<string, string> = {
  full_name: "Nama lengkap",
  email: "Email",
  phone: "Telepon",
  major: "Jurusan",
  university: "Universitas",
  accreditation: "Akreditasi",
  gpa: "IPK",
  experience_months: "Pengalaman (bulan)",
  address: "Alamat",
  headline: "Headline singkat",
};

const PROFILE_KEYS = Object.keys(PROFILE_LABELS);

interface FormState {
  full_name: string;
  email: string;
  phone: string;
  major: string;
  university: string;
  accreditation: string;
  gpa: string;
  experience_months: string;
  address: string;
  headline: string;
  source: string;
}

const EMPTY_FORM: FormState = {
  full_name: "",
  email: "",
  phone: "",
  major: "",
  university: "",
  accreditation: "",
  gpa: "",
  experience_months: "",
  address: "",
  headline: "",
  source: "Web Karir",
};

function formFromProfile(profile: Profile): FormState {
  return {
    full_name: profile.full_name ?? "",
    email: profile.email ?? "",
    phone: profile.phone ?? "",
    major: profile.major ?? "",
    university: profile.university ?? "",
    accreditation: profile.accreditation ?? "",
    gpa: profile.gpa === null || profile.gpa === undefined ? "" : String(profile.gpa),
    experience_months: profile.experience_months ? String(profile.experience_months) : "",
    address: profile.address ?? "",
    headline: profile.headline ?? "",
    source: "Web Karir",
  };
}

function validateCvFile(file: File | null): string {
  if (!file) return "Unggah berkas CV (.txt atau .pdf) terlebih dahulu.";
  const ext = (file.name.split(".").pop() ?? "").toLowerCase();
  if (!["txt", "pdf"].includes(ext)) {
    return "Jenis berkas tidak didukung — gunakan .txt atau .pdf.";
  }
  if (file.size === 0) return "Berkas CV kosong.";
  if (file.size > 8 * 1024 * 1024) return "Berkas CV melebihi batas 8 MB.";
  return "";
}

export default function JobDetail({ jobId }: { jobId: string }) {
  const { me } = useAuth();
  const toast = useToast();
  const [job, setJob] = useState<Job | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const [showForm, setShowForm] = useState(false);
  const applySectionRef = useRef<HTMLDivElement>(null);
  const firstFieldRef = useRef<HTMLInputElement>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const result = await api.getJob(jobId);
      setJob(result);
      document.title = `${result.title} — Karier`;
    } catch (err) {
      setJob(null);
      setError(err instanceof Error ? err.message : "Lowongan tidak ditemukan.");
    } finally {
      setLoading(false);
    }
  }, [jobId]);

  useEffect(() => {
    void load();
    return () => {
      document.title = "Karier — Lowongan";
    };
  }, [load, reloadKey]);

  const retry = useCallback(() => setReloadKey((k) => k + 1), []);

  const openApplyForm = () => {
    if (job && isJobClosed(job)) return;
    setShowForm(true);
    window.requestAnimationFrame(() => {
      applySectionRef.current?.scrollIntoView({
        behavior: prefersReducedMotion() ? "auto" : "smooth",
        block: "start",
      });
      firstFieldRef.current?.focus({ preventScroll: true });
    });
  };

  if (loading) {
    return (
      <>
        <p>
          <Link to="/" className="back-link">← Kembali ke daftar lowongan</Link>
        </p>
        <p className="status-line" role="status">Memuat detail lowongan…</p>
        <SkeletonPanel lines={6} />
      </>
    );
  }

  if (error || !job) {
    return (
      <>
        <p>
          <Link to="/" className="back-link">← Kembali ke daftar lowongan</Link>
        </p>
        <ErrorState title="Lowongan tidak ditemukan" message={error ?? "Posisi ini mungkin sudah ditutup."} onRetry={retry} />
        <p className="row-actions">
          <Link className="btn" to="/">
            Lihat lowongan lain
          </Link>
        </p>
      </>
    );
  }

  const closed = isJobClosed(job);
  const parts = fadParts(job);
  const extraRequirements = Array.isArray(job.requirements) ? job.requirements : [];

  return (
    <>
      <p>
        <Link to="/" className="back-link">← Kembali ke daftar lowongan</Link>
      </p>
      <div className="detail-layout">
        <article className="detail-main card">
          <h1>{job.title}</h1>
          <ul className="job-meta">
            {job.org_unit ? <li>Unit: {job.org_unit}</li> : null}
            {job.location ? <li>Lokasi: {job.location}</li> : null}
            {job.employment_type ? <li>Jenis: {job.employment_type}</li> : null}
            {job.expires_on ? <li>Berakhir pada {formatExpiryDate(job)}</li> : null}
          </ul>
          {closed ? (
            <p className="closed-note">
              <span className="badge closed">
                <span aria-hidden="true">⛔</span> Ditutup
              </span>{" "}
              {job.expires_on
                ? `Lowongan ini berakhir pada ${formatExpiryDate(job)} dan tidak lagi menerima lamaran.`
                : "Lowongan ini tidak lagi menerima lamaran."}
            </p>
          ) : null}
          {job.description ? <p>{job.description}</p> : null}
          <h2>Persyaratan</h2>
          {parts.length || extraRequirements.length ? (
            <ul className="requirements">
              {parts.map((part) => (
                <li key={part}>{part}</li>
              ))}
              {extraRequirements.map((req) => (
                <li key={req}>{req}</li>
              ))}
            </ul>
          ) : (
            <ul className="requirements">
              <li>Tidak ada persyaratan khusus yang tercantum.</li>
            </ul>
          )}
        </article>

        <aside className="detail-aside">
          <div className="card apply-card">
            <h2>Tertarik dengan posisi ini?</h2>
            <dl className="summary-list">
              <dt>Posisi</dt>
              <dd>{job.title}</dd>
              {job.org_unit ? (
                <>
                  <dt>Unit</dt>
                  <dd>{job.org_unit}</dd>
                </>
              ) : null}
              {job.location ? (
                <>
                  <dt>Lokasi</dt>
                  <dd>{job.location}</dd>
                </>
              ) : null}
              {job.employment_type ? (
                <>
                  <dt>Jenis</dt>
                  <dd>{job.employment_type}</dd>
                </>
              ) : null}
              <dt>Kode lowongan</dt>
              <dd>{job.id}</dd>
              {job.expires_on ? (
                <>
                  <dt>Berakhir pada</dt>
                  <dd>{formatExpiryDate(job)}</dd>
                </>
              ) : null}
            </dl>
            <button type="button" className="btn big btn-block" disabled={closed} onClick={openApplyForm}>
              {closed ? "Lowongan Ditutup" : "Lamar"}
            </button>
            <p className="hint">
              {closed
                ? job.expires_on
                  ? `Lowongan ini berakhir pada ${formatExpiryDate(job)} dan tidak lagi menerima lamaran.`
                  : "Lowongan ini tidak lagi menerima lamaran."
                : "Klik untuk menampilkan formulir lamaran."}
            </p>
            {me ? (
              <p className="hint">
                Anda masuk sebagai <strong>{userDisplayName(me)}</strong> — profil Anda akan terisi
                otomatis dan dapat diubah.
              </p>
            ) : null}
          </div>
        </aside>
      </div>

      {!closed && showForm ? (
        <div ref={applySectionRef} className="card apply-section" aria-labelledby="apply-heading">
          <ApplyForm
            job={job}
            firstFieldRef={firstFieldRef}
            onSubmitted={() => toast.success("Lamaran terkirim.")}
          />
        </div>
      ) : null}
    </>
  );
}

function ApplyForm({
  job,
  firstFieldRef,
  onSubmitted,
}: {
  job: Job;
  firstFieldRef: React.RefObject<HTMLInputElement | null>;
  onSubmitted: () => void;
}) {
  const { me } = useAuth();
  const [form, setForm] = useState<FormState>(EMPTY_FORM);
  const [errors, setErrors] = useState<Partial<Record<string, string>>>({});
  const [consent, setConsent] = useState(false);
  const [cvFile, setCvFile] = useState<File | null>(null);
  const [extracting, setExtracting] = useState(false);
  const [extractResult, setExtractResult] = useState<CvExtractResult | null>(null);
  const [extractedFor, setExtractedFor] = useState<string>("");
  const [showPreview, setShowPreview] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [formMessage, setFormMessage] = useState<{ kind: "ok" | "error"; text: string } | null>(null);
  const [successId, setSuccessId] = useState<string | null>(null);
  const prefilledRef = useRef(false);

  // Pre-fill from the signed-in profile once (never overwrites typing).
  useEffect(() => {
    if (me && !prefilledRef.current) {
      prefilledRef.current = true;
      setForm((prev) => {
        const filled = formFromProfile(me.profile);
        return {
          ...filled,
          full_name: prev.full_name || filled.full_name,
          email: prev.email || filled.email,
          phone: prev.phone || filled.phone,
          major: prev.major || filled.major,
          university: prev.university || filled.university,
          accreditation: prev.accreditation || filled.accreditation,
          gpa: prev.gpa || filled.gpa,
          experience_months: prev.experience_months || filled.experience_months,
          address: prev.address || filled.address,
          headline: prev.headline || filled.headline,
        };
      });
    }
  }, [me]);

  const setField = (key: keyof FormState, value: string) => {
    setForm((prev) => ({ ...prev, [key]: value }));
    setErrors((prev) => (prev[key] ? { ...prev, [key]: undefined } : prev));
  };

  const runExtraction = async (file: File): Promise<CvExtractResult> => {
    setExtracting(true);
    try {
      const result = await api.extractCv(file);
      setExtractResult(result);
      setExtractedFor(file.name);
      setShowPreview(true);
      return result;
    } finally {
      setExtracting(false);
    }
  };

  const handleCvChange = (file: File | null) => {
    setCvFile(file);
    setExtractResult(null);
    setExtractedFor("");
    setShowPreview(false);
    setErrors((prev) => ({ ...prev, cv_file: file ? validateCvFile(file) || undefined : undefined }));
    setFormMessage(null);
  };

  const handleExtractClick = async () => {
    if (!cvFile) {
      setErrors((prev) => ({ ...prev, cv_file: validateCvFile(null) }));
      return;
    }
    const cvError = validateCvFile(cvFile);
    if (cvError) {
      setErrors((prev) => ({ ...prev, cv_file: cvError }));
      return;
    }
    try {
      await runExtraction(cvFile);
    } catch (err) {
      setFormMessage({
        kind: "error",
        text: `Gagal mentranskripsikan CV: ${err instanceof Error ? err.message : "tidak diketahui"}`,
      });
    }
  };

  const applyExtractedFields = () => {
    if (!extractResult) return;
    const fields = extractResult.fields;
    setForm((prev) => {
      const next = { ...prev };
      for (const key of PROFILE_KEYS) {
        if (key in fields) {
          const value = fields[key as keyof Profile];
          if (value !== undefined && value !== null) {
            (next as Record<string, string>)[key] =
              key === "gpa" ? Number(value).toFixed(2) : String(value);
          }
        }
      }
      return next;
    });
    setShowPreview(false);
    setFormMessage({
      kind: "ok",
      text: "Isian dari CV diterapkan — silakan periksa dan lengkapi sebelum mengirim.",
    });
  };

  const validate = (): boolean => {
    const next: Partial<Record<string, string>> = {};
    if (!form.full_name.trim()) next.full_name = "Nama lengkap wajib diisi.";
    if (!form.email.trim()) next.email = "Email wajib diisi.";
    else if (!isPlausibleEmail(form.email.trim())) next.email = "Email yang valid wajib diisi.";
    if (form.gpa.trim() !== "") {
      const num = Number(form.gpa);
      if (!Number.isFinite(num) || num < 0 || num > 4) next.gpa = "IPK harus angka antara 0 dan 4.0.";
    }
    if (form.experience_months.trim() !== "") {
      const num = Number(form.experience_months);
      if (!Number.isFinite(num) || num < 0 || !Number.isInteger(num)) {
        next.experience_months = "Pengalaman (bulan) harus angka bulat non-negatif.";
      }
    }
    const cvError = validateCvFile(cvFile);
    if (cvError) next.cv_file = cvError;
    if (!consent) next.consent = "Persetujuan pemrosesan data wajib dicentang.";
    setErrors(next);
    return Object.keys(next).length === 0;
  };

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    setFormMessage(null);
    if (isJobClosed(job)) {
      setFormMessage({
        kind: "error",
        text: "Lowongan ini sudah ditutup dan tidak lagi menerima lamaran. Silakan lihat lowongan lain yang masih terbuka.",
      });
      return;
    }
    if (!validate() || !cvFile) return;

    setSubmitting(true);
    try {
      // Extraction on submit (only when the candidate has not extracted for
      // this file yet) is part of the explicit Kirim action — uploading a
      // CV never submits anything by itself.
      let cvText = extractResult && extractedFor === cvFile.name ? extractResult.cv_text : "";
      let cvFilename = cvFile.name;
      if (!cvText.trim()) {
        const result = await runExtraction(cvFile);
        cvText = result.cv_text;
        cvFilename = cvFile.name;
      }
      if (!cvText.trim()) {
        setFormMessage({
          kind: "error",
          text: "Isi teks CV kosong atau tidak dapat dibaca. Untuk PDF hasil pindai, gunakan berkas .txt.",
        });
        return;
      }

      const result = await api.submitApplication({
        job_id: job.id,
        full_name: form.full_name.trim(),
        email: form.email.trim(),
        phone: form.phone.trim(),
        major: form.major.trim(),
        university: form.university.trim(),
        accreditation: form.accreditation,
        gpa: form.gpa.trim() === "" ? null : Number(form.gpa),
        experience_months:
          form.experience_months.trim() === "" ? 0 : Number.parseInt(form.experience_months, 10),
        address: form.address.trim(),
        headline: form.headline.trim(),
        source: form.source,
        cv_filename: cvFilename,
        cv_text: cvText,
        consent: true,
      });

      const externalId =
        (typeof result.external_id === "string" && result.external_id) ||
        (typeof result.screening_id === "string" && result.screening_id) ||
        (typeof result.id === "string" && result.id) ||
        "";
      setSuccessId(externalId || "—");
      setFormMessage({
        kind: "ok",
        text: `Lamaran terkirim. ID lamaran Anda: ${externalId || "—"}`,
      });
      onSubmitted();
    } catch (err) {
      const message = err instanceof Error ? err.message : "Gagal mengirim lamaran.";
      setFormMessage({ kind: "error", text: `Gagal mengirim lamaran: ${message}` });
    } finally {
      setSubmitting(false);
    }
  };

  const fieldProps = (key: keyof FormState) => ({
    id: key,
    name: key,
    value: form[key],
    onChange: (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) =>
      setField(key, e.target.value),
    "aria-invalid": errors[key] ? true : undefined,
    "aria-describedby": errors[key] ? `${key}-error` : undefined,
  });

  if (successId) {
    const psikotesPath = `/psikotes?application=${encodeURIComponent(successId)}`;
    return (
      <div role="status">
        <h2 id="apply-heading">Lamaran terkirim</h2>
        <p>
          Terima kasih, <strong>{form.full_name}</strong>. Lamaran{" "}
          <strong>{successId}</strong> untuk posisi <strong>{job.title}</strong> telah tercatat.
        </p>
        <h3>Langkah berikutnya: psikotes</h3>
        {me ? (
          <>
            <p>
              Lamaran ini tertaut ke akun Anda. Kerjakan psikotes simulasi agar hasilnya melekat
              pada lamaran ini.
            </p>
            <Link className="btn" to={psikotesPath}>
              Kerjakan Psikotes
            </Link>
          </>
        ) : (
          <>
            <p>
              Psikotes dikerjakan setelah masuk — daftar/masuk dengan email yang sama agar lamaran
              ini otomatis tertaut ke akun Anda.
            </p>
            <p className="row-actions">
              <Link className="btn" to={`/login?next=${encodeURIComponent(psikotesPath)}`}>
                Masuk
              </Link>
              <Link className="btn ghost" to={`/register?next=${encodeURIComponent(psikotesPath)}`}>
                Daftar akun
              </Link>
            </p>
          </>
        )}
      </div>
    );
  }

  return (
    <>
      <h2 id="apply-heading">Formulir Lamaran</h2>
      <p className="hint">
        Posisi: <strong>{job.title}</strong>
      </p>
      <form onSubmit={handleSubmit} noValidate aria-busy={submitting}>
        <div className="form-grid">
          <div className="field">
            <label htmlFor="full_name">Nama lengkap *</label>
            <input {...fieldProps("full_name")} type="text" autoComplete="name" required ref={firstFieldRef} />
            <FieldError id="full_name-error" message={errors.full_name} />
          </div>
          <div className="field">
            <label htmlFor="email">Email *</label>
            <input {...fieldProps("email")} type="email" autoComplete="email" required />
            <FieldError id="email-error" message={errors.email} />
          </div>
          <div className="field">
            <label htmlFor="phone">Telepon</label>
            <input {...fieldProps("phone")} type="tel" autoComplete="tel" />
          </div>
          <div className="field">
            <label htmlFor="major">Jurusan</label>
            <input {...fieldProps("major")} type="text" placeholder="mis. Informatika" />
          </div>
          <div className="field">
            <label htmlFor="university">Universitas</label>
            <input {...fieldProps("university")} type="text" />
          </div>
          <div className="field">
            <label htmlFor="accreditation">Akreditasi</label>
            <select {...fieldProps("accreditation")}>
              <option value="">— Pilih akreditasi —</option>
              <option value="Unggul">Unggul</option>
              <option value="A">A</option>
              <option value="B">B</option>
              <option value="C">C</option>
            </select>
          </div>
          <div className="field">
            <label htmlFor="gpa">IPK</label>
            <input {...fieldProps("gpa")} type="number" step="0.01" min="0" max="4" placeholder="mis. 3.75" inputMode="decimal" />
            <FieldError id="gpa-error" message={errors.gpa} />
          </div>
          <div className="field">
            <label htmlFor="experience_months">Pengalaman (bulan)</label>
            <input {...fieldProps("experience_months")} type="number" step="1" min="0" placeholder="mis. 24" inputMode="numeric" />
            <FieldError id="experience_months-error" message={errors.experience_months} />
          </div>
          <div className="field">
            <label htmlFor="address">Alamat</label>
            <input {...fieldProps("address")} type="text" autoComplete="street-address" />
          </div>
          <div className="field">
            <label htmlFor="headline">Headline singkat</label>
            <input {...fieldProps("headline")} type="text" placeholder="mis. Insinyur perangkat lunak dengan fokus API web" />
          </div>
          <div className="field">
            <label htmlFor="source">Sumber</label>
            <select {...fieldProps("source")}>
              <option value="Web Karir">Web Karir</option>
              <option value="Jobstreet">Jobstreet</option>
              <option value="LinkedIn">LinkedIn</option>
              <option value="Lainnya">Lainnya</option>
            </select>
          </div>
        </div>

        <div className="field">
          <label htmlFor="cv_file">Unggah CV (.txt / .pdf) *</label>
          <input
            id="cv_file"
            name="cv_file"
            type="file"
            accept=".txt,.pdf"
            disabled={submitting}
            aria-invalid={errors.cv_file ? true : undefined}
            aria-describedby={errors.cv_file ? "cv_file-error" : "cvFileInfo"}
            onChange={(e) => handleCvChange(e.target.files?.[0] ?? null)}
          />
          <FieldError id="cv_file-error" message={errors.cv_file} />
          <p className="hint" id="cvFileInfo" role="status">
            {extracting
              ? "Ment transkripsikan CV…"
              : cvFile
                ? `Berkas terpilih: ${cvFile.name}. Klik "Isi formulir dari CV ini" untuk mentranskripsikan, atau langsung kirim.`
                : "Teks CV otomatis ditranskripsikan dari berkas (PDF memakai lapisan teksnya). Gunakan tombol di bawah untuk mengisi formulir dari CV — Anda tetap meninjau sebelum mengirim."}
          </p>
          {cvFile ? (
            <button
              type="button"
              className="btn ghost"
              disabled={extracting || submitting}
              onClick={() => void handleExtractClick()}
            >
              {extracting ? "Ment transkripsikan…" : "Isi formulir dari CV ini"}
            </button>
          ) : null}

          {showPreview && extractResult ? (
            <div className="autofill-preview" aria-label="Pratinjau hasil transkripsi CV">
              <h3>Pratinjau CV</h3>
              <p className="hint">
                {extractResult.char_count ?? extractResult.cv_text.length} karakter terbaca
                {extractResult.parser === "pdf-minimal" ? " (teks PDF)" : ""}. Tinjau teks dan
                bidang yang ditemukan — tidak ada yang diterapkan sebelum Anda menekan
                “Terapkan ke formulir”.
              </p>
              <pre className="cv-preview-text">
                {extractResult.cv_text.slice(0, 2000)}
                {extractResult.cv_text.length > 2000 ? "\n…" : ""}
              </pre>
              {Object.keys(extractResult.fields).length ? (
                <>
                  <dl className="autofill-list">
                    {PROFILE_KEYS.filter((key) => key in extractResult.fields).map((key) => (
                      <div key={key} className="autofill-row">
                        <dt>{PROFILE_LABELS[key]}</dt>
                        <dd>
                          {key === "gpa"
                            ? Number(extractResult.fields[key]).toFixed(2)
                            : String(extractResult.fields[key as keyof Profile])}
                        </dd>
                      </div>
                    ))}
                  </dl>
                  <div className="row-actions">
                    <button type="button" className="btn small" onClick={applyExtractedFields}>
                      Terapkan ke formulir
                    </button>
                    <button
                      type="button"
                      className="btn ghost small"
                      onClick={() => setShowPreview(false)}
                    >
                      Batalkan
                    </button>
                  </div>
                </>
              ) : (
                <p className="hint">
                  Transkripsi CV tidak menemukan bidang profil yang dikenali. Isi formulir secara
                  manual.
                </p>
              )}
            </div>
          ) : null}
        </div>

        <div className="field checkbox-field">
          <input
            id="consent"
            name="consent"
            type="checkbox"
            checked={consent}
            disabled={submitting}
            aria-invalid={errors.consent ? true : undefined}
            aria-describedby={errors.consent ? "consent-error" : undefined}
            onChange={(e) => {
              setConsent(e.target.checked);
              setErrors((prev) => ({ ...prev, consent: undefined }));
            }}
          />
          <label htmlFor="consent">
            Saya menyetujui data saya diproses untuk rekrutmen *
          </label>
        </div>
        <FieldError id="consent-error" message={errors.consent} />

        <button type="submit" className="btn big" disabled={submitting}>
          {submitting ? "Mengirim lamaran…" : "Kirim Lamaran"}
        </button>
        {formMessage ? (
          <p className={`message ${formMessage.kind}`} role="alert" aria-live="polite">
            {formMessage.text}
          </p>
        ) : null}
      </form>
    </>
  );
}
