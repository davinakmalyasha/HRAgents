# career-web — Hubungkan Perusahaan Anda dalam 10 menit

Folder ini adalah **satu-satunya yang dibutuhkan perusahaan baru**: clone repo,
isi konfigurasi, jalankan migrasi, build, lalu server halaman karir + API lamaran
siap dipakai. Server ditulis Rust (axum + sqlx); folder ini juga memuat skema
PostgreSQL/Supabase, berkas konfigurasi contoh, dan seed lowongan.

Backend data bersifat **plug-in** — pilih salah satu, sisanya boleh menyusul:

| Pilihan | Cocok untuk | Konfigurasi kunci |
|---|---|---|
| **A. JSON (dev)** | Coba pertama kali, tanpa database | `CAREER_WEB_STORE=json`, data di `DATA_DIR` |
| **B. PostgreSQL lokal** | Server sendiri / Laragon / Docker PG | `CAREER_WEB_STORE=postgres`, `DATABASE_URL` lokal |
| **C. Supabase** | Terkelola, tanpa urus server PG | `CAREER_WEB_STORE=postgres`, `DATABASE_URL` = pooler Supabase |

Auth juga plug-in: **lokal** (akun + kata sandi argon2 di server kita) atau
**Supabase Auth** (sign-up/sign-in lewat GoTrue REST dari server, akun
dicerminkan lokal, sesi cookie lokal). Storage CV plug-in: **pg** (bytea di DB), **fs** (berkas di `DATA_DIR/cvs`),
atau **supabase** (Supabase Storage bucket).

> Nama variabel env di bawah ini adalah kontrak konfigurasi folder ini
> (`BIND`, `DATABASE_URL`, `AUTH_PROVIDER`, `CV_STORAGE`, …). Bila build Rust
> memakai nama lain, sesuaikan di `.env` — lihat tabel konfigurasi §7.

---

## 1. Persiapan (sekali)

Butuh: Rust toolchain stabil, Node.js 18+ (untuk build frontend & generator
seed), dan — hanya untuk pilihan B/C — `psql` (PostgreSQL 14+; Supabase otomatis).

```bash
git clone <repo-perusahaan> career-web
cd career-web
cp .env.example .env        # Windows: copy .env.example .env
```

Lalu edit `.env`: sesuaikan pilihan backend pada §2–§5 (`SESSION_SECRET`
opsional — lihat §4.1). **`.env` jangan pernah masuk git** (sudah di-ignore).

## 2. Pilih backend data

### A. JSON — dev tanpa database (mulai di sini untuk uji 10 menit)

```env
CAREER_WEB_STORE=json
DATA_DIR=./data
```

Tidak ada langkah SQL. Server membaca `seed/jobs.json` untuk daftar lowongan
dan menyimpan lamaran/akun/CV di `DATA_DIR`. Cukup untuk demo & pengembangan.

### B. PostgreSQL lokal

Buat database kosong, lalu terapkan migrasi **berurutan**:

```bash
createdb career_web                                   # atau via Laragon/pgAdmin
export DATABASE_URL=postgresql://postgres@127.0.0.1:5432/career_web
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f migrations/0001_init.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f migrations/0002_seed_jobs.sql
```

Windows PowerShell: `$env:DATABASE_URL="postgresql://postgres@127.0.0.1:5432/career_web"`.

```env
CAREER_WEB_STORE=postgres
DATABASE_URL=postgresql://postgres@127.0.0.1:5432/career_web
```

Migrasi bersifat **idempotent-ish**: aman dijalankan ulang (`IF NOT EXISTS`,
seed `ON CONFLICT DO NOTHING`) dan tidak menimpa edit perusahaan.

### C. Supabase

1. Buat proyek di [supabase.com](https://supabase.com) dashboard.
2. **SQL Editor → New query**: tempel isi `migrations/0001_init.sql`, Run;
   lalu `migrations/0002_seed_jobs.sql`, Run. (Atau pakai `psql` dengan
   connection string pooler dari *Project Settings → Database*.)
3. Ambil nilai di *Project Settings → API*: `SUPABASE_URL`, `SUPABASE_ANON_KEY`,
   `SUPABASE_SERVICE_KEY`. Connection string pooler (port `6543`) menjadi
   `DATABASE_URL` — jangan memakai connection string direct bila server di balik NAT.

```env
CAREER_WEB_STORE=postgres
# Contoh bentuk (ganti project-ref & password dengan milik perusahaan):
DATABASE_URL=postgresql://postgres.<project-ref>:<password>@aws-0-<region>.pooler.supabase.com:6543/postgres
```

`seed/seed.sql` adalah copy identik `0002_seed_jobs.sql` (dibuat generator yang sama).

## 3. (Opsional) Regenerasi seed lowongan

`0002_seed_jobs.sql` dibuat dari `tools/career-web/seed/jobs.json` (referensi
harness) oleh `migrations/seed-from-json.mjs`. Setelah JSON lowongan berubah:

```bash
node migrations/seed-from-json.mjs   # menulis ulang 0002_seed_jobs.sql + seed/seed.sql
```

Kriteria FAD tiap lowongan disimpan di kolom `jobs.requirements` (jsonb) persis
bentuk objek `fad` JSON: `{min_gpa_centi, required_majors[], min_experience_months, min_accreditation}`.

## 4. Pilih auth

### Lokal (`AUTH_PROVIDER=local`, default)

Akun kandidat disimpan server kita: kata sandi sebagai **hash argon2
self-describing** di `accounts.password_hash` (tidak pernah teks biasa; kolom
NULL bila auth Supabase), sesi sebagai cookie `HttpOnly` dengan token acak —
di database hanya `sha256(token)` yang disimpan (`sessions.token_hash`).
`SESSION_SECRET` bersifat opsional/direservasi: sesi memakai token acak
256-bit dan di database hanya `sha256(token)` yang disimpan, jadi secret
tidak dicampur ke hash sesi. Bila kosong/placeholder server tetap jalan
dengan peringatan startup (rotasi secret tidak menginvalidasi sesi lama).

### Supabase Auth (`AUTH_PROVIDER=supabase`)

Desain terimplementasi: **server-side** — browser hanya bicara ke server
Rust kita (cookie `cw_session` yang sama); server memanggil GoTrue REST
(`SUPABASE_URL/auth/v1/signup` dan `.../token?grant_type=password`) dengan
anon key sebagai header `apikey`, mencerminkan akun ke tabel `accounts`
(`password_hash` NULL, `supabase_id` = uuid user Supabase, unik), lalu
menerbitkan sesi lokal. Frontend tidak pernah memanggil Supabase langsung.

1. Dashboard Supabase → **Authentication → Providers**: aktifkan **Email**.
2. Isi `SUPABASE_URL`, `SUPABASE_ANON_KEY`, `SUPABASE_SERVICE_KEY` di `.env`
   (hanya dibaca server Rust). **Service-role key hanya di server** — jangan
   pernah taruh di frontend/JS; anon key pun hanya dipakai server-side di
   desain ini.
3. Verifikasi: register lewat halaman karir membuat user di Supabase
   Authentication **dan** baris cermin di `accounts` dengan `supabase_id`
   terisi.

## 5. Pilih storage CV

```env
CV_STORAGE=pg         # bytea di cv_documents.content (paling sederhana)
# CV_STORAGE=fs       # berkas di DATA_DIR/cvs, storage_path = nama berkas
# CV_STORAGE=supabase # Supabase Storage: buat bucket privat SUPABASE_STORAGE_BUCKET
```

Untuk `supabase`: Dashboard → **Storage → New bucket** `career-cvs` (**private**);
server membaca/menulis lewat service-role key. Kolom `cv_documents` mencatat
`storage_backend`, `storage_path` (path lokal atau object key), `sha256`,
`size_bytes`, dan `extracted_text` (transkrip teks yang masuk ekspor).

## 6. Build frontend + jalankan server

```bash
# Frontend (sekali build per perubahan UI; sesuaikan bila package manager berbeda)
cd frontend && npm ci && npm run build && cd ..

# Server Rust
cargo run --release        # atau binary hasil build di target/release/
```

Server membaca `.env` (atau berkas pada `CAREER_WEB_CONFIG`) dan menyajikan
`FRONTEND_DIST` (default `./frontend/dist`). Buka `http://127.0.0.1:18741/`
(sesuai `BIND`).

## 7. Verifikasi

```bash
curl http://127.0.0.1:18741/api/health    # -> {"ok":true}
curl http://127.0.0.1:18741/api/jobs      # -> daftar lowongan (2 seed: Software Engineer, HR Officer)
```

Bila memakai PostgreSQL/Supabase, cek cepat di `psql "$DATABASE_URL"`:

```sql
SELECT count(*) FROM jobs;       -- 2 setelah 0002_seed_jobs.sql
SELECT count(*) FROM accounts;   -- 0 untuk database baru
```

## 8. Tabel konfigurasi

Presedensi: **env proses > `.env` > TOML (`CAREER_WEB_CONFIG`) > default server**.
`config.example.toml` adalah cermin TOML dari daftar ini.

| Variabel env | Kunci TOML | Default contoh | Arti |
|---|---|---|---|
| `BIND` | `server.bind` | `127.0.0.1:18741` | Alamat:port HTTP server |
| `CAREER_WEB_CONFIG` | `server.config` | *(kosong)* | Path `config.toml` opsional |
| `DATA_DIR` | `server.data_dir` | `./data` | Data JSON dev & CV backend `fs` |
| `FRONTEND_DIST` | `server.frontend_dist` | `./frontend/dist` | Folder hasil build frontend |
| `SESSION_SECRET` | `server.session_secret` | placeholder | Opsional/direservasi; sesi memakai token acak + `sha256(token)` — placeholder hanya memicu peringatan |
| `CAREER_WEB_STORE` | `store.backend` | `json` | `json` (dev) \| `postgres` |
| `DATABASE_URL` | `store.database_url` | lokal contoh | Koneksi PostgreSQL/Supabase |
| `AUTH_PROVIDER` | `auth.provider` | `local` | `local` \| `supabase` |
| `SUPABASE_URL` | `auth.supabase_url` | — | URL proyek Supabase (mode supabase) |
| `SUPABASE_ANON_KEY` | `auth.supabase_anon_key` | — | Anon key (boleh di frontend) |
| `SUPABASE_SERVICE_KEY` | `auth.supabase_service_key` | — | Service-role key (**server saja**) |
| `CV_STORAGE` | `storage.cv_backend` | `pg` | `pg` \| `fs` \| `supabase` |
| `SUPABASE_STORAGE_BUCKET` | `storage.supabase_bucket` | `career-cvs` | Bucket Storage untuk CV |

## 9. Skema database

7 tabel inti (lihat `migrations/0001_init.sql`
untuk definisi lengkap, `CHECK`, `UNIQUE`, trigger `updated_at`, dan komentar
per tabel). Nama kolom mengikuti harness referensi `tools/career-web/server.mjs`
persis: profil kandidat 10 field (`full_name,email,phone,major,university,
accreditation,gpa→gpa_centi,experience_months,address,headline`), lamaran
berbentuk ekspor (`external_id`, `gpa_centi`, `consent`, `submitted_at`, psikotes
`{source,dominant_bucket,aptitude_bp,passed_standard,external_ref}`), dan
kepemilikan lewat tabel `application_owners` (cermin sidecar
`application-owners.json`). IPK selalu integer centi 0–400 (`gpa = gpa_centi/100`).

```mermaid
erDiagram
    accounts ||--o{ applications : "account_id (saat melamar, nullable)"
    accounts ||--|{ application_owners : "memiliki"
    accounts ||--o{ sessions : "sesi auth lokal"
    jobs ||--o{ applications : "job_id"
    applications ||--|| application_owners : "tepat satu pemilik"
    applications ||--o| cv_documents : "dokumen CV"
    applications ||--o{ assessments : "psikotes"

    jobs {
        text id PK
        text title
        text org_unit
        text location
        text employment_type
        text description
        jsonb requirements
        date posted_on
        date expires_on
        text status
        timestamptz created_at
        timestamptz updated_at
    }
    accounts {
        uuid id PK
        citext email UK
        text password_hash "NULL bila Supabase"
        text full_name
        text phone
        text major
        text university
        text accreditation
        int gpa_centi
        int experience_months
        text address
        text headline
        uuid supabase_id UK
        timestamptz created_at
        timestamptz updated_at
    }
    applications {
        uuid id PK
        text external_id UK
        text job_id FK
        text job_title
        uuid account_id FK
        text full_name
        citext email
        text phone
        text source
        text recruitment_source
        text major
        text university
        text accreditation
        int gpa_centi
        int experience_months
        text address
        text headline
        boolean consent
        timestamptz consent_at
        text status
        timestamptz submitted_at
        timestamptz created_at "GENERATED = submitted_at"
    }
    application_owners {
        uuid application_id PK
        uuid account_id FK
    }
    cv_documents {
        uuid id PK
        uuid application_id UK
        text filename
        text mime
        bigint size_bytes
        text storage_backend
        text storage_path
        bytea content
        text extracted_text
        text sha256
        timestamptz created_at
    }
    assessments {
        uuid id PK
        uuid application_id FK
        text candidate_id
        text kind
        text source
        jsonb payload
        boolean passed_standard
        timestamptz created_at
    }
    sessions {
        text token_hash PK
        uuid account_id FK
        timestamptz expires_at
        timestamptz created_at
    }
```

Catatan keputusan skema yang perlu diketahui integrator:

- `applications.id` uuid internal; **`external_id`** (`WEB-0001`, …) adalah id
  yang tampil di API/ekspor dan kunci tabel pemilik di layered server.
- `applications.source` = asal teknis (`web|seed|import`); label ekspor Node
  (`Web Karir`, `Jobstreet`, …) disimpan di `recruitment_source`.
- `assessments` unik per `(application_id, kind)` dengan semantik **last-wins**
  (pengiriman psikotes kedua menimpa pertama, seperti harness Node).
- Email memakai **`citext`** (unik/match case-insensitive). Bila ekstensi
  `citext` tidak tersedia di PostgreSQL perusahaan, ganti tipe `email` menjadi
  `text` dan tambahkan `UNIQUE (lower(email))` — indeks `lower(email)` pada
  `applications` sudah disiapkan.

## 10. Keamanan

- **Service-role key (`SUPABASE_SERVICE_KEY`) hanya di server.** Jangan disalin
  ke `.env` frontend, bundle JS, atau repo. Anon key boleh di frontend, tapi
  lihat catatan RLS di bawah.
- **RLS menyala di semua tabel tanpa policy untuk `anon`** — kunci anon tidak
  bisa membaca data apa pun secara langsung. Server Rust terhubung sebagai
  pemilik tabel / **service role** (di Supabase `service_role` *bypass* RLS;
  migrasinya juga memasang policy permissive khusus role itu). Perusahaan yang
  tetap ingin akses browser-langsung-ke-Supabase **wajib menulis policy RLS
  sendiri per tabel** — jalur yang dianjurkan adalah semua akses lewat server
  Rust kita, yang menegakkan kepemilikan (pemilik asing → 404) dan validasi.
- Kata sandi: hash **argon2** satu arah di `accounts.password_hash`; sesi lokal
  hanya menyimpan `sha256(token)` di `sessions` — token mentah di cookie
  `HttpOnly; SameSite=Lax` saja, dan hilang saat logout/kedaluwarsa.
- `.env`, `data/`, hasil build, dan `target/` sudah di-`.gitignore`-kan.
  Jangan commit kredensial, `.env` asli, atau data pribadi nyata.

## 11. Struktur folder

```
career-web/
├── README.md               # dokumen ini
├── .env.example            # contoh konfigurasi env (salin ke .env)
├── config.example.toml     # cermin konfigurasi TOML
├── migrations/
│   ├── 0001_init.sql       # skema inti (tabel, indeks, RLS, trigger)
│   ├── 0002_seed_jobs.sql  # GENERATED dari seed/jobs.json (2 lowongan contoh)
│   └── seed-from-json.mjs  # generator 0002 + seed/seed.sql
├── seed/
│   ├── seed.sql            # copy identik 0002_seed_jobs.sql
│   └── jobs.json           # sumber lowongan JSON (dijaga pemilik seed Rust)
├── src/  Cargo.toml        # server Rust (axum+sqlx) — dirawat tim server
├── frontend/               # aplikasi web — hasil build di frontend/dist/
└── data/                   # runtime backend JSON/fs (diabaikan git)
```

## 12. Troubleshooting

| Gejala | Penyebab umum & perbaikan |
|---|---|
| `bind: address already in use` / port sibuk | Proses lain memakai `BIND`. Hentikan proses itu, atau ganti port di `BIND` (mis. `127.0.0.1:18742`) dan sesuaikan URL. |
| Server gagal start, error koneksi database | `DATABASE_URL` salah (host/port/user/password, atau Supabase pooler port `6543` vs direct `5432`). Uji: `psql "$DATABASE_URL" -c 'select 1'`. |
| `GET /api/jobs` kosong / tabel tidak ada | Migrasi belum jalan: jalankan `0001_init.sql` lalu `0002_seed_jobs.sql` (§2). Untuk backend JSON, cek `seed/jobs.json` ada. |
| `relation "jobs" does not exist` | Sama seperti di atas — atau `DATABASE_URL` menunjuk database lain dari yang dimigrasi. |
| Login lokal gagal semua akun | Bukan `SESSION_SECRET` (server tetap jalan; lihat §4.1). Penyebab umum: kata sandi salah, akun belum terdaftar, atau sesi lama kedaluwarsa — hapus cookie `cw_session` lalu coba lagi. |
| CV tidak terunduh (mode `supabase`/`fs`) | Bucket `SUPABASE_STORAGE_BUCKET` belum dibuat/private, service key salah, atau path `DATA_DIR/cvs` tidak tertulis. Cek `cv_documents.storage_path`. |
| Extension `citext`/`pgcrypto` gagal | PostgreSQL perusahaan membatasi ekstensi: hubungi admin DB; fallback email `text + UNIQUE(lower(email))` (§9). Di Supabase keduanya tersedia. |

## 13. Batasan & roadmap

- Skema ini v1 untuk satu perusahaan per deployment (satu `DATABASE_URL` =
  satu perusahaan). Belum ada multi-tenancy.
- Psikotes adalah simulasi web (`kind='psikotes'`); instrumen psikologi
  tervalidasi di luar cakupan folder ini.
- **Koneksi aplikasi desktop HRAgents** (impor ekspor
  `hragents-web-applications/1` ke alur rekrutmen desktop) dirancang lewat
  **ADR terpisah** — folder ini hanya menyediakan format ekspor yang sama
  seperti harness referensi agar impor lama tetap kompatibel.
