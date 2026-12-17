-- career-web 0001_init — skema awal PostgreSQL/Supabase.
-- Target: PostgreSQL 14+ (Supabase = PG 15/16/17). Idempotent-ish: aman dijalankan
-- ulang (IF NOT EXISTS / DROP POLICY IF EXISTS). Jalankan: psql "$DATABASE_URL" -f 0001_init.sql
--
-- Konvensi nama mengikuti harness referensi tools/career-web/server.mjs persis
-- (bukan tebakan): profil 10 field overviewProfile/profileCompletenessPct =
-- full_name,email,phone,major,university,accreditation,gpa,experience_months,address,headline
-- (TIDAK ada linkedin/education_level di kode referensi). IPK disimpan sebagai
-- gpa_centi integer 0..400 di mana-mana (API profil: gpa = gpa_centi/100.0), sama
-- seperti bentuk ekspor aplikasi. Kata sandi lokal disimpan sebagai SATU kolom
-- password_hash self-describing (mis. PHC argon2) — JANGAN pisah salt/hash seperti
-- harness Node; NULL bila auth memakai Supabase. applications.submitted_at adalah
-- waktu kirim (sama dengan created_at; kolom created_at GENERATED selalu sama).

BEGIN;

CREATE EXTENSION IF NOT EXISTS pgcrypto;  -- gen_random_uuid() default (PG13+ sudah bawaan, tetap aman)
CREATE EXTENSION IF NOT EXISTS citext;    -- email case-insensitive. Fallback tanpa ekstensi:
                                          -- pakai text + UNIQUE(lower(email)); lihat catatan di README.

-- updated_at otomatis -------------------------------------------------------
CREATE OR REPLACE FUNCTION set_updated_at() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  NEW.updated_at := now();
  RETURN NEW;
END;
$$;

-- jobs ----------------------------------------------------------------------
-- requirements jsonb = kriteria FAD {min_gpa_centi, required_majors[],
-- min_experience_months, min_accreditation} (objek `fad` di seed/jobs.json).
-- posted_on/expires_on NULL = tanpa batas (server menolak lamaran bila expires_on lewat).
CREATE TABLE IF NOT EXISTS jobs (
  id              text PRIMARY KEY,
  title           text NOT NULL DEFAULT '',
  org_unit        text NOT NULL DEFAULT '',
  location        text NOT NULL DEFAULT '',
  employment_type text NOT NULL DEFAULT '',
  description     text NOT NULL DEFAULT '',
  requirements    jsonb NOT NULL DEFAULT '{}'::jsonb,
  posted_on       date,
  expires_on      date,
  status          text NOT NULL DEFAULT 'open'
                  CHECK (status IN ('open', 'draft', 'closed')),
  created_at      timestamptz NOT NULL DEFAULT now(),
  updated_at      timestamptz NOT NULL DEFAULT now()
);
DROP TRIGGER IF EXISTS trg_jobs_updated_at ON jobs;
CREATE TRIGGER trg_jobs_updated_at BEFORE UPDATE ON jobs
  FOR EACH ROW EXECUTE FUNCTION set_updated_at();
CREATE INDEX IF NOT EXISTS idx_jobs_status_expires ON jobs (status, expires_on);

-- accounts ------------------------------------------------------------------
-- Satu baris = akun kandidat. Profil 10 field Node diratakan jadi kolom.
-- email citext unik case-insensitive. password_hash NULL bila AUTH_PROVIDER=supabase
-- (identitasnya di Supabase, ditautkan lewat supabase_id). display_name = full_name.
CREATE TABLE IF NOT EXISTS accounts (
  id                 uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  email              citext NOT NULL UNIQUE,
  password_hash      text,
  full_name          text NOT NULL DEFAULT '',
  phone              text NOT NULL DEFAULT '',
  major              text NOT NULL DEFAULT '',
  university         text NOT NULL DEFAULT '',
  accreditation      text NOT NULL DEFAULT ''
                     CHECK (accreditation IN ('', 'Unggul', 'A', 'B', 'C')),
  gpa_centi          integer CHECK (gpa_centi IS NULL OR gpa_centi BETWEEN 0 AND 400),
  experience_months  integer NOT NULL DEFAULT 0 CHECK (experience_months >= 0),
  address            text NOT NULL DEFAULT '',
  headline           text NOT NULL DEFAULT '',
  supabase_id        uuid UNIQUE,
  created_at         timestamptz NOT NULL DEFAULT now(),
  updated_at         timestamptz NOT NULL DEFAULT now()
);
DROP TRIGGER IF EXISTS trg_accounts_updated_at ON accounts;
CREATE TRIGGER trg_accounts_updated_at BEFORE UPDATE ON accounts
  FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- applications --------------------------------------------------------------
-- Lamaran. id = uuid internal; external_id = id terbaca ekspor (WEB-0001, ...),
-- dibuat berurutan oleh server. job_title = snapshot judul saat melamar (bentuk
-- ekspor lama). source = asal teknis ('web'|'seed'|'import'); recruitment_source =
-- label bebas bentuk ekspor Node ('Web Karir'|'Jobstreet'|'LinkedIn'|'Lainnya', ...).
-- account_id = tautan akun SAAT melamar bila login (NULL untuk tamu); kepemilikan
-- final tetap di application_owners (klaim tamu->akun by email ada di sana).
-- cv_filename/cv_text TIDAK didenormalisasi di sini: sumber kebenaran cv_documents.
CREATE TABLE IF NOT EXISTS applications (
  id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  external_id       text NOT NULL UNIQUE,
  job_id            text NOT NULL REFERENCES jobs(id) ON DELETE RESTRICT,
  job_title         text NOT NULL DEFAULT '',
  account_id        uuid REFERENCES accounts(id) ON DELETE SET NULL,
  full_name         text NOT NULL DEFAULT '',
  email             citext NOT NULL DEFAULT '',
  phone             text NOT NULL DEFAULT '',
  source            text NOT NULL DEFAULT 'web'
                    CHECK (source IN ('web', 'seed', 'import')),
  recruitment_source text NOT NULL DEFAULT '',
  major             text NOT NULL DEFAULT '',
  university        text NOT NULL DEFAULT '',
  accreditation     text NOT NULL DEFAULT ''
                    CHECK (accreditation IN ('', 'Unggul', 'A', 'B', 'C')),
  gpa_centi         integer CHECK (gpa_centi IS NULL OR gpa_centi BETWEEN 0 AND 400),
  experience_months integer NOT NULL DEFAULT 0 CHECK (experience_months >= 0),
  address           text NOT NULL DEFAULT '',
  headline          text NOT NULL DEFAULT '',
  consent           boolean NOT NULL DEFAULT false,
  consent_at        timestamptz,
  status            text NOT NULL DEFAULT 'submitted'
                    CHECK (status IN ('submitted', 'reviewed', 'shortlisted', 'hired', 'rejected', 'withdrawn')),
  submitted_at      timestamptz NOT NULL DEFAULT now(),
  created_at        timestamptz GENERATED ALWAYS AS (submitted_at) STORED
);
CREATE INDEX IF NOT EXISTS idx_applications_account_id ON applications (account_id);
CREATE INDEX IF NOT EXISTS idx_applications_email_lower ON applications (lower(email));
CREATE INDEX IF NOT EXISTS idx_applications_job_id ON applications (job_id);
CREATE INDEX IF NOT EXISTS idx_applications_submitted_at ON applications (submitted_at DESC);

-- application_owners --------------------------------------------------------
-- Cermin sidecar application-owners.json Node: {external_id: account_id}.
-- PK application_id = tepat satu pemilik per lamaran. application_id menunjuk
-- applications.id (uuid); lapisan server memetakan ke external_id untuk API/ekspor.
CREATE TABLE IF NOT EXISTS application_owners (
  application_id uuid PRIMARY KEY REFERENCES applications(id) ON DELETE CASCADE,
  account_id     uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_application_owners_account_id ON application_owners (account_id);

-- cv_documents --------------------------------------------------------------
-- Satu dokumen per lamaran (UNIQUE application_id; lepas constraint ini bila
-- perusahaan butuh riwayat versi CV). storage_backend: 'pg' = content bytea di
-- DB, 'fs' = storage_path path lokal di DATA_DIR, 'supabase' = storage_path key
-- objek di bucket. extracted_text = transkrip cv_text bentuk ekspor (PDF/txt
-- hasil transkripsi server); content = bytes mentah unggahan hanya untuk 'pg'.
CREATE TABLE IF NOT EXISTS cv_documents (
  id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  application_id   uuid NOT NULL UNIQUE REFERENCES applications(id) ON DELETE CASCADE,
  filename         text NOT NULL DEFAULT '',
  mime             text NOT NULL DEFAULT '',
  size_bytes       bigint NOT NULL DEFAULT 0 CHECK (size_bytes >= 0),
  storage_backend  text NOT NULL CHECK (storage_backend IN ('pg', 'fs', 'supabase')),
  storage_path     text,
  content          bytea,
  extracted_text   text,
  sha256           text CHECK (sha256 IS NULL OR sha256 ~ '^[0-9a-f]{64}$'),
  created_at       timestamptz NOT NULL DEFAULT now(),
  CHECK (storage_backend <> 'pg' OR content IS NOT NULL),
  CHECK (storage_backend = 'pg' OR storage_path IS NOT NULL)
);

-- assessments ---------------------------------------------------------------
-- Hasil asesmen per lamaran, saat ini kind='psikotes'. payload jsonb menyimpan
-- objek lengkap bentuk Node {source, dominant_bucket, aptitude_bp, passed_standard,
-- external_ref}; passed_standard dipromosikan jadi kolom untuk query. UNIQUE
-- (application_id, kind): semantik Node last-wins (server upsert baris ini).
-- candidate_id nullable = referensi kandidat eksternal (mis. dari impor desktop).
CREATE TABLE IF NOT EXISTS assessments (
  id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
  application_id   uuid NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
  candidate_id     text,
  kind             text NOT NULL DEFAULT 'psikotes' CHECK (kind IN ('psikotes')),
  source           text NOT NULL DEFAULT 'web_simulation',
  payload          jsonb NOT NULL DEFAULT '{}'::jsonb,
  passed_standard  boolean,
  created_at       timestamptz NOT NULL DEFAULT now(),
  UNIQUE (application_id, kind)
);
CREATE INDEX IF NOT EXISTS idx_assessments_application_id ON assessments (application_id);

-- sessions ------------------------------------------------------------------
-- Sesi auth LOKAL saja: token_hash = sha256(token cookie) hex — token mentah
-- TIDAK PERNAH disimpan. Auth Supabase stateless (JWT) tidak memakai tabel ini.
CREATE TABLE IF NOT EXISTS sessions (
  token_hash text PRIMARY KEY,
  account_id uuid NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  expires_at timestamptz NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_sessions_account_id ON sessions (account_id);
CREATE INDEX IF NOT EXISTS idx_sessions_expires_at ON sessions (expires_at);

-- Row Level Security (RLS) — Supabase-ready ---------------------------------
-- RLS DINYALAKAN di semua tabel, TANPA policy untuk anon/authenticated: kunci
-- anon tidak bisa membaca apa pun secara default. Server Rust kita terhubung
-- sebagai pemilik tabel / role service (service_role di Supabase BYPASSRLS),
-- jadi alur normal tetap jalan. Perusahaan yang membuka akses langsung dari
-- browser memakai anon key WAJIB menulis policy sendiri per tabel (dan sebaiknya
-- tidak: akseskan data lewat server Rust). Di PostgreSQL lokal tanpa role
-- Supabase, blok DO di bawah melewati pembuatan policy dengan notice.
ALTER TABLE jobs               ENABLE ROW LEVEL SECURITY;
ALTER TABLE accounts           ENABLE ROW LEVEL SECURITY;
ALTER TABLE applications       ENABLE ROW LEVEL SECURITY;
ALTER TABLE application_owners ENABLE ROW LEVEL SECURITY;
ALTER TABLE cv_documents       ENABLE ROW LEVEL SECURITY;
ALTER TABLE assessments        ENABLE ROW LEVEL SECURITY;
ALTER TABLE sessions           ENABLE ROW LEVEL SECURITY;

DO $$
DECLARE
  t text;
BEGIN
  IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'service_role') THEN
    RAISE NOTICE 'role service_role tidak ada (PostgreSQL lokal) — policy service_role dilewati; di Supabase role ini selalu ada';
  ELSE
    FOREACH t IN ARRAY ARRAY['jobs','accounts','applications','application_owners','cv_documents','assessments','sessions'] LOOP
      EXECUTE format('DROP POLICY IF EXISTS %I ON %I', t || '_service_role_all', t);
      EXECUTE format('CREATE POLICY %I ON %I FOR ALL TO service_role USING (true) WITH CHECK (true)',
                     t || '_service_role_all', t);
    END LOOP;
  END IF;
END $$;

COMMENT ON TABLE jobs IS 'Lowongan. requirements jsonb = kriteria FAD {min_gpa_centi, required_majors[], min_experience_months, min_accreditation}.';
COMMENT ON TABLE accounts IS 'Akun kandidat. Profil 10 field Node diratakan; password_hash self-describing, NULL bila Supabase auth (supabase_id tertaut).';
COMMENT ON TABLE applications IS 'Lamaran. external_id (WEB-####) id ekspor; submitted_at=created_at; source teknis vs recruitment_source label ekspor.';
COMMENT ON TABLE application_owners IS 'Pemilik lamaran (1 per lamaran), cermin sidecar application-owners.json Node.';
COMMENT ON TABLE cv_documents IS 'Dokumen CV per lamaran; backend pg(bytea)/fs(path)/supabase(object key); extracted_text = cv_text ekspor.';
COMMENT ON TABLE assessments IS 'Hasil psikotes per lamaran (UNIQUE application_id+kind, last-wins); payload = objek Node lengkap.';
COMMENT ON TABLE sessions IS 'Sesi auth lokal: token_hash=sha256(token cookie); tidak dipakai untuk Supabase JWT.';

COMMIT;
