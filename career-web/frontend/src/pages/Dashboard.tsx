import { useCallback, useEffect, useState } from "react";
import * as api from "../api";
import { useAuth, userDisplayName } from "../auth";
import { EmptyState, ErrorState, LoginPrompt, ProgressBar, SkeletonPanel } from "../components/ui";
import { formatDate, toCount, toPct } from "../format";
import { Link } from "../router";
import type { Overview, Profile } from "../types";

const PROFILE_KEYS: (keyof Profile)[] = [
  "full_name",
  "email",
  "phone",
  "major",
  "university",
  "accreditation",
  "gpa",
  "experience_months",
  "address",
  "headline",
];

function computeCompleteness(profile: Profile | undefined): number {
  if (!profile) return 0;
  let filled = 0;
  for (const key of PROFILE_KEYS) {
    const value = profile[key];
    const isFilled =
      key === "experience_months" ? Number(value) > 0 : value !== null && value !== undefined && String(value).trim() !== "";
    if (isFilled) filled += 1;
  }
  return Math.round((filled / PROFILE_KEYS.length) * 100);
}

export default function Dashboard() {
  const { me, loading: authLoading } = useAuth();
  const [data, setData] = useState<Overview | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const overview = await api.getOverview();
      setData(overview);
    } catch (err) {
      setData(null);
      setError(err instanceof Error ? err.message : "Ringkasan dashboard gagal dimuat.");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (me) void load();
    else setLoading(false);
  }, [me, load, reloadKey]);

  const retry = useCallback(() => setReloadKey((k) => k + 1), []);

  if (authLoading) {
    return (
      <>
        <h1>Dashboard Pelamar</h1>
        <SkeletonPanel lines={5} />
      </>
    );
  }

  if (!me) {
    return (
      <>
        <h1>Dashboard Pelamar</h1>
        <p className="hint">Ringkasan lamaran dan psikotes Anda.</p>
        <LoginPrompt
          next="/dashboard"
          text="Dashboard menampilkan kelengkapan profil, lamaran Anda, dan status psikotes. Masuk untuk melihat ringkasan Anda."
        />
      </>
    );
  }

  if (loading) {
    return (
      <>
        <h1>Dashboard Pelamar</h1>
        <p className="status-line" role="status">Memuat ringkasan dashboard…</p>
        <SkeletonPanel lines={6} />
      </>
    );
  }

  if (error || !data) {
    return (
      <>
        <h1>Dashboard Pelamar</h1>
        <ErrorState
          title="Gagal memuat ringkasan dashboard"
          message={
            error?.includes("tidak ditemukan") || error?.includes("404")
              ? "Ringkasan dashboard belum tersedia. Silakan coba lagi sebentar lagi — lamaran dan profil Anda tetap dapat dibuka dari menu di atas."
              : (error ?? "Ringkasan dashboard belum dapat dimuat.")
          }
          onRetry={retry}
        />
      </>
    );
  }

  const profile = data.profile ?? me.profile;
  const pct =
    data.profile_completeness_pct !== undefined && data.profile_completeness_pct !== null
      ? toPct(data.profile_completeness_pct)
      : computeCompleteness(profile);
  const total = toCount(data.applications_total);
  const pending = toCount(data.psikotes_pending);
  const done = toCount(data.psikotes_done);
  const latest = data.latest_application ?? null;
  const greetingName = profile.full_name || userDisplayName(me);

  return (
    <>
      <h1>Dashboard Pelamar</h1>
      <p className="hint">
        {greetingName
          ? `Halo, ${greetingName} — berikut ringkasan lamaran dan psikotes Anda.`
          : "Berikut ringkasan lamaran dan psikotes Anda."}
      </p>

      <div className="dashboard-grid">
        <article className="card">
          <h2>Kelengkapan profil</h2>
          <p className="stat-number">{pct}%</p>
          <ProgressBar pct={pct} label="Kelengkapan profil" />
          {pct >= 100 ? (
            <p className="hint">Profil Anda sudah lengkap. Isian ini membantu formulir lamaran terisi otomatis.</p>
          ) : (
            <p className="row-actions">
              <Link className="btn small" to="/profile">
                Lengkapi profil
              </Link>
            </p>
          )}
        </article>

        <article className="card">
          <h2>Total lamaran</h2>
          <p className="stat-number">{total}</p>
          <p className="hint">Lamaran yang sudah Anda kirim dan tertaut ke akun ini.</p>
          <p className="row-actions">
            <Link className="btn small" to="/applications">
              Lihat Lamaran Saya
            </Link>
          </p>
        </article>

        <article className="card">
          <h2>Psikotes</h2>
          <p className="stat-line">
            <strong>{pending}</strong> belum dikerjakan · <strong>{done}</strong> sudah dikerjakan
          </p>
          <p className="hint">
            {pending > 0
              ? "Ada lamaran yang menunggu psikotes — kerjakan agar hasilnya melekat pada lamaran Anda."
              : "Tidak ada lamaran yang menunggu psikotes."}
          </p>
          <p className="row-actions">
            <Link className="btn small" to="/psikotes">
              Kerjakan Psikotes
            </Link>
          </p>
        </article>
      </div>

      <article className="card dashboard-latest">
        <h2>Lamaran terakhir</h2>
        {latest && latest.external_id ? (
          <>
            <h3>{latest.job_title || latest.external_id}</h3>
            <p className="hint">
              {latest.external_id} · terkirim {formatDate(latest.submitted_at)}
            </p>
            <p>
              {latest.has_psikotes ? (
                <span className="badge ok">✓ Psikotes sudah dikerjakan</span>
              ) : (
                <span className="badge neutral">Psikotes belum dikerjakan</span>
              )}
            </p>
            <p className="row-actions">
              <Link
                className="btn small"
                to={`/psikotes?application=${encodeURIComponent(latest.external_id)}`}
              >
                {latest.has_psikotes ? "Ulangi Psikotes" : "Kerjakan Psikotes"}
              </Link>
              <Link className="btn ghost small" to="/applications">
                Lihat Lamaran Saya
              </Link>
            </p>
          </>
        ) : (
          <EmptyState
            title="Belum ada lamaran"
            text="Anda belum mengirim lamaran. Mulai dari daftar lowongan, lalu klik “Lamar Posisi Ini” pada posisi yang Anda inginkan."
          >
            <Link className="btn small" to="/">
              Lihat Lowongan
            </Link>
          </EmptyState>
        )}
      </article>

      <article className="card dashboard-actions">
        <h2>Menu cepat</h2>
        <p className="row-actions">
          <Link className="btn ghost" to="/profile">
            Profil
          </Link>
          <Link className="btn ghost" to="/applications">
            Lamaran Saya
          </Link>
          <Link className="btn ghost" to="/psikotes">
            Psikotes
          </Link>
        </p>
      </article>
    </>
  );
}
