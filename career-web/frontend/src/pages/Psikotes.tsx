import { useCallback, useEffect, useMemo, useState } from "react";
import * as api from "../api";
import { useAuth } from "../auth";
import { EmptyState, ErrorState, LoginPrompt, SkeletonPanel, useToast } from "../components/ui";
import { Link, type Route } from "../router";
import type { PsikotesResult } from "../api";
import type { MyApplication } from "../types";

// Questions mirrored from the legacy career-web harness (app.js).
const DISC_QUESTIONS: { prompt: string; options: { label: string; bucket: string }[] }[] = [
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

const APTITUDE_QUESTIONS: { sequence: number[]; answer: number }[] = [
  { sequence: [2, 4, 8, 16], answer: 32 },
  { sequence: [3, 6, 9, 12], answer: 15 },
  { sequence: [5, 10, 20, 40], answer: 80 },
  { sequence: [100, 90, 80, 70], answer: 60 },
  { sequence: [7, 14, 28, 56], answer: 112 },
];

const BUCKET_LABELS: Record<string, string> = {
  D: "D — Dominan (tegas, berani mengambil keputusan)",
  I: "I — Influencer (antusias, mudah bergaul)",
  S: "S — Stabil (tenang, konsisten)",
  C: "C — Cermat (teliti, sistematis)",
};

export default function PsikotesPage({ route }: { route: Route }) {
  const { me, loading: authLoading } = useAuth();
  const toast = useToast();
  const [applications, setApplications] = useState<MyApplication[] | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const [selected, setSelected] = useState("");
  const [disc, setDisc] = useState<Record<number, string>>({});
  const [aptitude, setAptitude] = useState<Record<number, string>>({});
  const [message, setMessage] = useState<{ kind: "ok" | "error"; text: string } | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [result, setResult] = useState<PsikotesResult | null>(null);

  const wanted = useMemo(() => route.query.get("application") ?? "", [route.query]);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.getMyApplications();
      setApplications(list);
      if (list.length) {
        const initial = wanted && list.some((app) => app.external_id === wanted)
          ? wanted
          : list[0].external_id;
        setSelected((prev) => prev || initial);
      }
    } catch (err) {
      setApplications(null);
      setError(err instanceof Error ? err.message : "Gagal memuat lamaran.");
    } finally {
      setLoading(false);
    }
  }, [wanted]);

  useEffect(() => {
    if (me) void load();
    else setLoading(false);
  }, [me, load, reloadKey]);

  const retry = useCallback(() => setReloadKey((k) => k + 1), []);

  if (authLoading) {
    return (
      <>
        <h1>Psikotes Simulasi</h1>
        <SkeletonPanel lines={6} />
      </>
    );
  }

  if (!me) {
    const next = wanted ? `/psikotes?application=${encodeURIComponent(wanted)}` : "/psikotes";
    return (
      <>
        <h1>Psikotes Simulasi</h1>
        <LoginPrompt
          next={next}
          title="Psikotes hanya untuk pelamar yang masuk"
          text="Masuk atau daftar, lalu kerjakan psikotes dari halaman Lamaran Saya. Hasil tersimpan pada lamaran Anda."
        />
      </>
    );
  }

  if (loading) {
    return (
      <>
        <h1>Psikotes Simulasi</h1>
        <p className="status-line" role="status">Memuat lamaran…</p>
        <SkeletonPanel lines={6} />
      </>
    );
  }

  if (error || !applications) {
    return (
      <>
        <h1>Psikotes Simulasi</h1>
        <ErrorState title="Lamaran gagal dimuat" message={error ?? "Gagal memuat lamaran."} onRetry={retry} />
      </>
    );
  }

  if (applications.length === 0) {
    return (
      <>
        <h1>Psikotes Simulasi</h1>
        <EmptyState
          title="Anda belum memiliki lamaran"
          text="Buka daftar lowongan, pilih posisi, lalu klik “Lamar”. Psikotes dikerjakan dari lamaran yang sudah terkirim."
        >
          <Link className="btn" to="/">
            Lihat lowongan
          </Link>
        </EmptyState>
      </>
    );
  }

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    setMessage(null);
    setResult(null);

    if (!selected) {
      setMessage({
        kind: "error",
        text: "Pilih lamaran terlebih dahulu. Jika belum ada, kirim lamaran dari halaman detail lowongan.",
      });
      return;
    }

    const tally: Record<string, number> = { D: 0, I: 0, S: 0, C: 0 };
    for (let i = 0; i < DISC_QUESTIONS.length; i += 1) {
      const value = disc[i];
      if (!value) {
        setMessage({ kind: "error", text: "Jawab semua 12 pertanyaan gaya kerja terlebih dahulu." });
        return;
      }
      tally[value] = (tally[value] ?? 0) + 1;
    }
    const dominantBucket = ["D", "I", "S", "C"].reduce(
      (best, bucket) => ((tally[bucket] ?? 0) > (tally[best] ?? 0) ? bucket : best),
      "D",
    );

    let correct = 0;
    for (let i = 0; i < APTITUDE_QUESTIONS.length; i += 1) {
      const raw = (aptitude[i] ?? "").trim();
      if (raw === "") {
        setMessage({ kind: "error", text: "Isi semua 5 jawaban deret angka terlebih dahulu." });
        return;
      }
      const value = Number(raw);
      if (!Number.isFinite(value)) {
        setMessage({ kind: "error", text: `Jawaban deret angka nomor ${i + 1} harus berupa angka.` });
        return;
      }
      if (value === APTITUDE_QUESTIONS[i].answer) correct += 1;
    }

    const aptitudeBp = Math.round((correct / APTITUDE_QUESTIONS.length) * 10000);

    setSubmitting(true);
    try {
      const submitted = await api.submitPsikotes(selected, {
        dominant_bucket: dominantBucket,
        aptitude_bp: aptitudeBp,
      });
      setResult(submitted);
      const stored = submitted.psikotes ?? {};
      setMessage({
        kind: "ok",
        text: `Hasil psikotes simulasi terkirim untuk ${selected}: dominan ${stored.dominant_bucket ?? dominantBucket}, skor aptitudo ${stored.aptitude_bp ?? aptitudeBp} bp (${stored.passed_standard ? "memenuhi standar" : "di bawah standar"}).`,
      });
      toast.success("Hasil psikotes terkirim.");
    } catch (err) {
      setMessage({
        kind: "error",
        text: `Gagal mengirim hasil psikotes: ${err instanceof Error ? err.message : "tidak diketahui"}`,
      });
    } finally {
      setSubmitting(false);
    }
  };

  const storedBp = result?.psikotes?.aptitude_bp;
  const storedBucket = result?.psikotes?.dominant_bucket;
  const passed = result?.psikotes?.passed_standard;
  const scorePct = typeof storedBp === "number" ? Math.round((storedBp / 10000) * 100) : null;

  return (
    <div className="card psikotes-panel">
      <h1>Psikotes Simulasi</h1>
      <p role="status">
        Pilih lamaran, jawab semua soal, lalu kirim. Hasil simulasi tersimpan pada lamaran terpilih
        dan dapat diulang (hasil terakhir yang berlaku).
      </p>
      <div className="field">
        <label htmlFor="psikotesApplication">Lamaran</label>
        <select
          id="psikotesApplication"
          value={selected}
          disabled={submitting}
          onChange={(e) => {
            setSelected(e.target.value);
            setResult(null);
            setMessage(null);
          }}
        >
          {applications.map((app) => (
            <option key={app.external_id} value={app.external_id}>
              {`${app.job_title || app.job_id || app.external_id} (${app.external_id})${app.has_psikotes ? " — psikotes sudah dikerjakan" : ""}`}
            </option>
          ))}
        </select>
      </div>

      <form onSubmit={handleSubmit} noValidate aria-busy={submitting}>
        <fieldset>
          <legend>Bagian 1 — Gaya kerja (pilih satu pada setiap baris)</legend>
          <p className="hint">Pilih kata yang paling menggambarkan diri Anda.</p>
          <div>
            {DISC_QUESTIONS.map((question, index) => (
              <div key={index} className="disc-question">
                <p>
                  {index + 1}. {question.prompt}
                </p>
                <div className="disc-options" role="radiogroup" aria-label={`Pertanyaan gaya kerja ${index + 1}`}>
                  {question.options.map((option, optionIndex) => (
                    <label key={option.bucket + option.label}>
                      <input
                        type="radio"
                        name={`disc-${index}`}
                        value={option.bucket}
                        checked={disc[index] === option.bucket}
                        disabled={submitting}
                        onChange={() => setDisc((prev) => ({ ...prev, [index]: option.bucket }))}
                      />
                      <span>
                        {optionIndex === 0 ? "A" : "B"}. {option.label}
                      </span>
                    </label>
                  ))}
                </div>
              </div>
            ))}
          </div>
        </fieldset>

        <fieldset>
          <legend>Bagian 2 — Deret angka (isi satu angka untuk setiap soal)</legend>
          {APTITUDE_QUESTIONS.map((question, index) => (
            <div key={index} className="aptitude-question field">
              <label htmlFor={`aptitude-${index}`}>
                {index + 1}. Lanjutkan deret berikut:{" "}
                <span className="sequence">{question.sequence.join(", ")}, ?</span>
              </label>
              <input
                id={`aptitude-${index}`}
                name={`aptitude-${index}`}
                type="number"
                step="1"
                inputMode="numeric"
                value={aptitude[index] ?? ""}
                disabled={submitting}
                aria-label={`Jawaban soal deret angka nomor ${index + 1}`}
                onChange={(e) => setAptitude((prev) => ({ ...prev, [index]: e.target.value }))}
              />
            </div>
          ))}
        </fieldset>

        <button type="submit" className="btn big" disabled={submitting}>
          {submitting ? "Mengirim hasil…" : "Kirim Hasil Psikotes"}
        </button>
        {message ? (
          <p className={`message ${message.kind}`} role="alert" aria-live="polite">
            {message.text}
          </p>
        ) : null}
      </form>

      {result ? (
        <section className="psikotes-result" aria-labelledby="psikotes-result-heading">
          <h2 id="psikotes-result-heading">Hasil psikotes simulasi</h2>
          <dl className="summary-list">
            <dt>Lamaran</dt>
            <dd>{result.external_id || selected}</dd>
            <dt>Gaya kerja dominan</dt>
            <dd>{BUCKET_LABELS[storedBucket ?? ""] ?? storedBucket ?? "—"}</dd>
            <dt>Skor aptitudo</dt>
            <dd>
              {typeof storedBp === "number" ? `${storedBp} bp (${scorePct}%)` : "—"}
            </dd>
            <dt>Status standar</dt>
            <dd>
              {passed ? (
                <span className="badge ok">✓ Memenuhi standar simulasi (≥ 6000 bp)</span>
              ) : (
                <span className="badge warn">Di bawah standar simulasi (&lt; 6000 bp)</span>
              )}
            </dd>
          </dl>
          {typeof storedBp === "number" ? (
            <div className="score-band" aria-hidden="true">
              <div className="score-band-track">
                <div
                  className={`score-band-fill${passed ? " is-pass" : " is-below"}`}
                  style={{ width: `${Math.max(0, Math.min(100, Math.round((storedBp / 10000) * 100)))}%` }}
                />
                <span className="score-band-threshold" style={{ left: "60%" }} />
              </div>
              <div className="score-band-labels">
                <span>0 bp</span>
                <span>batas 6000 bp</span>
                <span>10000 bp</span>
              </div>
            </div>
          ) : null}
          <p className="hint">
            Hasil ini adalah simulasi untuk latihan dan tersimpan pada lamaran terpilih. Hasil
            terakhir yang dikirim adalah yang berlaku.
          </p>
          <p className="row-actions">
            <Link className="btn ghost small" to="/applications">
              Lihat Lamaran Saya
            </Link>
          </p>
        </section>
      ) : null}
    </div>
  );
}
