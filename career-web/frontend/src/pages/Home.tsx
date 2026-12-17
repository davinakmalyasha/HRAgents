import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import * as api from "../api";
import { ErrorState, SkeletonCards } from "../components/ui";
import { fadParts, formatExpiryDate, isJobClosed } from "../format";
import { Link } from "../router";
import type { Job } from "../types";

type SortMode = "title-asc" | "location-asc" | "expiry-asc";

function compareText(a: string | undefined, b: string | undefined): number {
  return String(a ?? "").localeCompare(String(b ?? ""), "id", { sensitivity: "base" });
}

export default function Home() {
  const [jobs, setJobs] = useState<Job[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);

  const [search, setSearch] = useState("");
  const [location, setLocation] = useState("");
  const [type, setType] = useState("");
  const [orgUnit, setOrgUnit] = useState("");
  const [sort, setSort] = useState<SortMode>("title-asc");
  const jobsSectionRef = useRef<HTMLDivElement>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const list = await api.getJobs();
      setJobs(list);
    } catch (err) {
      setJobs([]);
      setError(err instanceof Error ? err.message : "Gagal memuat lowongan.");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load, reloadKey]);

  const retry = useCallback(() => setReloadKey((k) => k + 1), []);

  const locations = useMemo(
    () => [...new Set(jobs.map((j) => j.location).filter(Boolean) as string[])].sort((a, b) => compareText(a, b)),
    [jobs],
  );
  const types = useMemo(
    () => [...new Set(jobs.map((j) => j.employment_type).filter(Boolean) as string[])].sort((a, b) => compareText(a, b)),
    [jobs],
  );
  const orgUnits = useMemo(
    () => [...new Set(jobs.map((j) => j.org_unit).filter(Boolean) as string[])].sort((a, b) => compareText(a, b)),
    [jobs],
  );

  const openJobs = useMemo(() => jobs.filter((j) => !isJobClosed(j)), [jobs]);
  const openLocationCount = useMemo(
    () => new Set(openJobs.map((j) => j.location).filter(Boolean)).size,
    [openJobs],
  );

  const visible = useMemo(() => {
    const q = search.trim().toLowerCase();
    const filtered = jobs.filter((job) => {
      if (location && job.location !== location) return false;
      if (type && job.employment_type !== type) return false;
      if (orgUnit && job.org_unit !== orgUnit) return false;
      if (!q) return true;
      const haystack = [job.title, job.org_unit, job.location, job.employment_type, job.description]
        .filter(Boolean)
        .join(" ")
        .toLowerCase();
      return haystack.includes(q);
    });
    const byTitle = (a: Job, b: Job) => compareText(a.title, b.title) || compareText(a.location, b.location);
    const byLocation = (a: Job, b: Job) => compareText(a.location, b.location) || compareText(a.title, b.title);
    const byExpiry = (a: Job, b: Job) => {
      const ea = a.expires_on ?? "9999-12-31";
      const eb = b.expires_on ?? "9999-12-31";
      return ea < eb ? -1 : ea > eb ? 1 : byTitle(a, b);
    };
    const sorted = [...filtered];
    if (sort === "location-asc") sorted.sort(byLocation);
    else if (sort === "expiry-asc") sorted.sort(byExpiry);
    else sorted.sort(byTitle);
    return sorted;
  }, [jobs, search, location, type, orgUnit, sort]);

  const hasActiveFilter = Boolean(search || location || type || orgUnit || sort !== "title-asc");
  const clearFilters = () => {
    setSearch("");
    setLocation("");
    setType("");
    setOrgUnit("");
    setSort("title-asc");
  };

  const scrollToJobs = () => {
    jobsSectionRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
  };

  return (
    <>
      <div className="hero">
        <h1>Temukan lowongan yang sesuai untuk Anda</h1>
        <p>
          Telusuri posisi yang terbuka, buka detailnya, lalu klik <strong>Lamar Posisi Ini</strong>.
          Formulir lamaran hanya muncul di halaman detail posisi — dan Anda dapat mengisi sebagian
          isian secara otomatis dari CV, lalu meninjau hasilnya sebelum mengirim.
        </p>
        <p className="hero-cta">
          <button type="button" className="btn big" onClick={scrollToJobs}>
            Lihat Lowongan
          </button>
        </p>
        <ul className="hero-chips" aria-label="Ringkasan lowongan">
          <li className="chip-stat">
            <strong>{loading ? "…" : openJobs.length}</strong> lowongan terbuka
          </li>
          <li className="chip-stat">
            <strong>{loading ? "…" : openLocationCount}</strong> lokasi
          </li>
          <li className="chip-stat">
            <strong>{loading ? "…" : jobs.length}</strong> total posisi
          </li>
        </ul>
      </div>

      <section className="steps" aria-labelledby="cara-melamar-heading">
        <h2 id="cara-melamar-heading">Cara Melamar</h2>
        <ol className="steps-grid">
          <li className="card step-card">
            <span className="step-number" aria-hidden="true">1</span>
            <h3>Pilih posisi</h3>
            <p>
              Temukan lowongan yang sesuai, buka detailnya, lalu klik <strong>Lamar</strong> untuk
              menuju formulir lamaran pada halaman posisi tersebut.
            </p>
          </li>
          <li className="card step-card">
            <span className="step-number" aria-hidden="true">2</span>
            <h3>Isi formulir lamaran</h3>
            <p>
              Isi formulirnya dan unggah CV. Anda juga dapat mengisi formulir otomatis dari CV —
              hasilnya selalu ditinjau dulu sebelum dikirim.
            </p>
          </li>
          <li className="card step-card">
            <span className="step-number" aria-hidden="true">3</span>
            <h3>Masuk &amp; kerjakan psikotes</h3>
            <p>
              Masuk ke akun Anda, buka <strong>Lamaran Saya</strong>, lalu kerjakan psikotes dari
              lamaran yang sudah terkirim agar hasilnya melekat pada lamaran Anda.
            </p>
          </li>
        </ol>
      </section>

      <div ref={jobsSectionRef} className="toolbar" role="search">
        <div className="field grow">
          <label htmlFor="jobSearch">Cari lowongan</label>
          <input
            id="jobSearch"
            type="search"
            value={search}
            placeholder="mis. Software Engineer, Jakarta…"
            autoComplete="off"
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
        <div className="field">
          <label htmlFor="filterOrg">Unit</label>
          <select id="filterOrg" value={orgUnit} onChange={(e) => setOrgUnit(e.target.value)}>
            <option value="">Semua unit</option>
            {orgUnits.map((value) => (
              <option key={value} value={value}>{value}</option>
            ))}
          </select>
        </div>
        <div className="field">
          <label htmlFor="filterLocation">Lokasi</label>
          <select id="filterLocation" value={location} onChange={(e) => setLocation(e.target.value)}>
            <option value="">Semua lokasi</option>
            {locations.map((value) => (
              <option key={value} value={value}>{value}</option>
            ))}
          </select>
        </div>
        <div className="field">
          <label htmlFor="filterType">Jenis</label>
          <select id="filterType" value={type} onChange={(e) => setType(e.target.value)}>
            <option value="">Semua jenis</option>
            {types.map((value) => (
              <option key={value} value={value}>{value}</option>
            ))}
          </select>
        </div>
        <div className="field">
          <label htmlFor="sortJobs">Urutkan</label>
          <select id="sortJobs" value={sort} onChange={(e) => setSort(e.target.value as SortMode)}>
            <option value="title-asc">Judul A-Z</option>
            <option value="location-asc">Lokasi A-Z</option>
            <option value="expiry-asc">Berakhir paling dekat</option>
          </select>
        </div>
      </div>

      {loading ? (
        <>
          <p className="status-line" role="status">Memuat lowongan…</p>
          <SkeletonCards count={6} />
        </>
      ) : error ? (
        <ErrorState title="Lowongan gagal dimuat" message={error} onRetry={retry} />
      ) : (
        <>
          <p className="status-line" role="status">
            {jobs.length === 0
              ? "Belum ada lowongan yang tersedia."
              : visible.length === jobs.length
                ? `Menampilkan ${visible.length} lowongan`
                : `Menampilkan ${visible.length} dari ${jobs.length} lowongan`}
          </p>

          {visible.length === 0 ? (
            <div className="empty-state card">
              <h3>{jobs.length === 0 ? "Belum ada lowongan tersedia" : "Tidak ada lowongan yang cocok"}</h3>
              <p>
                {jobs.length === 0
                  ? "Lowongan baru akan muncul di sini. Silakan kunjungi lagi nanti."
                  : "Coba ubah kata kunci atau filter di atas."}
              </p>
              {hasActiveFilter ? (
                <button type="button" className="btn ghost" onClick={clearFilters}>
                  Hapus filter
                </button>
              ) : null}
            </div>
          ) : (
            <div className="job-grid">
              {visible.map((job) => {
                const closed = isJobClosed(job);
                const parts = fadParts(job);
                return (
                  <article key={job.id} className={closed ? "job-card is-closed" : "job-card"}>
                    <h3>
                      <Link to={`/jobs/${encodeURIComponent(job.id)}`}>{job.title}</Link>
                    </h3>
                    {closed ? (
                      <p className="closed-line">
                        <span className="badge closed">
                          <span aria-hidden="true">⛔</span> Ditutup
                        </span>
                      </p>
                    ) : null}
                    <ul className="job-meta">
                      {job.org_unit ? <li>Unit: {job.org_unit}</li> : null}
                      {job.location ? <li>Lokasi: {job.location}</li> : null}
                      {job.employment_type ? <li>Jenis: {job.employment_type}</li> : null}
                      {job.expires_on ? <li>Berakhir pada {formatExpiryDate(job)}</li> : null}
                    </ul>
                    {job.description ? <p className="job-desc">{job.description}</p> : null}
                    {parts.length ? <p className="fad-line">{parts.join(" · ")}</p> : null}
                    {closed ? (
                      <button type="button" className="btn" disabled>
                        Lowongan ditutup
                      </button>
                    ) : (
                      <Link className="btn" to={`/jobs/${encodeURIComponent(job.id)}`}>
                        Lamar Posisi Ini
                      </Link>
                    )}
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
