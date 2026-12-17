import { useCallback, useEffect, useState } from "react";
import * as api from "../api";
import { useAuth } from "../auth";
import { EmptyState, ErrorState, LoginPrompt, SkeletonPanel } from "../components/ui";
import { formatDate } from "../format";
import { Link } from "../router";
import type { MyApplication } from "../types";

type Filter = "all" | "pending" | "done";

export default function Applications() {
  const { me, loading: authLoading } = useAuth();
  const [applications, setApplications] = useState<MyApplication[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);
  const [filter, setFilter] = useState<Filter>("all");

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.getMyApplications();
      setApplications(list);
    } catch (err) {
      setApplications([]);
      setError(err instanceof Error ? err.message : "Gagal memuat lamaran.");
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
        <h1>Lamaran Saya</h1>
        <SkeletonPanel lines={5} />
      </>
    );
  }

  if (!me) {
    return (
      <>
        <h1>Lamaran Saya</h1>
        <LoginPrompt
          next="/applications"
          text="Setelah masuk, lamaran Anda, status psikotes, dan tombol pengerjaannya muncul di sini."
        />
      </>
    );
  }

  if (loading) {
    return (
      <>
        <h1>Lamaran Saya</h1>
        <p className="status-line" role="status">Memuat lamaran…</p>
        <SkeletonPanel lines={5} />
      </>
    );
  }

  if (error) {
    return (
      <>
        <h1>Lamaran Saya</h1>
        <ErrorState title="Lamaran gagal dimuat" message={error} onRetry={retry} />
      </>
    );
  }

  const filtered =
    filter === "pending"
      ? applications.filter((app) => !app.has_psikotes)
      : filter === "done"
        ? applications.filter((app) => Boolean(app.has_psikotes))
        : applications;

  const filteredEmptyText =
    filter === "pending"
      ? {
          title: "Tidak ada lamaran yang menunggu psikotes",
          text: "Semua lamaran Anda sudah mengerjakan psikotes. Lamaran baru yang belum psikotes akan muncul di sini.",
        }
      : filter === "done"
        ? {
            title: "Belum ada psikotes yang dikerjakan",
            text: "Lamaran yang sudah mengerjakan psikotes akan muncul di sini. Kerjakan psikotes dari lamaran Anda untuk melihatnya.",
          }
        : {
            title: "Tidak ada lamaran pada filter ini",
            text: "Coba tampilkan semua lamaran.",
          };

  const chip = (value: Filter, label: string) => (
    <button
      key={value}
      type="button"
      className={`chip${filter === value ? " is-active" : ""}`}
      aria-pressed={filter === value}
      onClick={() => setFilter(value)}
    >
      {label}
    </button>
  );

  return (
    <>
      <h1>Lamaran Saya</h1>

      {applications.length === 0 ? (
        <EmptyState
          title="Belum ada lamaran"
          text="Mulai dari daftar lowongan, lalu klik “Lamar Posisi Ini” pada posisi yang Anda inginkan."
        >
          <Link className="btn" to="/">
            Lihat lowongan
          </Link>
        </EmptyState>
      ) : (
        <>
          <div className="filter-chips" role="group" aria-label="Filter lamaran berdasarkan status psikotes">
            {chip("all", "Semua")}
            {chip("pending", "Belum psikotes")}
            {chip("done", "Sudah psikotes")}
          </div>
          <p className="status-line" role="status">
            {filtered.length === applications.length
              ? `Menampilkan ${applications.length} lamaran`
              : `Menampilkan ${filtered.length} dari ${applications.length} lamaran`}
          </p>

          {filtered.length === 0 ? (
            <EmptyState title={filteredEmptyText.title} text={filteredEmptyText.text}>
              <button type="button" className="btn ghost" onClick={() => setFilter("all")}>
                Tampilkan semua lamaran
              </button>
            </EmptyState>
          ) : (
            <div className="applications-list">
              {filtered.map((app) => {
                const psikotes = app.psikotes ?? null;
                const done = Boolean(app.has_psikotes || psikotes);
                return (
                  <article key={app.external_id} className="card application-card">
                    <h3>{app.job_title || app.job_id || app.external_id}</h3>
                    <p className="hint">
                      {app.external_id} · terkirim {formatDate(app.submitted_at)}
                    </p>
                    <p>
                      {done && psikotes ? (
                        <span className={`badge ${psikotes.passed_standard ? "ok" : "warn"}`}>
                          {psikotes.passed_standard
                            ? `Psikotes selesai · dominan ${psikotes.dominant_bucket ?? "—"} · memenuhi standar`
                            : `Psikotes selesai · dominan ${psikotes.dominant_bucket ?? "—"} · di bawah standar simulasi`}
                        </span>
                      ) : done ? (
                        <span className="badge ok">Psikotes selesai</span>
                      ) : (
                        <span className="badge neutral">Psikotes belum dikerjakan</span>
                      )}
                    </p>
                    <p className="row-actions">
                      <Link
                        className="btn small"
                        to={`/psikotes?application=${encodeURIComponent(app.external_id)}`}
                      >
                        {done ? "Ulangi Psikotes" : "Kerjakan Psikotes"}
                      </Link>
                      <a
                        className="btn ghost small"
                        href={api.cvDownloadUrl(app.external_id)}
                      >
                        Unduh CV Saya
                      </a>
                      {app.job_id ? (
                        <Link className="btn ghost small" to={`/jobs/${encodeURIComponent(app.job_id)}`}>
                          Lihat lowongan
                        </Link>
                      ) : null}
                    </p>
                  </article>
                );
              })}
            </div>
          )}
        </>
      )}
    </>
  );
}
