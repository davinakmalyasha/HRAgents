import { useEffect, useRef, useState } from "react";
import * as api from "../api";
import { useAuth } from "../auth";
import { FieldError, LoginPrompt, ProgressBar, SkeletonPanel, useToast } from "../components/ui";
import { isPlausibleEmail } from "../format";
import type { CvExtractResult, Profile } from "../types";

const PROFILE_FIELDS: { key: keyof Profile; label: string }[] = [
  { key: "full_name", label: "Nama lengkap" },
  { key: "email", label: "Email" },
  { key: "phone", label: "Telepon" },
  { key: "major", label: "Jurusan" },
  { key: "university", label: "Universitas" },
  { key: "accreditation", label: "Akreditasi" },
  { key: "gpa", label: "IPK" },
  { key: "experience_months", label: "Pengalaman (bulan)" },
  { key: "address", label: "Alamat" },
  { key: "headline", label: "Headline singkat" },
];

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
}

function formFromProfile(profile: Profile): FormState {
  return {
    full_name: profile.full_name ?? "",
    email: profile.email ?? "",
    phone: profile.phone ?? "",
    major: profile.major ?? "",
    university: profile.university ?? "",
    accreditation: profile.accreditation ?? "",
    gpa: profile.gpa === null || profile.gpa === undefined ? "" : String(profile.gpa),
    experience_months:
      profile.experience_months === null || profile.experience_months === undefined
        ? ""
        : String(profile.experience_months),
    address: profile.address ?? "",
    headline: profile.headline ?? "",
  };
}

function fieldIsFilled(key: keyof Profile, value: string): boolean {
  if (key === "experience_months") return Number(value) > 0;
  return value.trim() !== "";
}

export default function ProfilePage() {
  const { me, loading: authLoading, refresh, setMe } = useAuth();
  const toast = useToast();
  const [form, setForm] = useState<FormState | null>(null);
  const [errors, setErrors] = useState<Partial<Record<string, string>>>({});
  const [message, setMessage] = useState<{ kind: "ok" | "error"; text: string } | null>(null);
  const [saving, setSaving] = useState(false);
  const [cvFileName, setCvFileName] = useState("");
  const [cvInfo, setCvInfo] = useState("");
  const [extracting, setExtracting] = useState(false);
  const [extractResult, setExtractResult] = useState<CvExtractResult | null>(null);
  const [showPreview, setShowPreview] = useState(false);
  const loadedRef = useRef(false);

  useEffect(() => {
    if (!me || loadedRef.current) return;
    let cancelled = false;
    void (async () => {
      // Refresh from the server when available; fall back to context profile.
      const fresh = await refresh();
      if (cancelled) return;
      const source = fresh?.profile ?? me.profile;
      setForm(formFromProfile(source));
      loadedRef.current = true;
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [me]);

  if (authLoading || (me && !form)) {
    return (
      <>
        <h1>Profil Pelamar</h1>
        <SkeletonPanel lines={6} />
      </>
    );
  }

  if (!me || !form) {
    return (
      <>
        <h1>Profil Pelamar</h1>
        <LoginPrompt next="/profile" text="Profil hanya tersedia untuk pelamar yang sudah masuk." />
      </>
    );
  }

  const filledCount = PROFILE_FIELDS.filter((f) => fieldIsFilled(f.key, form[f.key])).length;
  const pct = Math.round((filledCount / PROFILE_FIELDS.length) * 100);
  const missing = PROFILE_FIELDS.filter((f) => !fieldIsFilled(f.key, form[f.key])).map((f) => f.label);

  const setField = (key: keyof FormState, value: string) => {
    setForm({ ...form, [key]: value });
    setErrors((prev) => (prev[key] ? { ...prev, [key]: undefined } : prev));
  };

  const handleCvChange = async (file: File | null) => {
    setExtractResult(null);
    setShowPreview(false);
    setCvFileName(file?.name ?? "");
    if (!file) {
      setCvInfo("");
      return;
    }
    const ext = (file.name.split(".").pop() ?? "").toLowerCase();
    if (!["txt", "pdf"].includes(ext)) {
      setCvInfo(`Jenis berkas tidak didukung (.${ext || "?"}) — gunakan .txt atau .pdf.`);
      return;
    }
    if (file.size > 8 * 1024 * 1024) {
      setCvInfo("Berkas CV melebihi batas 8 MB.");
      return;
    }
    setExtracting(true);
    setCvInfo("Ment transkripsikan CV…");
    try {
      const result = await api.extractCv(file);
      setExtractResult(result);
      setShowPreview(true);
      setCvInfo(
        `Berkas ${file.name} terbaca (${result.char_count ?? result.cv_text.length} karakter, ${result.parser === "pdf-minimal" ? "teks PDF" : "teks"}). Tinjau hasilnya:`,
      );
    } catch (err) {
      setCvInfo(`Gagal mentranskripsikan CV: ${err instanceof Error ? err.message : "tidak diketahui"}`);
    } finally {
      setExtracting(false);
    }
  };

  const applyExtracted = () => {
    if (!extractResult || !form) return;
    const fields = extractResult.fields;
    const next = { ...form };
    for (const { key } of PROFILE_FIELDS) {
      if (key in fields) {
        const value = fields[key];
        if (value !== undefined && value !== null) {
          (next as Record<string, string>)[key] =
            key === "gpa" ? Number(value).toFixed(2) : String(value);
        }
      }
    }
    setForm(next);
    setShowPreview(false);
    setMessage({
      kind: "ok",
      text: "Usulan dari CV diterapkan ke formulir — periksa, lalu tekan “Simpan Profil”.",
    });
  };

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    setMessage(null);
    const nextErrors: Partial<Record<string, string>> = {};
    if (!form.full_name.trim()) nextErrors.full_name = "Nama lengkap wajib diisi.";
    if (!form.email.trim()) nextErrors.email = "Email wajib diisi.";
    else if (!isPlausibleEmail(form.email.trim())) nextErrors.email = "Email yang valid wajib diisi.";
    if (form.gpa.trim() !== "") {
      const num = Number(form.gpa);
      if (!Number.isFinite(num) || num < 0 || num > 4) nextErrors.gpa = "IPK harus angka antara 0 dan 4.0.";
    }
    if (form.experience_months.trim() !== "") {
      const num = Number(form.experience_months);
      if (!Number.isFinite(num) || num < 0) nextErrors.experience_months = "Pengalaman (bulan) harus angka non-negatif.";
    }
    setErrors(nextErrors);
    if (Object.keys(nextErrors).length) return;

    setSaving(true);
    try {
      const account = await api.updateProfile({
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
      });
      setMe(account);
      setMessage({
        kind: "ok",
        text: "Profil tersimpan. Isian ini akan otomatis terisi pada formulir lamaran berikutnya.",
      });
      toast.success("Profil tersimpan.");
    } catch (err) {
      setMessage({
        kind: "error",
        text: `Gagal menyimpan profil: ${err instanceof Error ? err.message : "tidak diketahui"}`,
      });
    } finally {
      setSaving(false);
    }
  };

  const inputProps = (key: keyof FormState) => ({
    id: `pf_${key}`,
    name: key,
    value: form[key],
    onChange: (e: React.ChangeEvent<HTMLInputElement | HTMLSelectElement>) =>
      setField(key, e.target.value),
    "aria-invalid": errors[key] ? true : undefined,
    "aria-describedby": errors[key] ? `pf_${key}-error` : undefined,
  });

  const accreditationSelect = (props: ReturnType<typeof inputProps>) => (
    <select {...props}>
      <option value="">— Pilih akreditasi —</option>
      <option value="Unggul">Unggul</option>
      <option value="A">A</option>
      <option value="B">B</option>
      <option value="C">C</option>
    </select>
  );

  return (
    <div className="card">
      <h1>Profil Pelamar</h1>
      <form onSubmit={handleSubmit} noValidate aria-busy={saving}>
        <div className="completeness">
          <div className="completeness-head">
            <span>Kelengkapan profil</span>
            <strong>{pct}%</strong>
          </div>
          <ProgressBar pct={pct} label="Kelengkapan profil" />
          <p className="hint" role="status">
            {missing.length
              ? `Belum terisi: ${missing.join(", ")}.`
              : "Semua 10 bidang sudah terisi — profil lengkap."}
          </p>
        </div>

        <fieldset>
          <legend>Data Pribadi</legend>
          <div className="form-grid">
            <div className="field">
              <label htmlFor="pf_full_name">Nama lengkap *</label>
              <input {...inputProps("full_name")} type="text" autoComplete="name" required />
              <FieldError id="pf_full_name-error" message={errors.full_name} />
            </div>
            <div className="field">
              <label htmlFor="pf_email">Email *</label>
              <input {...inputProps("email")} type="email" autoComplete="email" required />
              <FieldError id="pf_email-error" message={errors.email} />
            </div>
            <div className="field">
              <label htmlFor="pf_phone">Telepon</label>
              <input {...inputProps("phone")} type="tel" autoComplete="tel" />
            </div>
            <div className="field">
              <label htmlFor="pf_address">Alamat</label>
              <input {...inputProps("address")} type="text" autoComplete="street-address" />
            </div>
            <div className="field">
              <label htmlFor="pf_headline">Headline singkat</label>
              <input {...inputProps("headline")} type="text" placeholder="mis. Insinyur perangkat lunak dengan fokus API web" />
            </div>
          </div>
        </fieldset>

        <fieldset>
          <legend>Pendidikan</legend>
          <div className="form-grid">
            <div className="field">
              <label htmlFor="pf_major">Jurusan</label>
              <input {...inputProps("major")} type="text" placeholder="mis. Informatika" />
            </div>
            <div className="field">
              <label htmlFor="pf_university">Universitas</label>
              <input {...inputProps("university")} type="text" />
            </div>
            <div className="field">
              <label htmlFor="pf_accreditation">Akreditasi</label>
              {accreditationSelect(inputProps("accreditation"))}
            </div>
            <div className="field">
              <label htmlFor="pf_gpa">IPK</label>
              <input {...inputProps("gpa")} type="number" step="0.01" min="0" max="4" placeholder="mis. 3.75" inputMode="decimal" />
              <FieldError id="pf_gpa-error" message={errors.gpa} />
            </div>
            <div className="field">
              <label htmlFor="pf_experience_months">Pengalaman (bulan)</label>
              <input {...inputProps("experience_months")} type="number" step="1" min="0" placeholder="mis. 24" inputMode="numeric" />
              <FieldError id="pf_experience_months-error" message={errors.experience_months} />
            </div>
          </div>
        </fieldset>

        <fieldset className="cv-import">
          <legend>Isi profil otomatis dari CV</legend>
          <p className="hint">
            Unggah CV (.txt / .pdf). Sistem mentranskripsikan teksnya dan mengusulkan isian
            profil — tidak ada yang tersimpan sebelum Anda meninjau dan menekan “Terapkan”.
          </p>
          <div className="field">
            <label htmlFor="pf_cv_file">Berkas CV</label>
            <input
              id="pf_cv_file"
              type="file"
              accept=".txt,.pdf"
              disabled={extracting || saving}
              onChange={(e) => void handleCvChange(e.target.files?.[0] ?? null)}
            />
          </div>
          <p className="hint" role="status">
            {cvInfo || (cvFileName ? `Berkas terpilih: ${cvFileName}` : "")}
          </p>
          {showPreview && extractResult ? (
            <div className="autofill-preview" aria-label="Pratinjau hasil transkripsi CV">
              {Object.keys(extractResult.fields).length ? (
                <>
                  <dl className="autofill-list">
                    {PROFILE_FIELDS.filter((f) => f.key in extractResult.fields).map((f) => (
                      <div key={f.key} className="autofill-row">
                        <dt>{f.label}</dt>
                        <dd>
                          {f.key === "gpa"
                            ? Number(extractResult.fields[f.key]).toFixed(2)
                            : String(extractResult.fields[f.key])}
                        </dd>
                      </div>
                    ))}
                  </dl>
                  <div className="row-actions">
                    <button type="button" className="btn small" onClick={applyExtracted}>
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
        </fieldset>

        <button type="submit" className="btn big" disabled={saving}>
          {saving ? "Menyimpan…" : "Simpan Profil"}
        </button>
        {message ? (
          <p className={`message ${message.kind}`} role="alert" aria-live="polite">
            {message.text}
          </p>
        ) : null}
      </form>
    </div>
  );
}
