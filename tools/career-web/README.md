# career-web — harness uji halaman karir web

Harness uji **standalone** yang mensimulasikan halaman karir web tempat kandidat
melamar. Hasil lamaran diekspor dalam format JSON yang sama dengan yang dikonsumsi
backend desktop HRAgents untuk diimpor ke alur rekrutmen. Harness ini dibuat untuk
pengujian lokal saja — **bukan production**.

- Node.js >= 18, **tanpa dependensi npm eksternal** (hanya stdlib Node).
- Server terikat hanya ke `127.0.0.1` (localhost).
- Semua data seed bersifat **sintesis** (nama karangan, email `@example.com`) — tidak ada orang nyata.

## Menjalankan

Dari direktori ini (`tools/career-web/`):

```bash
# 1) Buat data contoh deterministik (seed/jobs.json, seed/cvs/CV-01.txt..CV-20.txt,
#    seed/seed-applications.json, seed/seed-expected.json)
npm run seed        # atau: node seed.mjs

# 2) Uji ujung-ke-ujung otomatis (jobs -> apply -> psikotes -> export)
npm run eval        # atau: node eval.mjs

# 3) Jalankan server uji, lalu buka http://127.0.0.1:18741/
npm run start       # atau: node server.mjs
```

Alternatif tanpa npm:

```bash
node seed.mjs
node eval.mjs
node server.mjs
```

## Konfigurasi lingkungan

| Variabel | Default | Keterangan |
|---|---|---|
| `CAREER_WEB_PORT` | `18741` | Port HTTP (hanya `127.0.0.1`). |
| `CAREER_WEB_DATA` | `./data` | Direktori penyimpanan `applications.json` (dibuat bila belum ada). Isi `data/` diabaikan git. |

## Endpoint

| Method & path | Keterangan |
|---|---|
| `GET /` | `index.html` — halaman karir berbahasa Indonesia. |
| `GET /app.js`, `GET /styles.css` | Aset frontend. |
| `GET /api/health` | `{"ok":true}`. |
| `GET /api/jobs` | Membaca `<data>/jobs.json` bila ada, jika tidak `seed/jobs.json`. Berkas dibaca ulang setiap request (bukan hanya saat boot), jadi mengganti `jobs.json` langsung berlaku tanpa restart server. |
| `POST /api/apply` | JSON ≤ 2 MB. Wajib: `full_name`, `email`, `job_id`, `cv_text` tidak kosong dan `consent === true`; `job_id` yang tidak dikenal ditolak (400) dan `job_title` diambil dari data lowongan server, bukan dari body. IPK boleh dikirim sebagai `gpa` (angka 0–4.0, dikonversi ke `gpa_centi`), langsung sebagai `gpa_centi` (integer 0–400), atau tidak dikirim sama sekali (`gpa_centi: null` di ekspor). Server menetapkan `external_id` berurutan `WEB-0001`, `WEB-0002`, … (tersimpan di `data/applications.json`) dan `psikotes: null`. Respons: `{"id", "external_id"}`. |
| `POST /api/apply/:externalId/psikotes` | Body `{dominant_bucket, aptitude_bp, passed_standard}`. Server menyimpan `{source:"web_simulation", dominant_bucket, aptitude_bp, passed_standard, external_ref:"<id>-psikotes"}` dengan `passed_standard` dihitung server sebagai `aptitude_bp >= 6000`. **Pengiriman kedua untuk aplikasi yang sama menimpa hasil pertama (last-wins)** — tidak ada penolakan 409 dan tidak ada keep-first; hanya hasil terakhir yang muncul di ekspor. |
| `GET /api/export` | JSON unduhan format `hragents-web-applications/1` (lihat di bawah). |

Di halaman web, setelah lamaran terkirim, panel **Psikotes Simulasi** muncul:
12 soal forced-choice DISC (pilih A/B, ditotal per bucket D/I/S/C) dan 5 soal
deret angka aptitudo (`aptitude_bp = benar/5 × 10000`; lolos bila ≥ 6000).

## Format ekspor

```json
{
  "format": "hragents-web-applications/1",
  "exported_at": "<ISO 8601>",
  "applications": [
    {
      "external_id": "WEB-0001",
      "job_id": "job-seed-001",
      "job_title": "Software Engineer",
      "full_name": "...",
      "email": "...",
      "phone": "...",
      "source": "Web Karir | Jobstreet | LinkedIn | Lainnya",
      "major": "...",
      "university": "...",
      "accreditation": "Unggul | A | B | C",
      "gpa_centi": 375,
      "experience_months": 36,
      "address": "...",
      "headline": "...",
      "cv_filename": "CV-01.txt",
      "cv_text": "...",
      "consent": true,
      "submitted_at": "<ISO 8601>",
      "psikotes": null
    }
  ]
}
```

`psikotes` terisi menjadi
`{"source":"web_simulation","dominant_bucket":"D","aptitude_bp":8000,"passed_standard":true,"external_ref":"WEB-0001-psikotes"}`.

Format berkas lowongan (`seed/jobs.json`): array
`{id, title, org_unit, location, employment_type, description, fad:{min_gpa_centi, required_majors[], min_experience_months, min_accreditation}}`.

## Data seed & cakupan skenario

`node seed.mjs` bersifat deterministik (PRNG mulberry32, seed 42) dan menulis:

- `seed/jobs.json` — 2 lowongan:
  - `job-seed-001` **Software Engineer** (Teknologi, Jakarta, `full_time`; FAD: IPK ≥ 3.00,
    jurusan Informatika/Sistem Informasi/Teknik Komputer, pengalaman ≥ 12 bulan, akreditasi ≥ B).
  - `job-seed-002` **HR Officer** (Human Resources, Jakarta, `full_time`; FAD: IPK ≥ 3.00,
    jurusan Psikologi/Manajemen/Hukum, pengalaman ≥ 0 bulan, akreditasi ≥ B).
- `seed/cvs/CV-01.txt` … `CV-20.txt` — CV contoh berbahasa Indonesia; kandidat IT memakai
  kata kunci pemrograman, kandidat HR memakai kata kunci rekrutmen/HR.
- `seed/seed-applications.json` — 20 lamaran dalam format ekspor (12 IT, 8 HR;
  psikotes terisi pada 12 kandidat: 8 lolos, 4 gagal; `null` pada 8 kandidat lain).
- `seed/seed-expected.json` — array per kandidat:
  `{external_id, job_id, fad_expected:{eligible, major_ok, gpa_ok, accreditation_ok, experience_ok}, dck_complete, psikotes_passed_expected}`.

Aturan hitung `fad_expected` (inklusif pada batas): jurusan cocok bila nama jurusan
kandidat **mengandung** salah satu jurusan wajib (case-insensitive substring);
`gpa_ok` bila `gpa_centi >= min_gpa_centi`; akreditasi memakai peringkat
Unggul/A = 3, B = 2, C = 1; `experience_ok` bila `experience_months >= min_experience_months`;
`eligible` bila keempatnya benar. `dck_complete` berarti telepon, alamat, dan IPK terisi.
`psikotes_passed_expected` adalah `true`/`false` bila psikotes ada, `null` bila tidak ada.

Cakupan yang sengaja dibuat (external_id = urutan CV):

| Skenario | Kandidat |
|---|---|
| Lolos kuat semua gerbang | WEB-0001, WEB-0002 (IT); WEB-0013, WEB-0014, WEB-0020 (HR) |
| Batas IPK tepat 300 (= 3.00), tetap lolos | WEB-0003 (IT, juga pengalaman tepat 12 & akreditasi tepat B), WEB-0018 (HR) |
| Gagal IPK (275 / 290) | WEB-0004 (IT), WEB-0016 (HR) |
| Gagal jurusan | WEB-0005 Ilmu Komunikasi (IT), WEB-0017 Akuntansi (HR) |
| Gagal pengalaman (6 < 12 bulan) | WEB-0006 (IT) |
| Gagal akreditasi (C < B) | WEB-0007 (IT) |
| DCK tidak lengkap: tanpa telepon | WEB-0009 |
| DCK tidak lengkap: tanpa alamat | WEB-0010 |
| DCK tidak lengkap: tanpa IPK (`gpa_centi: null`, sekaligus gagal IPK) | WEB-0011 |
| Psikotes gagal (aptitudo < 6000) | WEB-0006 (4500), WEB-0008 (4000, padahal FAD lolos), WEB-0015 (5000), WEB-0019 (3500) |
| Psikotes lolos tepat batas 6000 | WEB-0003 |
| Kecocokan substring jurusan (`S1 Teknik Komputer dan Jaringan`) | WEB-0012 |

Ringkasan hitungan seed: FAD lolos 13 / gagal 7 — masing-masing kandidat yang gagal
hanya gagal pada satu gerbang (jurusan 2, IPK 3 termasuk yang `null`, akreditasi 1,
pengalaman 1); psikotes hadir 12 (lolos 8, gagal 4), tidak ada 8; DCK tidak lengkap 3.

## Batasan yang jujur

- **Harness uji, localhost saja.** Tanpa autentikasi, TLS, rate limiting, atau sanitasi
  produksi. Jangan dibuka ke jaringan, jangan dipakai dengan data pribadi nyata.
- **PDF dibaca apa adanya.** Browser membaca berkas dengan `FileReader.readAsText`;
  untuk PDF hasil teksnya bisa berupa sampah biner/tidak lengkap. Gunakan `.txt` untuk
  hasil yang bersih pada harness ini.
- **Penyimpanan JSON di satu berkas** (`data/applications.json`) tanpa kunci konkurensi —
  cukup untuk satu proses uji lokal, bukan untuk beban nyata.
- **Psikotes adalah simulasi**, bukan instrumen psikologi yang tervalidasi; skor aptitudo
  hanya berasal dari 5 soal deret angka buatan.
- Validasi server hanya sesuai kontrak harness (field wajib + consent + ukuran body +
  rentang IPK + `job_id` harus dikenal); `job_title` selalu diambil dari data lowongan
  server. Pengiriman psikotes kedua menimpa yang pertama (last-wins, lihat tabel endpoint).

## Berkas

- `server.mjs` — server HTTP lokal.
- `index.html`, `app.js`, `styles.css` — halaman karir (Bahasa Indonesia).
- `seed.mjs` — generator data contoh deterministik.
- `eval.mjs` — uji ujung-ke-ujung otomatis (server anak + direktori data sementara),
  termasuk asersi adversarial: consent hilang/`false`, field wajib hilang, `job_id` tak
  dikenal, batas IPK (4.01 ditolak, 4.0 dan 0 diterima, tanpa IPK → `null`), body > 2 MB
  (413), JSON rusak/`null` (400, server tetap hidup), batas psikotes 6000/5999, psikotes
  tak dikenal (404), penimpaan psikotes kedua, override `data/jobs.json`, dan kontrak ekspor.
- `seed/` — hasil keluaran seed (jobs, CV, aplikasi, ekspektasi).
- `data/` — data runtime server (diabaikan git).
