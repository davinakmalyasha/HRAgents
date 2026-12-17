-- Seed lowongan contoh — GENERATED, jangan edit manual.
-- Sumber: tools/career-web/seed/jobs.json (dibaca oleh migrations/seed-from-json.mjs)
-- Regenerate: node migrations/seed-from-json.mjs  (atau dengan path input eksplisit)
-- Idempotent: baris dengan id yang sudah ada dilewati (tidak menimpa perubahan perusahaan).
-- Kolom requirements (jsonb) menyimpan kriteria FAD persis seperti objek `fad` di JSON:
--   {min_gpa_centi, required_majors[], min_experience_months, min_accreditation}
-- posted_on/expires_on diisi NULL bila tidak ada di JSON (null = tidak ada batas kedaluwarsa).

BEGIN;

INSERT INTO jobs (id, title, org_unit, location, employment_type, description, requirements, posted_on, expires_on, status)
VALUES ('job-seed-001', 'Software Engineer', 'Teknologi', 'Jakarta', 'full_time', 'Merancang, membangun, dan memelihara aplikasi web serta layanan backend. Bekerja sama dengan tim produk dan QA dalam siklus pengembangan perangkat lunak.', '{"min_gpa_centi":300,"required_majors":["Informatika","Sistem Informasi","Teknik Komputer"],"min_experience_months":12,"min_accreditation":"B"}'::jsonb, NULL, NULL, 'open')
ON CONFLICT (id) DO NOTHING;

INSERT INTO jobs (id, title, org_unit, location, employment_type, description, requirements, posted_on, expires_on, status)
VALUES ('job-seed-002', 'HR Officer', 'Human Resources', 'Jakarta', 'full_time', 'Menangani rekrutmen, seleksi, onboarding, dan administrasi HR sehari-hari, termasuk dokumentasi karyawan dan koordinasi dengan unit terkait.', '{"min_gpa_centi":300,"required_majors":["Psikologi","Manajemen","Hukum"],"min_experience_months":0,"min_accreditation":"B"}'::jsonb, NULL, NULL, 'open')
ON CONFLICT (id) DO NOTHING;

COMMIT;
