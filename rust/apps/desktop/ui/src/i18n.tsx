import { createContext, useContext, useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import { command, setFormatLocale } from "./api";
import { setRuntimeTranslator } from "./i18n-runtime";

export type Language = "en" | "id";
export type Theme = "light" | "dark" | "system";

/**
 * One typed catalog with an English and an Indonesian variant per key. Keeping
 * both variants in a single entry makes key parity structural: a missing
 * translation is a compile error and the i18n parity check cannot drift.
 */
const STRINGS = {
  app_tagline: {
    en: "Local-only HR cockpit. No cloud, no telemetry.",
    id: "Kokpit HR lokal. Tanpa cloud, tanpa telemetri.",
  },
  app_opening: { en: "Opening HRAgents…", id: "Membuka HRAgents…" },
  nav_today: { en: "Today", id: "Hari ini" },
  nav_hire: { en: "Hire", id: "Rekrut" },
  nav_people: { en: "People", id: "Karyawan" },
  nav_pay: { en: "Pay", id: "Gaji" },
  nav_attendance: { en: "Attendance", id: "Kehadiran" },
  nav_documents: { en: "Documents", id: "Dokumen" },
  nav_reports: { en: "Reports", id: "Laporan" },
  nav_ask: { en: "Ask", id: "Tanya" },
  nav_settings: { en: "Settings", id: "Pengaturan" },
  preview_badge: { en: "Browser preview · demo data", id: "Pratinjau browser · data demo" },
  lock: { en: "Lock", id: "Kunci" },
  sign_out: { en: "Sign out", id: "Keluar" },
  loading: { en: "Loading…", id: "Memuat…" },
  empty: { en: "Nothing here yet.", id: "Belum ada data." },
  retry: { en: "Retry", id: "Coba lagi" },
  confirm: { en: "Confirm", id: "Konfirmasi" },
  cancel: { en: "Cancel", id: "Batal" },
  close: { en: "Close", id: "Tutup" },

  status_active: { en: "active", id: "aktif" },
  status_probation: { en: "probation", id: "masa percobaan" },
  status_notice: { en: "notice", id: "pemberitahuan" },
  status_exited: { en: "exited", id: "keluar" },
  status_pending: { en: "pending", id: "menunggu" },
  status_approved: { en: "approved", id: "disetujui" },
  status_rejected: { en: "rejected", id: "ditolak" },
  status_completed: { en: "completed", id: "selesai" },
  status_cancelled: { en: "cancelled", id: "dibatalkan" },
  status_superseded: { en: "superseded", id: "digantikan" },
  status_draft: { en: "draft", id: "draf" },
  status_computed: { en: "computed", id: "dihitung" },
  status_sent: { en: "sent", id: "terkirim" },
  status_accepted: { en: "accepted", id: "diterima" },
  status_declined: { en: "declined", id: "ditolak" },
  status_expired: { en: "expired", id: "kedaluwarsa" },
  status_verified: { en: "verified", id: "terverifikasi" },
  status_unverified: { en: "unverified", id: "belum terverifikasi" },
  status_open: { en: "open", id: "terbuka" },
  status_closed: { en: "closed", id: "ditutup" },
  status_contained: { en: "contained", id: "terkendali" },
  status_notified: { en: "notified", id: "dinotifikasi" },
  status_done: { en: "done", id: "selesai" },
  status_skipped: { en: "skipped", id: "dilewati" },
  status_in_progress: { en: "in progress", id: "sedang berjalan" },
  status_summarized: { en: "summarized", id: "diringkas" },
  status_activated: { en: "activated", id: "diaktifkan" },
  status_queued: { en: "queued", id: "dalam antrean" },
  status_read: { en: "read", id: "dibaca" },
  status_dismissed: { en: "dismissed", id: "diabaikan" },
  status_terminated: { en: "terminated", id: "diakhiri" },
  status_ok: { en: "ok", id: "baik" },
  status_missing: { en: "missing", id: "tidak ada" },
  status_file_only: { en: "file only", id: "hanya berkas" },
  status_keychain_only: { en: "keychain only", id: "hanya keychain" },
  status_mismatch: { en: "mismatch", id: "tidak cocok" },
  status_invalid_mac: { en: "invalid MAC", id: "MAC tidak valid" },
  status_truncated: { en: "truncated", id: "terpotong" },
  status_diverged: { en: "diverged", id: "menyimpang" },
  status_unavailable: { en: "unavailable", id: "tidak tersedia" },
  status_urgent: { en: "urgent", id: "mendesak" },
  status_warning: { en: "warning", id: "peringatan" },
  status_info: { en: "info", id: "info" },
  status_monthly: { en: "monthly", id: "bulanan" },
  status_thr: { en: "THR", id: "THR" },
  status_final: { en: "final settlement", id: "penyelesaian akhir" },
  status_adjustment: { en: "adjustment", id: "penyesuaian" },

  error_E_LOCKED: { en: "The app is locked.", id: "Aplikasi terkunci." },
  error_E_STATE: { en: "The app state is unavailable.", id: "Status aplikasi tidak tersedia." },
  error_E_READ_STORE: { en: "The database could not be opened for reading.", id: "Database tidak dapat dibuka untuk dibaca." },
  error_E_SETUP: { en: "Installation setup is incomplete.", id: "Pemasangan belum selesai." },
  error_E_UNAUTHENTICATED: { en: "Authentication is required.", id: "Autentikasi diperlukan." },
  error_E_FORBIDDEN: { en: "This action is not allowed.", id: "Tindakan ini tidak diizinkan." },
  error_E_NOT_FOUND: { en: "The record was not found.", id: "Data tidak ditemukan." },
  error_E_VALIDATION: { en: "Check the highlighted values.", id: "Periksa nilai yang disorot." },
  error_E_CONFLICT: { en: "The record conflicts with its current state.", id: "Data bertentangan dengan status saat ini." },
  error_E_STORE: { en: "The database operation failed.", id: "Operasi database gagal." },
  error_E_EXPORT: { en: "The export failed.", id: "Ekspor gagal." },
  error_E_MONEY: { en: "The amount is invalid.", id: "Jumlah tidak valid." },
  error_E_PASSWORD: { en: "The password is invalid.", id: "Kata sandi tidak valid." },
  error_E_VAULT: { en: "The key vault is unavailable.", id: "Vault kunci tidak tersedia." },
  error_E_RECOVERY_KEY: { en: "The recovery key is invalid.", id: "Kunci pemulihan tidak valid." },
  error_E_DATE: { en: "The date is invalid.", id: "Tanggal tidak valid." },
  error_E_OPERATION: { en: "The operation is invalid or already running.", id: "Operasi tidak valid atau sedang berjalan." },
  error_E_JOIN: { en: "The background operation failed.", id: "Operasi latar belakang gagal." },
  error_E_PAYROLL_ALREADY_APPROVED: { en: "A payroll run for this period is already approved.", id: "Penggajian untuk periode ini sudah disetujui." },
  error_E_PAYROLL_CONFIRMATION_REQUIRED: { en: "Confirm every attendance-derived payroll decision.", id: "Konfirmasi setiap keputusan penggajian dari kehadiran." },
  error_E_PAYROLL_LEAVE_PAYOUT: { en: "Check the unused-leave payout inputs.", id: "Periksa input pembayaran cuti tidak terpakai." },
  error_E_PAYROLL_NOTE: { en: "A reason is required for manual payroll inputs.", id: "Alasan diperlukan untuk input penggajian manual." },
  error_E_COMPENSATION_MISSING: { en: "Set compensation before previewing payroll.", id: "Atur kompensi sebelum pratinjau penggajian." },
  error_E_STATUTORY_REVIEW_REQUIRED: { en: "A current named statutory review is required.", id: "Tinjauan statutori atas nama yang masih berlaku diperlukan." },
  error_E_THR_POLICY_REQUIRED: { en: "Confirm the THR absence policy.", id: "Konfirmasi kebijakan ketidakhadiran THR." },
  error_E_THR_PPH21_POLICY_REQUIRED: { en: "Confirm the THR PPh 21 policy.", id: "Konfirmasi kebijakan PPh 21 THR." },
  error_E_RATE_TABLE_OVERLAP: { en: "The rate-table effective range overlaps another table.", id: "Rentang berlaku tabel tarif bertumpang tindih." },
  error_E_RATE_SOURCE: { en: "A source note is required to verify the table.", id: "Catatan sumber diperlukan untuk memverifikasi tabel." },
  error_E_AUDIT_ANCHOR: { en: "Audit anchor verification blocked sign-in.", id: "Verifikasi jangkar audit memblokir masuk." },
  error_E_AUDIT_ANCHOR_REPAIR: { en: "Only a partial audit anchor can be repaired.", id: "Hanya jangkar audit parsial yang dapat diperbaiki." },
  error_E_AUDIT_ANCHOR_REANCHOR: { en: "This anchor state requires restore, not re-anchor.", id: "Status jangkar ini memerlukan pemulihan, bukan jangkar ulang." },
  error_E_EMPLOYEE_RETENTION_BLOCKED: { en: "Employee retention action is blocked.", id: "Tindakan retensi karyawan diblokir." },
  error_E_RETENTION_CONFIRMATION: { en: "The employee number confirmation does not match.", id: "Konfirmasi nomor karyawan tidak cocok." },
  error_E_RETENTION_REASON: { en: "A detailed retention reason is required.", id: "Alasan retensi yang rinci diperlukan." },
  error_E_ARCHIVE_PASSPHRASE: { en: "The archive passphrase is too short.", id: "Frasa sandi arsip terlalu pendek." },
  error_E_ARCHIVE_PASSPHRASE_MISMATCH: { en: "The archive passphrase confirmation does not match.", id: "Konfirmasi frasa sandi arsip tidak cocok." },
  error_E_ARCHIVE_PATH: { en: "Choose an archive destination.", id: "Pilih tujuan arsip." },
  error_E_OFFER_STATE: { en: "The offer is not in a valid state for this action.", id: "Status penawaran tidak valid untuk tindakan ini." },
  error_E_CONSENT_WITHDRAWN: { en: "Withdrawn consent cannot be silently restored.", id: "Persetujuan yang ditarik tidak dapat dipulihkan diam-diam." },
  error_E_CONSENT_NOT_GRANTED: { en: "Consent has not been granted.", id: "Persetujuan belum diberikan." },

  common_save: { en: "Save", id: "Simpan" },
  common_save_changes: { en: "Save changes", id: "Simpan perubahan" },
  common_saving: { en: "Saving…", id: "Menyimpan…" },
  common_edit: { en: "Edit", id: "Ubah" },
  common_delete: { en: "Delete", id: "Hapus" },
  common_remove: { en: "Remove", id: "Hapus" },
  common_add: { en: "Add", id: "Tambah" },
  common_verify: { en: "Verify", id: "Verifikasi" },
  common_verifying: { en: "Verifying…", id: "Memverifikasi…" },
  common_preview: { en: "Preview", id: "Pratinjau" },
  common_upload: { en: "Upload", id: "Unggah" },
  common_download: { en: "Download", id: "Unduh" },
  common_read: { en: "Read", id: "Baca" },
  common_dismiss: { en: "Dismiss", id: "Abaikan" },
  common_clear: { en: "Clear", id: "Bersihkan" },
  common_release: { en: "Release", id: "Lepaskan" },
  common_approve: { en: "Approve", id: "Setujui" },
  common_reject: { en: "Reject", id: "Tolak" },
  common_execute: { en: "Execute", id: "Jalankan" },
  common_contain: { en: "Contain", id: "Tangani" },
  common_report: { en: "Report", id: "Laporkan" },
  common_send: { en: "Send", id: "Kirim" },
  common_finish: { en: "Finish", id: "Selesaikan" },
  common_activate: { en: "Activate", id: "Aktifkan" },
  common_summarize: { en: "Summarize", id: "Ringkas" },
  common_record: { en: "Record", id: "Catat" },
  common_reload: { en: "Reload", id: "Muat ulang" },
  common_select: { en: "Select…", id: "Pilih…" },
  common_yes: { en: "Yes", id: "Ya" },
  common_no: { en: "No", id: "Tidak" },
  common_not_set: { en: "Not set", id: "Belum diatur" },
  common_optional: { en: "Optional", id: "Opsional" },
  common_reason: { en: "Reason", id: "Alasan" },
  common_password: { en: "Password", id: "Kata sandi" },
  common_current_password: { en: "Current password", id: "Kata sandi saat ini" },
  common_new_password: { en: "New password", id: "Kata sandi baru" },
  common_confirm_password: { en: "Confirm password", id: "Konfirmasi kata sandi" },
  common_username: { en: "Username", id: "Nama pengguna" },
  common_name: { en: "Name", id: "Nama" },
  common_title: { en: "Title", id: "Judul" },
  common_type: { en: "Type", id: "Jenis" },
  common_status: { en: "Status", id: "Status" },
  common_date: { en: "Date", id: "Tanggal" },
  common_start: { en: "Start", id: "Mulai" },
  common_end: { en: "End", id: "Selesai" },
  common_effective: { en: "Effective", id: "Berlaku" },
  common_effective_from: { en: "Effective from", id: "Berlaku mulai" },
  common_effective_to: { en: "Effective to", id: "Berlaku sampai" },
  common_kind: { en: "Kind", id: "Jenis" },
  common_note: { en: "Note", id: "Catatan" },
  common_source: { en: "Source", id: "Sumber" },
  common_job: { en: "Job", id: "Lowongan" },
  common_employee: { en: "Employee", id: "Karyawan" },
  common_employee_number: { en: "Employee number", id: "Nomor karyawan" },
  common_department: { en: "Org unit", id: "Unit organisasi" },
  common_this_installation: { en: "This installation", id: "Instalasi ini" },
  common_loading: { en: "Loading…", id: "Memuat…" },
  common_loading_preview: { en: "Loading preview…", id: "Memuat pratinjau…" },
  common_no_results: { en: "No matches", id: "Tidak ada hasil" },

  app_skip_content: { en: "Skip to content", id: "Lewati ke konten" },
  app_nav_primary: { en: "Primary", id: "Utama" },
  app_workspace: { en: "Workspace", id: "Ruang kerja" },
  app_hr_operator: { en: "HR operator", id: "Operator HR" },
  app_hr_cockpit: { en: "HR cockpit", id: "Kokpit HR" },
  app_search_placeholder: {
    en: "Search people, candidates, documents…",
    id: "Cari karyawan, kandidat, dokumen…",
  },
  app_search_aria: { en: "Global search", id: "Pencarian global" },
  app_searching: { en: "Searching…", id: "Mencari…" },
  app_search_results: { en: "Search results", id: "Hasil pencarian" },
  app_notifications: { en: "Notifications", id: "Notifikasi" },
  app_notifications_unread: {
    en: "Notifications, {count} unread",
    id: "Notifikasi, {count} belum dibaca",
  },
  app_audited: { en: "audited", id: "diaudit" },
  app_shortcuts: { en: "shortcuts", id: "pintasan" },
  app_keyboard_shortcuts: { en: "Keyboard shortcuts", id: "Pintasan papan ketik" },
  app_lock_shortcut: { en: "Ctrl+Shift+L to lock", id: "Ctrl+Shift+L untuk mengunci" },
  app_session_expired: {
    en: "Your session ended (12-hour limit). Sign in again to continue.",
    id: "Sesi Anda berakhir (batas 12 jam). Masuk lagi untuk melanjutkan.",
  },
  app_notifications_subtitle: {
    en: "Deadline-driven reminders from local records. Nothing leaves this machine.",
    id: "Pengingat berdasarkan tenggat dari data lokal. Tidak ada yang meninggalkan perangkat ini.",
  },
  app_nothing_attention: {
    en: "Nothing needs attention right now.",
    id: "Tidak ada yang perlu perhatian saat ini.",
  },
  app_due: { en: "Due {date}", id: "Jatuh tempo {date}" },
  app_dismiss_item: { en: "Dismiss {title}", id: "Abaikan {title}" },
  app_shortcuts_subtitle: {
    en: "Press ? anywhere outside a text field to reopen this list.",
    id: "Tekan ? di mana saja di luar kolom teks untuk membuka daftar ini.",
  },
  app_group_search: { en: "Search", id: "Pencarian" },
  app_group_navigate: { en: "Navigate", id: "Navigasi" },
  app_group_session: { en: "Session", id: "Sesi" },
  app_focus_search: { en: "Focus search", id: "Fokus ke pencarian" },
  app_go_today: { en: "Go to Today", id: "Buka Hari ini" },
  app_go_hire: { en: "Go to Hire", id: "Buka Rekrut" },
  app_go_people: { en: "Go to People", id: "Buka Karyawan" },
  app_go_pay: { en: "Go to Pay", id: "Buka Gaji" },
  app_go_attendance: { en: "Go to Attendance", id: "Buka Kehadiran" },
  app_go_reports: { en: "Go to Reports", id: "Buka Laporan" },
  app_go_ask: { en: "Go to Ask", id: "Buka Tanya" },
  app_go_settings: { en: "Go to Settings", id: "Buka Pengaturan" },
  app_lock_app: { en: "Lock the app", id: "Kunci aplikasi" },
  app_close_dialog: { en: "Close a dialog", id: "Tutup dialog" },
  app_locked_title: { en: "HRAgents is locked", id: "HRAgents terkunci" },
  app_unlock: { en: "Unlock", id: "Buka kunci" },
  app_unlocking: { en: "Unlocking…", id: "Membuka kunci…" },
  app_unlock_hint: {
    en: "Unlock needs the password. The database connection is closed while locked.",
    id: "Membuka kunci memerlukan kata sandi. Koneksi basis data ditutup saat terkunci.",
  },
  app_use_recovery_key: { en: "Use recovery key", id: "Gunakan kunci pemulihan" },

  login_desktop_edition: { en: "Desktop edition", id: "Edisi desktop" },
  login_license: {
    en: "Apache-2.0 · data stays encrypted on this machine",
    id: "Apache-2.0 · data tetap terenkripsi di perangkat ini",
  },
  login_operator_only: { en: "HR operator only", id: "Hanya operator HR" },
  login_browser_preview: { en: "Browser preview", id: "Pratinjau browser" },
  login_setup_heading: { en: "Set up this installation", id: "Siapkan instalasi ini" },
  login_welcome: { en: "Welcome back", id: "Selamat datang kembali" },
  login_setup_lede: {
    en: "Create the company and the first HR operator. This account is local to this laptop.",
    id: "Buat perusahaan dan operator HR pertama. Akun ini bersifat lokal di laptop ini.",
  },
  login_sign_in_to: { en: "Sign in to {company}.", id: "Masuk ke {company}." },
  login_sign_in_default: { en: "your HR cockpit", id: "kokpit HR Anda" },
  login_recovery_error: {
    en: "Setup completed, but the recovery key could not be read. Do not continue until you can file it:",
    id: "Penyiapan selesai, tetapi kunci pemulihan tidak dapat dibaca. Jangan lanjutkan sebelum Anda dapat menyimpannya:",
  },
  login_company_name: { en: "Company name", id: "Nama perusahaan" },
  login_your_name: { en: "Your name", id: "Nama Anda" },
  login_password_hint: {
    en: "At least 12 characters. There is no email reset.",
    id: "Minimal 12 karakter. Tidak ada reset melalui email.",
  },
  login_confirm_password: { en: "Confirm password", id: "Konfirmasi kata sandi" },
  login_passwords_mismatch: { en: "Passwords do not match.", id: "Kata sandi tidak cocok." },
  login_encryption_notice: {
    en: "The database is encrypted with a key wrapped by your password. After setup you must file the 64-hex recovery key; losing both means the data cannot be recovered.",
    id: "Basis data dienkripsi dengan kunci yang dibungkus kata sandi Anda. Setelah penyiapan, Anda wajib menyimpan kunci pemulihan 64 heksadesimal; jika keduanya hilang, data tidak dapat dipulihkan.",
  },
  login_working: { en: "Working…", id: "Memproses…" },
  login_create_installation: { en: "Create installation", id: "Buat instalasi" },
  login_sign_in: { en: "Sign in", id: "Masuk" },
  login_forgot_password: {
    en: "Forgot password? Use the recovery key",
    id: "Lupa kata sandi? Gunakan kunci pemulihan",
  },
  login_foot_before: {
    en: "This app holds payroll and identity data. Lock it when you step away",
    id: "Aplikasi ini menyimpan data gaji dan identitas. Kunci saat Anda meninggalkan perangkat",
  },
  login_browser_note: {
    en: "Browser preview uses demo data and does not touch a database.",
    id: "Pratinjau browser menggunakan data demo dan tidak menyentuh basis data.",
  },
  login_file_key_heading: {
    en: "File this key before you continue.",
    id: "Simpan kunci ini sebelum melanjutkan.",
  },
  login_file_key_body: {
    en: "This is the only break-glass key for the database. It is shown once here; Settings can reveal it again only with your password.",
    id: "Ini satu-satunya kunci darurat untuk basis data. Kunci ditampilkan sekali di sini; Pengaturan hanya dapat menampilkannya lagi dengan kata sandi Anda.",
  },
  login_key_shape: {
    en: "64 hexadecimal characters. Spaces and dashes are ignored.",
    id: "64 karakter heksadesimal. Spasi dan tanda hubung diabaikan.",
  },
  login_key_loss: {
    en: "Losing the password and this key means permanent data loss.",
    id: "Kehilangan kata sandi dan kunci ini berarti kehilangan data permanen.",
  },
  login_setup_key_pill: { en: "setup · recovery key", id: "penyiapan · kunci pemulihan" },
  login_store_key_heading: { en: "Store your recovery key", id: "Simpan kunci pemulihan Anda" },
  login_store_key_lede: {
    en: "Copy or download the key now, then file it where the company keeps important documents. Do not store it beside the database.",
    id: "Salin atau unduh kunci sekarang, lalu simpan di tempat perusahaan menyimpan dokumen penting. Jangan menyimpannya di samping basis data.",
  },
  login_copy_key: { en: "Copy key", id: "Salin kunci" },
  login_download_txt: { en: "Download .txt", id: "Unduh .txt" },
  login_key_copied: {
    en: "Recovery key copied. Store it in a password manager or safe.",
    id: "Kunci pemulihan disalin. Simpan di pengelola kata sandi atau brankas.",
  },
  login_copy_failed: {
    en: "Copy failed; select the key text and copy it manually.",
    id: "Penyalinan gagal; pilih teks kunci dan salin secara manual.",
  },
  login_key_stored: {
    en: "I stored this key offline and understand it cannot be recovered.",
    id: "Saya menyimpan kunci ini secara offline dan memahami kunci ini tidak dapat dipulihkan.",
  },
  login_enter: { en: "Enter HRAgents", id: "Masuk ke HRAgents" },
  login_reveal_hint: {
    en: "Settings → recovery can reveal this key again, but only with your password. There is no email reset.",
    id: "Pengaturan → pemulihan dapat menampilkan kunci ini lagi, tetapi hanya dengan kata sandi Anda. Tidak ada reset melalui email.",
  },
  login_recovery_file_title: { en: "HRAgents recovery key", id: "Kunci pemulihan HRAgents" },
  login_recovery_file_body: {
    en: "This 64-hex key opens the encrypted database if the Windows key wrapper or the key vault is lost. Store it offline and separately from backups. Anyone with this key and a copy of the database can read the data.",
    id: "Kunci 64 heksadesimal ini membuka basis data terenkripsi jika pembungkus kunci Windows atau brankas kunci hilang. Simpan secara offline dan terpisah dari cadangan. Siapa pun yang memiliki kunci ini dan salinan basis data dapat membaca datanya.",
  },
  login_hero_heading: {
    en: "The audit-grade HR cockpit for the HR department of one.",
    id: "Kokpit HR berstandar audit untuk departemen HR beranggota satu.",
  },
  login_hero_body: {
    en: "Hiring, onboarding, people records, leave, payroll preparation, and compliance — on your laptop, with a named decision behind every outcome.",
    id: "Rekrutmen, orientasi, data karyawan, cuti, persiapan penggajian, dan kepatuhan — di laptop Anda, dengan keputusan bernama di balik setiap hasil.",
  },
  login_point_named_action: {
    en: "Every consequential action needs an HR operator and a reason.",
    id: "Setiap tindakan penting memerlukan operator HR dan alasan.",
  },
  login_point_password: {
    en: "Your password opens the encrypted database. The recovery key is the only fallback.",
    id: "Kata sandi Anda membuka basis data terenkripsi. Kunci pemulihan adalah satu-satunya cadangan.",
  },
  login_point_limits: {
    en: "No payment execution. No employee or manager logins. One company per install.",
    id: "Tanpa eksekusi pembayaran. Tanpa login karyawan atau manajer. Satu perusahaan per instalasi.",
  },

  recovery_heading: { en: "Recover this installation.", id: "Pulihkan instalasi ini." },
  recovery_body: {
    en: "The database is encrypted and the key vault cannot be opened. The recovery key opens the database once; the app then creates a new key vault protected by the password you choose here.",
    id: "Basis data terenkripsi dan brankas kunci tidak dapat dibuka. Kunci pemulihan membuka basis data satu kali; aplikasi lalu membuat brankas kunci baru yang dilindungi kata sandi yang Anda pilih di sini.",
  },
  recovery_point_key: {
    en: "The recovery key is 64 hexadecimal characters, filed offline at setup.",
    id: "Kunci pemulihan adalah 64 karakter heksadesimal, disimpan offline saat penyiapan.",
  },
  recovery_point_audit: {
    en: "Recovery is written to the audit chain under the operator who signs in.",
    id: "Pemulihan dicatat ke rantai audit atas nama operator yang masuk.",
  },
  recovery_mode: { en: "recovery mode", id: "mode pemulihan" },
  recovery_title: { en: "Recover this installation", id: "Pulihkan instalasi ini" },
  recovery_lede: {
    en: "Enter the recovery key you stored offline, then choose a new password for the HR operator account. Nothing is reset and no records are replaced.",
    id: "Masukkan kunci pemulihan yang Anda simpan offline, lalu pilih kata sandi baru untuk akun operator HR. Tidak ada yang direset dan tidak ada data yang diganti.",
  },
  recovery_key: { en: "Recovery key", id: "Kunci pemulihan" },
  recovery_key_hint: {
    en: "64 hexadecimal characters. Spaces and dashes are ignored.",
    id: "64 karakter heksadesimal. Spasi dan tanda hubung diabaikan.",
  },
  recovery_enroll: {
    en: "Enroll a new operator instead of resetting an existing account",
    id: "Daftarkan operator baru alih-alih mereset akun yang ada",
  },
  recovery_display_name: { en: "Operator display name", id: "Nama tampilan operator" },
  recovery_new_password_hint: {
    en: "At least 12 characters. This replaces the old local password.",
    id: "Minimal 12 karakter. Ini menggantikan kata sandi lokal lama.",
  },
  recovery_confirm_new_password: {
    en: "Confirm new password",
    id: "Konfirmasi kata sandi baru",
  },
  recovery_recovering: { en: "Recovering…", id: "Memulihkan…" },
  recovery_enroll_sign_in: { en: "Enroll and sign in", id: "Daftar dan masuk" },
  recovery_recover_sign_in: { en: "Recover and sign in", id: "Pulihkan dan masuk" },
  recovery_restore_title: { en: "Restore from a backup set", id: "Pulihkan dari set cadangan" },
  recovery_restore_body: {
    en: "Replaces this installation with a verified `.hrbackup`. The current files are snapshotted beside the data directory first.",
    id: "Mengganti instalasi ini dengan `.hrbackup` yang terverifikasi. Berkas saat ini dicadangkan di samping direktori data terlebih dahulu.",
  },
  recovery_backup_path: { en: "Backup archive path", id: "Lokasi arsip cadangan" },
  recovery_restoring: { en: "Verifying and restoring…", id: "Memverifikasi dan memulihkan…" },
  recovery_restore_button: { en: "Restore backup set", id: "Pulihkan set cadangan" },
  recovery_restore_notice: {
    en: "Restored {entries} audit entries and {documents} document(s). Pre-restore snapshot: {path}. Reload and sign in with the password that protected this backup.",
    id: "Memulihkan {entries} entri audit dan {documents} dokumen. Cuplikan sebelum pemulihan: {path}. Muat ulang dan masuk dengan kata sandi yang melindungi cadangan ini.",
  },
  recovery_foot_before: {
    en: "The recovery key is used once. A new key vault is written for",
    id: "Kunci pemulihan digunakan sekali. Brankas kunci baru ditulis untuk",
  },
  recovery_foot_account: { en: "your account", id: "akun Anda" },
  recovery_foot_after: {
    en: "and a security.recovered audit entry is recorded.",
    id: "dan entri audit security.recovered dicatat.",
  },

  reports_heading: { en: "Reports", id: "Laporan" },
  reports_subtitle: {
    en: "Headcount, payroll cost, leave, and hiring — read-only, same data HR already sees.",
    id: "Jumlah karyawan, biaya gaji, cuti, dan rekrutmen — hanya baca, data yang sama yang sudah dilihat HR.",
  },
  reports_read_only: { en: "read-only", id: "hanya baca" },
  reports_load_error: { en: "Could not load reports: {error}", id: "Tidak dapat memuat laporan: {error}" },
  reports_headcount: { en: "Headcount ({count})", id: "Jumlah karyawan ({count})" },
  reports_org_first: { en: "Org {label}", id: "Organisasi {label}" },
  reports_first_50: { en: "first 50", id: "50 pertama" },
  reports_payroll_cost: { en: "Payroll cost", id: "Biaya penggajian" },
  reports_payroll_row: {
    en: "{period} · {count} people · {amount}",
    id: "{period} · {count} orang · {amount}",
  },
  reports_no_runs: { en: "No approved runs yet.", id: "Belum ada proses yang disetujui." },
  reports_hiring_funnel: { en: "Hiring funnel", id: "Corong rekrutmen" },
  reports_funnel_row: {
    en: "{title}: {applied} applied · {interviewed} interviewed · {offered} offered · {hired} hired",
    id: "{title}: {applied} melamar · {interviewed} diwawancarai · {offered} ditawari · {hired} direkrut",
  },
  reports_ranked_shortlist: { en: "Ranked shortlist", id: "Daftar pendek berperingkat" },
  reports_job: { en: "Job", id: "Lowongan" },
  reports_not_scored: { en: "not scored", id: "belum dinilai" },
  reports_flags: { en: "flags: {flags}", id: "penanda: {flags}" },
  reports_no_applications: { en: "No applications yet.", id: "Belum ada lamaran." },
  reports_leave: { en: "Leave", id: "Cuti" },
  reports_leave_row: {
    en: "{name}: {approved} approved · {pending} pending",
    id: "{name}: {approved} disetujui · {pending} menunggu",
  },
  reports_no_leave: { en: "No leave yet.", id: "Belum ada cuti." },

  attendance_heading: { en: "Attendance", id: "Kehadiran" },
  attendance_subtitle: {
    en: "Shifts, daily check-ins, and the monthly summary that feeds overtime.",
    id: "Shift, check-in harian, dan ringkasan bulanan yang menjadi dasar lembur.",
  },
  attendance_shifts: { en: "Shifts", id: "Shift" },
  attendance_no_shifts: {
    en: "A fresh install has none. Attendance cannot compute lateness or overtime without a shift.",
    id: "Instalasi baru belum memilikinya. Kehadiran tidak dapat menghitung keterlambatan atau lembur tanpa shift.",
  },
  attendance_shift_name: { en: "Name", id: "Nama" },
  attendance_shift_start: { en: "Start", id: "Mulai" },
  attendance_shift_end: { en: "End", id: "Selesai" },
  attendance_grace: { en: "Grace (min)", id: "Toleransi (menit)" },
  attendance_adding: { en: "Adding…", id: "Menambahkan…" },
  attendance_add_shift: { en: "Add shift", id: "Tambah shift" },
  attendance_import_title: { en: "Import check-ins", id: "Impor check-in" },
  attendance_import_hint: {
    en: "CSV columns: employee_no, date (YYYY-MM-DD), in (HH:MM), out (HH:MM). All rows validate before the batch is written.",
    id: "Kolom CSV: employee_no, date (YYYY-MM-DD), in (HH:MM), out (HH:MM). Semua baris divalidasi sebelum batch ditulis.",
  },
  attendance_import_aria: { en: "Import attendance CSV", id: "Impor CSV kehadiran" },
  attendance_imported: { en: "Imported {count} check-in(s).", id: "{count} check-in diimpor." },
  attendance_rejected: { en: "Rejected: {errors}", id: "Ditolak: {errors}" },
  attendance_record_title: { en: "Record check-in", id: "Catat check-in" },
  attendance_employee: { en: "Employee", id: "Karyawan" },
  attendance_date: { en: "Date", id: "Tanggal" },
  attendance_in: { en: "In", id: "Masuk" },
  attendance_out: { en: "Out", id: "Keluar" },
  attendance_shift_list: { en: "Shifts: {shifts}", id: "Shift: {shifts}" },
  attendance_no_shift_hint: { en: "none yet — add one above", id: "belum ada — tambahkan di atas" },
  attendance_saved: { en: "Saved", id: "Tersimpan" },
  attendance_save: { en: "Save check-in", id: "Simpan check-in" },
  attendance_monthly_summary: { en: "Monthly summary", id: "Ringkasan bulanan" },
  attendance_workdays: { en: "Workdays", id: "Hari kerja" },
  attendance_present: { en: "Present", id: "Hadir" },
  attendance_absent: { en: "Absent", id: "Tidak hadir" },
  attendance_late: { en: "Late", id: "Terlambat" },
  attendance_overtime: { en: "Overtime", id: "Lembur" },
  attendance_minutes: { en: "{value} min", id: "{value} menit" },
  attendance_pick_employee: {
    en: "Pick an employee to see this month.",
    id: "Pilih karyawan untuk melihat bulan ini.",
  },

  reminder_approval_overdue_title: { en: "Overdue: {title}", id: "Terlambat: {title}" },
  reminder_approval_overdue_detail: { en: "{summary} · was due {due_on}", id: "{summary} · jatuh tempo {due_on}" },
  reminder_onboarding_stalled_title: { en: "{name}'s onboarding is stalled", id: "Orientasi {name} tertahan" },
  reminder_onboarding_stalled_detail: { en: "{done}/{total} steps done, started {age_days} days ago", id: "{done}/{total} langkah selesai, dimulai {age_days} hari lalu" },
  reminder_contract_expiring_title: { en: "Contract expires soon", id: "Kontrak segera berakhir" },
  reminder_contract_expiring_detail: { en: "Employee {employee_id} ends in {days} day(s)", id: "Karyawan {employee_id} berakhir dalam {days} hari" },
  reminder_document_expiring_title: { en: "{filename} expires soon", id: "{filename} segera kedaluwarsa" },
  reminder_document_expiring_detail: { en: "{owner} · expires {expires_on}", id: "{owner} · kedaluwarsa {expires_on}" },
  reminder_offer_expired_title: { en: "Sent offer passed its expiry", id: "Penawaran terkirim melewati batas waktu" },
  reminder_offer_expired_detail: { en: "Run the expiry sweep for {offer_id}", id: "Jalankan penyapuan kedaluwarsa untuk {offer_id}" },
  reminder_leave_pending_title: { en: "{name}'s leave waits for a decision", id: "Cuti {name} menunggu keputusan" },
  reminder_leave_pending_detail: { en: "{reason} · {start_date}", id: "{reason} · {start_date}" },
  briefing_approvals_open: { en: "{count} open approval(s), {urgent} urgent.", id: "{count} persetujuan terbuka, {urgent} mendesak." },
  briefing_messages_queued: { en: "{count} message(s) queued to send.", id: "{count} pesan dalam antrean untuk dikirim." },
  briefing_payroll_awaiting_signoff: { en: "{count} payroll run(s) await sign-off.", id: "{count} penggajian menunggu persetujuan." },
  briefing_documents_expiring: { en: "{count} document(s) expire within 30 days.", id: "{count} dokumen kedaluwarsa dalam 30 hari." },
  briefing_document_requests_overdue: { en: "{count} document request(s) are overdue.", id: "{count} permintaan dokumen terlambat." },
  briefing_nothing_else: { en: "Nothing else needs attention.", id: "Tidak ada hal lain yang perlu diperhatikan." },
  today_loading_aria: { en: "Loading today", id: "Memuat hari ini" },
  today_loading_queue: { en: "Loading your queue…", id: "Memuat antrean Anda…" },
  today_load_error: { en: "Could not load Today: {error}", id: "Tidak dapat memuat Hari ini: {error}" },
  today_nothing_waiting: { en: "nothing is waiting on you.", id: "tidak ada yang menunggu Anda." },
  today_decisions_one: { en: "1 decision needs you.", id: "1 keputusan membutuhkan Anda." },
  today_decisions_other: { en: "{count} decisions need you.", id: "{count} keputusan membutuhkan Anda." },
  today_import_cv: { en: "Import a CV", id: "Impor CV" },
  today_add_employee: { en: "Add an employee", id: "Tambah karyawan" },
  today_headcount: { en: "Headcount", id: "Jumlah karyawan" },
  today_headcount_hint: { en: "active, probation, and notice", id: "aktif, masa percobaan, dan pemberitahuan" },
  today_decisions: { en: "Decisions", id: "Keputusan" },
  today_urgent: { en: "{count} urgent", id: "{count} mendesak" },
  today_onboarding: { en: "Onboarding", id: "Orientasi" },
  today_in_progress: { en: "in progress", id: "sedang berjalan" },
  today_payroll: { en: "Payroll", id: "Penggajian" },
  today_needs_signoff: { en: "Needs sign-off", id: "Perlu persetujuan" },
  today_clear: { en: "Clear", id: "Beres" },
  today_no_payment: { en: "no payment execution, ever", id: "tanpa eksekusi pembayaran, selamanya" },
  today_one_action: { en: "one primary action per item", id: "satu tindakan utama per item" },
  today_open_payroll: { en: "Open payroll", id: "Buka penggajian" },
  today_nothing_waiting_title: { en: "Nothing waiting", id: "Tidak ada yang menunggu" },
  today_nothing_waiting_body: {
    en: "New decisions appear here with the record they belong to.",
    id: "Keputusan baru muncul di sini bersama data terkait.",
  },
  today_review: { en: "Review", id: "Tinjau" },
  today_onboarding_progress: { en: "Onboarding in progress", id: "Orientasi berjalan" },
  today_chase_next: {
    en: "chase the next step, not the whole plan",
    id: "kejar langkah berikutnya, bukan seluruh rencana",
  },
  today_open_checklist: { en: "Open checklist", id: "Buka daftar periksa" },
  today_no_onboarding: { en: "No open onboarding", id: "Tidak ada orientasi terbuka" },
  today_start_plan: {
    en: "Start a plan from the person's profile.",
    id: "Mulai rencana dari profil orang tersebut.",
  },
  today_morning_briefing: { en: "Morning briefing", id: "Ringkasan pagi" },
  today_needs_attention: { en: "Needs attention", id: "Perlu perhatian" },
  today_waiting_to_send: { en: "Waiting to send: {kind}", id: "Menunggu dikirim: {kind}" },
  today_open_case: { en: "Open case", id: "Buka berkas" },
  today_audit_receipts: { en: "Audit receipts", id: "Bukti audit" },
  today_recent_count: { en: "{count} recent", id: "{count} terbaru" },
  today_verify_chain: { en: "Verify chain and export", id: "Verifikasi rantai dan ekspor" },
  today_expiring_documents: { en: "Expiring documents · {count}", id: "Dokumen kedaluwarsa · {count}" },
  today_expires_on: { en: "expires {date}", id: "kedaluwarsa {date}" },
  today_open_vault: { en: "Open vault", id: "Buka brankas" },
  today_leave_snapshot: { en: "Leave balance snapshot", id: "Ringkasan saldo cuti" },
  today_no_employees_year: { en: "No employees yet · {year}", id: "Belum ada karyawan · {year}" },
  today_no_entitlement: {
    en: "No entitlement recorded yet. Open People to set one.",
    id: "Belum ada hak cuti tercatat. Buka Karyawan untuk mengaturnya.",
  },
  today_leave_remaining: {
    en: "{remaining} of {total} remaining across {count} leave type(s).",
    id: "{remaining} dari {total} tersisa dalam {count} jenis cuti.",
  },
  today_record_leave: { en: "Record leave", id: "Catat cuti" },

  ui_close_dialog: { en: "Close dialog", id: "Tutup dialog" },
  ui_score: { en: "Score", id: "Skor" },
  ui_percent: { en: "{value} percent", id: "{value} persen" },

  ask_subtitle: {
    en: "Policy answers with citations, scoped to this company's local documents.",
    id: "Jawaban kebijakan dengan kutipan, terbatas pada dokumen lokal perusahaan ini.",
  },
  ask_assistant_title: { en: "Policy assistant", id: "Asisten kebijakan" },
  ask_assistant_sub: { en: "cites, never decides", id: "mengutip, tidak memutuskan" },
  ask_intro: {
    en: "Ask about policy, leave, probation, payroll readiness, or a decision. I answer from the local policy corpus and cite the source. I never decide, send, or change a record on my own.",
    id: "Tanyakan tentang kebijakan, cuti, masa percobaan, kesiapan penggajian, atau sebuah keputusan. Saya menjawab dari korpus kebijakan lokal dan mengutip sumbernya. Saya tidak pernah memutuskan, mengirim, atau mengubah data sendiri.",
  },
  ask_citation_default: {
    en: "Local policy corpus · cited by source",
    id: "Korpus kebijakan lokal · dikutip dari sumber",
  },
  ask_no_source: {
    en: "No matching source in the local corpus",
    id: "Tidak ada sumber yang cocok di korpus lokal",
  },
  ask_provider_note: {
    en: "phrased with the configured provider · citations unchanged",
    id: "dirumuskan ulang oleh penyedia terkonfigurasi · kutipan tidak berubah",
  },
  ask_try_one: { en: "Try one of these", id: "Coba salah satu" },
  ask_placeholder: {
    en: "Ask about leave, probation, payroll, or a decision…",
    id: "Tanya tentang cuti, masa percobaan, penggajian, atau keputusan…",
  },
  ask_aria: { en: "Ask a policy question", id: "Ajukan pertanyaan kebijakan" },
  ask_asking: { en: "Asking…", id: "Menanyakan…" },
  ask_submit: { en: "Ask", id: "Tanya" },
  ask_suggested: { en: "Suggested questions", id: "Pertanyaan yang disarankan" },
  ask_history: { en: "History", id: "Riwayat" },
  ask_history_meta: {
    en: "{count} turn(s) · {days}-day retention",
    id: "{count} giliran · retensi {days} hari",
  },
  ask_no_history: {
    en: "No saved turns yet. Questions persist across restarts.",
    id: "Belum ada giliran tersimpan. Pertanyaan tetap ada setelah aplikasi dimulai ulang.",
  },
  ask_sees_title: { en: "What Ask can see", id: "Apa yang dapat dilihat Tanya" },
  ask_sees_policies: {
    en: "Policy rules built into this company's local corpus, with citations.",
    id: "Aturan kebijakan yang tertanam di korpus lokal perusahaan ini, dengan kutipan.",
  },
  ask_sees_imported: {
    en: "Your imported policies below — same citations, same refuse-to-guess rule.",
    id: "Kebijakan impor Anda di bawah — kutipan sama, aturan tidak menebak yang sama.",
  },
  ask_sees_excerpts: {
    en: "Policy excerpts only; there is no employee or payroll lookup in this edition.",
    id: "Hanya kutipan kebijakan; edisi ini tidak memiliki pencarian karyawan atau penggajian.",
  },
  ask_sees_amounts: {
    en: "No payroll amounts beyond what your session can already open.",
    id: "Tidak ada nominal penggajian melebihi yang sudah dapat dibuka sesi Anda.",
  },
  ask_sees_offline: {
    en: "Offline by default; a configured provider may rephrase the answer — citations never change.",
    id: "Offline secara bawaan; penyedia terkonfigurasi dapat merumuskan ulang jawaban — kutipan tidak pernah berubah.",
  },
  ask_injection: {
    en: "Prompt injection from a CV is treated as data. The assistant has no command surface and cannot approve, reject, erase, or export.",
    id: "Prompt injection dari CV diperlakukan sebagai data. Asisten tidak memiliki akses perintah dan tidak dapat menyetujui, menolak, menghapus, atau mengekspor.",
  },
  ask_suggestion_headcount: { en: "What is our headcount?", id: "Berapa jumlah karyawan kami?" },
  ask_suggestion_leave: { en: "Who is on leave today?", id: "Siapa yang cuti hari ini?" },
  ask_suggestion_probation: {
    en: "What is the probation period for a new hire?",
    id: "Berapa lama masa percobaan untuk karyawan baru?",
  },
  ask_suggestion_reject: {
    en: "Can we reject a candidate above the merit floor?",
    id: "Bisakah kami menolak kandidat di atas ambang mutu?",
  },
  ask_suggestion_consent: {
    en: "What happens when consent is withdrawn?",
    id: "Apa yang terjadi jika persetujuan ditarik?",
  },
  ask_policy_title: { en: "Company policies · {count}", id: "Kebijakan perusahaan · {count}" },
  ask_policy_hint: {
    en: "Imported text is searchable with citations. Same refuse-to-guess rule.",
    id: "Teks impor dapat dicari dengan kutipan. Aturan tidak menebak yang sama.",
  },
  ask_policy_empty: {
    en: "No imported policies yet. Add cuti, probation, or payroll rules.",
    id: "Belum ada kebijakan impor. Tambahkan aturan cuti, masa percobaan, atau penggajian.",
  },
  ask_policy_slug: { en: "Slug", id: "Slug" },
  ask_policy_title_label: { en: "Title", id: "Judul" },
  ask_policy_body: { en: "Body", id: "Isi" },
  ask_policy_save: { en: "Save policy", id: "Simpan kebijakan" },

  documents_title: { en: "Documents · {owner}", id: "Dokumen · {owner}" },
  documents_expiry_aria: { en: "Document expiry date", id: "Tanggal kedaluwarsa dokumen" },
  documents_expiry_title: {
    en: "Optional expiry date; drives Today and contract reminders",
    id: "Tanggal kedaluwarsa opsional; menjadi dasar Hari ini dan pengingat kontrak",
  },
  documents_choose_file_aria: { en: "Choose a file to upload", id: "Pilih berkas untuk diunggah" },
  documents_empty: {
    en: "No documents yet. Uploaded files are hashed (SHA-256), stored beside the database, and every upload, view, and verification lands on the audit chain.",
    id: "Belum ada dokumen. Berkas yang diunggah di-hash (SHA-256), disimpan di samping basis data, dan setiap unggahan, tampilan, serta verifikasi tercatat di rantai audit.",
  },
  documents_uploaded: { en: "uploaded {date}", id: "diunggah {date}" },
  documents_expires: { en: "expires {date}", id: "kedaluwarsa {date}" },
  documents_decode_error: {
    en: "Could not decode this file as text.",
    id: "Tidak dapat membaca berkas ini sebagai teks.",
  },
  documents_no_inline: {
    en: "No inline preview for {type}. The file is stored safely; download it to open with the system viewer.",
    id: "Tidak ada pratinjau langsung untuk {type}. Berkas tersimpan dengan aman; unduh untuk membukanya dengan penampil sistem.",
  },
  documents_download_file: { en: "Download {name}", id: "Unduh {name}" },
  documents_pdf_error: {
    en: "The PDF could not be rendered; download it to open the original.",
    id: "PDF tidak dapat ditampilkan; unduh untuk membuka berkas aslinya.",
  },
  documents_preview_title: { en: "Preview of {name}", id: "Pratinjau {name}" },
  document_requests_title: { en: "Document requests · {name}", id: "Permintaan dokumen · {name}" },
  document_request_type: { en: "Document type", id: "Jenis dokumen" },
  document_request_due: { en: "Due date (optional)", id: "Tenggat (opsional)" },
  document_request_create: { en: "Request document", id: "Minta dokumen" },
  document_requests_empty: {
    en: "No open requests. Requested documents chase the employee; uploaded ones appear above for verification.",
    id: "Tidak ada permintaan terbuka. Dokumen yang diminta akan ditagih ke karyawan; yang sudah diunggah muncul di atas untuk diverifikasi.",
  },
  document_request_requested: { en: "requested {date}", id: "diminta {date}" },
  document_request_due_on: { en: "due {date}", id: "tenggat {date}" },
  document_request_attach_aria: {
    en: "Attach a document to {type}",
    id: "Lampirkan dokumen ke {type}",
  },
  document_request_attach: { en: "Attach document…", id: "Lampirkan dokumen…" },
  document_request_reject_prompt: {
    en: "Why is this document request being rejected? (min 5 characters)",
    id: "Mengapa permintaan dokumen ini ditolak? (minimal 5 karakter)",
  },
  document_type_bpjs_card: { en: "BPJS card", id: "Kartu BPJS" },
  document_type_diploma: { en: "Diploma", id: "Ijazah" },
  document_type_contract: { en: "Contract", id: "Kontrak" },
  document_type_medical: { en: "Medical certificate", id: "Surat keterangan medis" },

  people_subtitle: {
    en: "Directory, contracts, onboarding, leave, and the payroll profile — one record per person.",
    id: "Direktori, kontrak, orientasi, cuti, dan profil penggajian — satu data per orang.",
  },
  people_directory: { en: "Directory", id: "Direktori" },
  people_count: { en: "{count} people", id: "{count} orang" },
  people_empty_title: { en: "No employees yet", id: "Belum ada karyawan" },
  people_empty_body: {
    en: "Add the first person to open a record and start onboarding.",
    id: "Tambahkan orang pertama untuk membuka data dan memulai orientasi.",
  },
  people_directory_aria: { en: "Employee directory", id: "Direktori karyawan" },
  people_joined: { en: "Joined {date}", id: "Bergabung {date}" },
  people_edit_record: { en: "Edit record", id: "Ubah data" },
  people_payroll_profile: { en: "Payroll profile", id: "Profil penggajian" },
  people_jkk_class: { en: "JKK class {class}", id: "Kelas JKK {class}" },
  people_jkk_not_set: { en: "JKK not set", id: "JKK belum diatur" },
  people_ptkp_not_set: { en: "PTKP not set", id: "PTKP belum diatur" },
  people_dependents: { en: "{count} dependent(s)", id: "{count} tanggungan" },
  people_tab_overview: { en: "Overview", id: "Ringkasan" },
  people_tab_growth: { en: "Growth", id: "Pengembangan" },
  people_tab_offboarding: { en: "Offboarding", id: "Proses keluar" },
  people_no_selected: { en: "No person selected", id: "Belum ada orang dipilih" },
  people_no_selected_body: {
    en: "Add an employee to open the first record.",
    id: "Tambahkan karyawan untuk membuka data pertama.",
  },
  people_fact_employment: { en: "Employment", id: "Status kerja" },
  people_fact_hire_date: { en: "Hire date", id: "Tanggal masuk" },
  people_fact_ptkp: { en: "PTKP status", id: "Status PTKP" },
  people_fact_dependents: { en: "Dependents", id: "Tanggungan" },
  people_fact_jkk: { en: "BPJS JKK class", id: "Kelas BPJS JKK" },
  people_fact_bank: { en: "Bank", id: "Bank" },
  people_class: { en: "Class {value}", id: "Kelas {value}" },
  people_compensation: { en: "Compensation", id: "Kompesasi" },
  people_base_salary: { en: "Base salary", id: "Gaji pokok" },
  people_fixed_allowances: { en: "Fixed allowances", id: "Tunjangan tetap" },
  people_variable_allowances: { en: "Variable allowances", id: "Tunjangan tidak tetap" },
  people_no_compensation: {
    en: "No compensation recorded. Payroll will refuse to guess it.",
    id: "Belum ada kompesasi tercatat. Penggajian menolak menebaknya.",
  },
  people_base_rp: { en: "Base (Rp)", id: "Pokok (Rp)" },
  people_fixed_rp: { en: "Fixed (Rp)", id: "Tetap (Rp)" },
  people_variable_rp: { en: "Variable (Rp)", id: "Tidak tetap (Rp)" },
  people_save_compensation: { en: "Save compensation", id: "Simpan kompesasi" },
  people_contracts: { en: "Contracts", id: "Kontrak" },
  people_no_contract: { en: "No contract on file.", id: "Belum ada kontrak tersimpan." },
  people_open_ended: { en: "open", id: "terbuka" },
  people_terminate: { en: "Terminate", id: "Akhiri" },
  people_terminate_confirm: {
    en: "Terminate this contract from {date}?",
    id: "Akhiri kontrak ini mulai {date}?",
  },
  people_contract_kind: { en: "Kind", id: "Jenis" },
  people_contract_permanent: { en: "permanent", id: "tetap" },
  people_contract_fixed_term: { en: "fixed term", id: "jangka waktu tertentu" },
  people_contract_probation: { en: "probation", id: "masa percobaan" },
  people_contract_intern: { en: "intern", id: "magang" },
  people_add_contract: { en: "Add contract", id: "Tambah kontrak" },
  people_attendance_month: { en: "Attendance this month", id: "Kehadiran bulan ini" },
  people_documents_attention: { en: "Documents need attention", id: "Dokumen perlu perhatian" },
  people_loans: { en: "Loans and advances", id: "Pinjaman dan kasbon" },
  people_no_loan: {
    en: "No loan on file. Payroll cannot deduct an unrecorded advance.",
    id: "Belum ada pinjaman tersimpan. Penggajian tidak dapat memotong kasbon yang tidak tercatat.",
  },
  people_loan_outstanding: {
    en: "outstanding {outstanding} of {principal}",
    id: "sisa {outstanding} dari {principal}",
  },
  people_loan_installment: {
    en: "installment {amount} · started {date}",
    id: "angsuran {amount} · mulai {date}",
  },
  people_close_loan: { en: "Close", id: "Tutup" },
  people_close_loan_prompt: {
    en: "Why is this loan being closed? (min 10 characters)",
    id: "Mengapa pinjaman ini ditutup? (minimal 10 karakter)",
  },
  people_principal_rp: { en: "Principal (Rp)", id: "Pokok pinjaman (Rp)" },
  people_monthly_rp: { en: "Monthly (Rp)", id: "Bulanan (Rp)" },
  people_add_loan: { en: "Add loan", id: "Tambah pinjaman" },
  people_overview_notice: {
    en: "Documents, contracts, and compensation live on this record. None of them are visible to an employee or manager, because this edition has no employee or manager login.",
    id: "Dokumen, kontrak, dan kompesasi tersimpan pada data ini. Tidak ada yang terlihat oleh karyawan atau manajer, karena edisi ini tidak memiliki login karyawan atau manajer.",
  },
  people_no_onboarding: { en: "No onboarding plan", id: "Belum ada rencana orientasi" },
  people_start_onboarding_body: {
    en: "Start a six-step plan for {name} and chase the next required step.",
    id: "Mulai rencana enam langkah untuk {name} dan kejar langkah wajib berikutnya.",
  },
  people_start_onboarding: { en: "Start onboarding", id: "Mulai orientasi" },
  people_steps_complete: {
    en: "{done} of {total} steps complete",
    id: "{done} dari {total} langkah selesai",
  },
  people_step_completed_by: { en: "completed by {name}", id: "diselesaikan oleh {name}" },
  people_step_waiting_hr: { en: "waiting on HR", id: "menunggu HR" },
  people_mark_complete: { en: "Mark {title} complete", id: "Tandai {title} selesai" },
  people_complete_label: { en: "{title} complete", id: "{title} selesai" },
  people_onboarding_complete: {
    en: "Onboarding complete. The completion and each step are on the audit chain.",
    id: "Orientasi selesai. Penyelesaian dan setiap langkah tercatat di rantai audit.",
  },
  people_leave_types: { en: "Leave types", id: "Jenis cuti" },
  people_leave_types_hint: {
    en: "A fresh install has none; create the company's leave categories first.",
    id: "Instalasi baru belum memilikinya; buat kategori cuti perusahaan terlebih dahulu.",
  },
  people_days_count: { en: "{count} days", id: "{count} hari" },
  people_paid: { en: "paid", id: "dibayar" },
  people_unpaid: { en: "unpaid", id: "tidak dibayar" },
  people_paid_label: { en: "Paid", id: "Dibayar" },
  people_leave_type_name: { en: "Leave type name", id: "Nama jenis cuti" },
  people_leave_type_name_aria: { en: "New leave type name", id: "Nama jenis cuti baru" },
  people_annual_days_aria: { en: "Annual days", id: "Hari per tahun" },
  people_add_type: { en: "Add type", id: "Tambah jenis" },
  people_balances: { en: "Balances · {year}", id: "Saldo · {year}" },
  people_set_entitlement: { en: "Set entitlement", id: "Atur hak cuti" },
  people_entitlement_days_aria: { en: "Entitlement days", id: "Hari hak cuti" },
  people_no_entitlement_year: {
    en: "No entitlement recorded for this year.",
    id: "Belum ada hak cuti tercatat untuk tahun ini.",
  },
  people_leave_default: { en: "Leave", id: "Cuti" },
  people_used_pending: {
    en: "{used} used · {pending} pending",
    id: "{used} terpakai · {pending} menunggu",
  },
  people_record_leave_on_behalf: { en: "Record leave on behalf", id: "Catat cuti atas nama" },
  people_leave_type: { en: "Leave type", id: "Jenis cuti" },
  people_days: { en: "Days", id: "Hari" },
  people_days_hint: {
    en: "Use the work calendar to count weekdays and public holidays.",
    id: "Gunakan kalender kerja untuk menghitung hari kerja dan hari libur nasional.",
  },
  people_auto: { en: "Auto", id: "Otomatis" },
  people_reason_placeholder: { en: "Family event", id: "Acara keluarga" },
  people_half_day: { en: "Half day", id: "Setengah hari" },
  people_full_days: { en: "Full day(s)", id: "Hari penuh" },
  people_single_half: { en: "Single half day", id: "Satu setengah hari" },
  people_half_start: { en: "Half day at start", id: "Setengah hari di awal" },
  people_half_end: { en: "Half day at end", id: "Setengah hari di akhir" },
  people_record_request: { en: "Record request", id: "Catat permintaan" },
  people_hr_decides: {
    en: "HR records and decides; there is no employee self-service login.",
    id: "HR mencatat dan memutuskan; tidak ada login mandiri untuk karyawan.",
  },
  people_requests: { en: "Requests", id: "Permintaan" },
  people_no_leave_for: {
    en: "No leave recorded for {name}.",
    id: "Belum ada cuti tercatat untuk {name}.",
  },
  people_team_leave: { en: "Team leave · all employees", id: "Cuti tim · semua karyawan" },
  people_no_team_leave: {
    en: "No leave recorded for other employees yet.",
    id: "Belum ada cuti tercatat untuk karyawan lain.",
  },
  people_leave_reject_prompt: {
    en: "Why is this leave being rejected? (min 5 characters)",
    id: "Mengapa cuti ini ditolak? (minimal 5 karakter)",
  },
  people_leave_notice: {
    en: "Approved leave reduces the balance, appears in the team list, and lands on the audit chain.",
    id: "Cuti yang disetujui mengurangi saldo, muncul di daftar tim, dan tercatat di rantai audit.",
  },
  people_leave_calendar: { en: "Leave calendar", id: "Kalender cuti" },
  people_leave_calendar_meta: {
    en: "{approved} approved · {pending} pending",
    id: "{approved} disetujui · {pending} menunggu",
  },
  people_prev_month: { en: "Previous month", id: "Bulan sebelumnya" },
  people_next_month: { en: "Next month", id: "Bulan berikutnya" },
  people_holiday: { en: "holiday", id: "libur" },
  people_more: { en: "+{count} more", id: "+{count} lagi" },
  people_leave_calendar_hint: {
    en: "Approved and pending leave across the company. Half-days are marked in the request entry.",
    id: "Cuti yang disetujui dan menunggu di seluruh perusahaan. Setengah hari ditandai pada entri permintaan.",
  },
  people_weekday_mon: { en: "Mon", id: "Sen" },
  people_weekday_tue: { en: "Tue", id: "Sel" },
  people_weekday_wed: { en: "Wed", id: "Rab" },
  people_weekday_thu: { en: "Thu", id: "Kam" },
  people_weekday_fri: { en: "Fri", id: "Jum" },
  people_weekday_sat: { en: "Sat", id: "Sab" },
  people_weekday_sun: { en: "Sun", id: "Min" },
  people_edit_title: { en: "Edit {name}", id: "Ubah {name}" },
  people_edit_subtitle: {
    en: "Correct contact, employment, payroll, and statutory identity fields. Every change is audited.",
    id: "Perbaiki kontak, status kerja, penggajian, dan data identitas statutori. Setiap perubahan diaudit.",
  },
  people_full_name: { en: "Full name", id: "Nama lengkap" },
  people_job_title: { en: "Job title", id: "Jabatan" },
  people_email: { en: "Email", id: "Email" },
  people_phone: { en: "Phone", id: "Telepon" },
  people_status: { en: "Status", id: "Status" },
  people_end_date: { en: "End date", id: "Tanggal berakhir" },
  people_end_date_hint: { en: "Required when the status is exited.", id: "Wajib saat status keluar." },
  people_birth_date: { en: "Birth date", id: "Tanggal lahir" },
  people_ptkp_status: { en: "PTKP status", id: "Status PTKP" },
  people_ptkp_hint: { en: "TK/0, K/1, K/2, …", id: "TK/0, K/1, K/2, …" },
  people_dependents_label: { en: "Dependents", id: "Tanggungan" },
  people_jkk_risk_class: { en: "JKK risk class", id: "Kelas risiko JKK" },
  people_npwp: { en: "NPWP", id: "NPWP" },
  people_bank: { en: "Bank", id: "Bank" },
  people_bank_account: { en: "Bank account", id: "Rekening bank" },
  people_jkk_hint: {
    en: "Required before payroll can compute the employer share.",
    id: "Wajib sebelum penggajian dapat menghitung bagian pemberi kerja.",
  },
  people_dependents_hint: { en: "Used for PTKP and PPh 21.", id: "Digunakan untuk PTKP dan PPh 21." },
  people_create_title: { en: "Add an employee", id: "Tambah karyawan" },
  people_create_subtitle: {
    en: "The payroll profile is part of the record, so the first run does not guess.",
    id: "Profil penggajian adalah bagian dari data, sehingga proses pertama tidak menebak.",
  },
  people_create_record: { en: "Create record", id: "Buat data" },
  people_status_active: { en: "active", id: "aktif" },
  people_status_probation: { en: "probation", id: "masa percobaan" },
  people_status_notice: { en: "notice", id: "pemberitahuan" },
  people_status_exited: { en: "exited", id: "keluar" },

  growth_review_cycles: { en: "Review cycles", id: "Siklus penilaian" },
  growth_cycles_count: { en: "{count} cycle(s)", id: "{count} siklus" },
  growth_no_cycle: {
    en: "No review cycle yet. Create one to assign reviewers.",
    id: "Belum ada siklus penilaian. Buat satu untuk menugaskan penilai.",
  },
  growth_cycle_name: { en: "Cycle name", id: "Nama siklus" },
  growth_reviewer: { en: "Reviewer", id: "Penilai" },
  growth_starts: { en: "Starts", id: "Mulai" },
  growth_ends: { en: "Ends", id: "Berakhir" },
  growth_create_cycle: { en: "Create cycle", id: "Buat siklus" },
  growth_assign_reviewer: { en: "Assign reviewer", id: "Tugaskan penilai" },
  growth_forms_for: { en: "Review forms for {name}", id: "Formulir penilaian untuk {name}" },
  growth_no_assignment: { en: "No assignment yet.", id: "Belum ada penugasan." },
  growth_questions: { en: "{count} questions", id: "{count} pertanyaan" },
  growth_send_form: { en: "Send form", id: "Kirim formulir" },
  growth_record_response: { en: "Record response", id: "Catat tanggapan" },
  growth_response_prompt: {
    en: "Response summary from the reviewer",
    id: "Ringkasan tanggapan dari penilai",
  },
  growth_rating_prompt: { en: "Collaboration rating, 1–5", id: "Nilai kolaborasi, 1–5" },
  growth_goals: { en: "Goals", id: "Tujuan" },
  growth_update_progress: { en: "Update progress", id: "Perbarui kemajuan" },
  growth_progress_prompt: { en: "Progress percent (0–100)", id: "Persentase kemajuan (0–100)" },
  growth_new_goal: { en: "New goal", id: "Tujuan baru" },
  growth_add_goal: { en: "Add goal", id: "Tambah tujuan" },

  offboarding_no_plan: { en: "No offboarding plan", id: "Belum ada rencana proses keluar" },
  offboarding_start_body: {
    en: "Start the checklist for {name}. The final paycheck and every handover step are gated.",
    id: "Mulai daftar periksa untuk {name}. Gaji terakhir dan setiap langkah serah terima bergerbang.",
  },
  offboarding_start: { en: "Start offboarding", id: "Mulai proses keluar" },
  offboarding_last_day: { en: "Last day {date}", id: "Hari terakhir {date}" },
  offboarding_steps: {
    en: "{done} of {total} steps complete · final pay {state}",
    id: "{done} dari {total} langkah selesai · gaji akhir {state}",
  },
  offboarding_recorded: { en: "recorded", id: "tercatat" },
  offboarding_not_recorded: { en: "not recorded", id: "belum tercatat" },
  offboarding_mark_complete: { en: "Mark {title} complete", id: "Tandai {title} selesai" },
  offboarding_owner: { en: "owner {name}", id: "pemilik {name}" },
  offboarding_record_final: { en: "Record final payroll run…", id: "Catat proses penggajian akhir…" },
  offboarding_finish: { en: "Finish offboarding", id: "Selesaikan proses keluar" },
  offboarding_finish_title: {
    en: "Finish {name}'s offboarding?",
    id: "Selesaikan proses keluar {name}?",
  },
  offboarding_finish_subtitle: {
    en: "A named human gate. Required steps and final pay must already be complete.",
    id: "Gerbang manusia bernama. Langkah wajib dan gaji akhir harus sudah selesai.",
  },
  offboarding_finishing: { en: "Finishing…", id: "Menyelesaikan…" },
  offboarding_finish_button: { en: "Finish and freeze", id: "Selesaikan dan kunci" },
  offboarding_confirm_password: { en: "Confirm your password", id: "Konfirmasi kata sandi Anda" },

  hire_subtitle: {
    en: "One case file per candidate: CV, evidence, score, and a named decision.",
    id: "Satu berkas kasus per kandidat: CV, bukti, skor, dan keputusan bernama.",
  },
  hire_create_first_job: { en: "Create first job", id: "Buat lowongan pertama" },
  hire_new_job: { en: "New job", id: "Lowongan baru" },
  hire_import_cv: { en: "Import CV", id: "Impor CV" },
  hire_batch_intake: { en: "Batch intake", id: "Penerimaan massal" },
  hire_pipeline: { en: "Pipeline", id: "Alur" },
  hire_candidates_count: { en: "{count} candidate(s)", id: "{count} kandidat" },
  hire_no_candidates: { en: "No candidates yet", id: "Belum ada kandidat" },
  hire_no_candidates_body: {
    en: "Import a CV to open the first case file.",
    id: "Impor CV untuk membuka berkas kasus pertama.",
  },
  hire_compare_aria: { en: "Compare {name}", id: "Bandingkan {name}" },
  hire_compare_title: { en: "Select for compare (max 3)", id: "Pilih untuk dibandingkan (maks. 3)" },
  hire_unknown_candidate: { en: "Unknown candidate", id: "Kandidat tidak dikenal" },
  hire_open_jobs: { en: "Open jobs", id: "Lowongan terbuka" },
  hire_all_jobs: { en: "All jobs", id: "Semua lowongan" },
  hire_rubric_summary: {
    en: "Rubric: {name} · {floor}% floor",
    id: "Rubrik: {name} · ambang {floor}%",
  },
  hire_application: { en: "Application", id: "Lamaran" },
  hire_applied: { en: "Applied {date}", id: "Melamar {date}" },
  hire_candidate_fallback: { en: "Candidate", id: "Kandidat" },
  hire_consent_status: { en: "consent {status}", id: "persetujuan {status}" },
  hire_application_stage: { en: "Application stage", id: "Tahap lamaran" },
  hire_extract: { en: "Extract & score", id: "Ekstrak & nilai" },
  hire_reextract: { en: "Re-run extraction", id: "Jalankan ulang ekstraksi" },
  hire_no_evaluation: {
    en: "No evaluation yet. Run extraction to produce structured evidence and a deterministic score. The model never decides; the Rust scorer does.",
    id: "Belum ada evaluasi. Jalankan ekstraksi untuk menghasilkan bukti terstruktur dan skor deterministik. Model tidak pernah memutuskan; penilai Rust yang memutuskan.",
  },
  hire_reject: { en: "Reject with reason", id: "Tolak dengan alasan" },
  hire_schedule: { en: "Schedule interview", id: "Jadwalkan wawancara" },
  hire_draft_message: { en: "Draft message", id: "Susun pesan" },
  hire_reject_reauth: {
    en: "Rejection above the merit floor needs re-authentication.",
    id: "Penolakan di atas ambang mutu memerlukan autentikasi ulang.",
  },
  hire_consent_provenance: { en: "Consent and provenance", id: "Persetujuan dan asal data" },
  hire_consent: { en: "Consent", id: "Persetujuan" },
  hire_candidate_ref: { en: "Candidate ref", id: "Ref kandidat" },
  hire_documents_count: { en: "{count} attached", id: "{count} terlampir" },
  hire_open_case: { en: "Open a case file", id: "Buka berkas kasus" },
  hire_open_case_body: {
    en: "Import a CV or select a candidate to see evidence, score, and next actions.",
    id: "Impor CV atau pilih kandidat untuk melihat bukti, skor, dan tindakan berikutnya.",
  },
  hire_create_job_title: { en: "Create a job", id: "Buat lowongan" },
  hire_create_job_subtitle: { en: "A job owns one rubric and one pipeline.", id: "Satu lowongan memiliki satu rubrik dan satu alur." },
  hire_creating: { en: "Creating…", id: "Membuat…" },
  hire_create_job: { en: "Create job", id: "Buat lowongan" },
  hire_job_title: { en: "Job title", id: "Judul lowongan" },
  hire_org_unit: { en: "Org unit", id: "Unit organisasi" },
  hire_reject_title: { en: "Reject {name}?", id: "Tolak {name}?" },
  hire_reject_subtitle: {
    en: "This is a consequential decision. It needs a reason and a fresh sign-in.",
    id: "Ini keputusan penting. Diperlukan alasan dan masuk ulang yang baru.",
  },
  hire_recording: { en: "Recording…", id: "Mencatat…" },
  hire_record_rejection: { en: "Record rejection", id: "Catat penolakan" },
  hire_reject_notice: {
    en: "If the score is at or above the rubric's merit floor, this creates and signs a rejection-override receipt before the record moves. The audit chain records {name}'s name, reason, and payload hash. Candidate consent must still be granted.",
    id: "Jika skor berada pada atau di atas ambang mutu rubrik, ini membuat dan menandatangani bukti pengesampingan penolakan sebelum data berubah. Rantai audit mencatat nama {name}, alasan, dan hash muatan. Persetujuan kandidat tetap harus diberikan.",
  },
  hire_reason_hint: {
    en: "At least 10 characters. This goes to the audit chain, not to the candidate.",
    id: "Minimal 10 karakter. Ini masuk ke rantai audit, bukan ke kandidat.",
  },
  hire_eval_above: { en: "above {floor}% merit floor", id: "di atas ambang mutu {floor}%" },
  hire_eval_review: { en: "human review · {floor}% floor", id: "tinjauan manusia · ambang {floor}%" },
  hire_sigma: {
    en: "σ {sigma}% across {count} extraction run(s)",
    id: "σ {sigma}% pada {count} ekstraksi",
  },
  hire_rubric_id: { en: "rubric {id}", id: "rubrik {id}" },
  hire_evidence: { en: "Evidence", id: "Bukti" },
  hire_excerpts: { en: "{count} excerpt(s)", id: "{count} kutipan" },
  hire_no_evidence: {
    en: "No evidence was recorded. The evaluation carries a missing-evidence flag.",
    id: "Tidak ada bukti tercatat. Evaluasi membawa penanda bukti yang hilang.",
  },
  hire_evidence_meta: {
    en: "{dimension} · page {page} · confidence {confidence}%",
    id: "{dimension} · halaman {page} · keyakinan {confidence}%",
  },
  hire_flags: { en: "Flags: {flags}", id: "Penanda: {flags}" },
  hire_batch_title: { en: "Batch CV intake", id: "Penerimaan CV massal" },
  hire_batch_subtitle: {
    en: "Each file is its own transaction. Duplicates are skipped, failures are reported, and the batch is audited.",
    id: "Setiap berkas adalah transaksi sendiri. Duplikat dilewati, kegagalan dilaporkan, dan batch diaudit.",
  },
  hire_cv_files: { en: "CV files", id: "Berkas CV" },
  hire_cv_hint: {
    en: "PDF, DOCX, or TXT. Up to 100 files, 25 MB each. Consent starts pending.",
    id: "PDF, DOCX, atau TXT. Maksimal 100 berkas, 25 MB per berkas. Persetujuan dimulai sebagai menunggu.",
  },
  hire_files_selected: { en: "{count} file(s) selected.", id: "{count} berkas dipilih." },
  hire_uploading: {
    en: "Uploading file {current}/{total} · {done} / {size} MB",
    id: "Mengunggah berkas {current}/{total} · {done} / {size} MB",
  },
  hire_imported_summary: {
    en: "Imported {imported} · duplicates {duplicates} · failed {failed}.",
    id: "Diimpor {imported} · duplikat {duplicates} · gagal {failed}.",
  },
  hire_scoring: { en: "Scoring…", id: "Menilai…" },
  hire_grant_score: {
    en: "Grant consent & score {count} CV(s)",
    id: "Beri persetujuan & nilai {count} CV",
  },
  hire_scored_summary: {
    en: "Scored {scored} · skipped without consent {skipped} · failed {failed}.",
    id: "Dinilai {scored} · dilewati tanpa persetujuan {skipped} · gagal {failed}.",
  },
  hire_import_n: { en: "Import {count} file(s)", id: "Impor {count} berkas" },
  hire_importing: { en: "Importing…", id: "Mengimpor…" },
  hire_import_title: { en: "Import a candidate", id: "Impor kandidat" },
  hire_import_subtitle: {
    en: "Create the profile and open a case file. CV text extraction follows in the same case.",
    id: "Buat profil dan buka berkas kasus. Ekstraksi teks CV menyusul di kasus yang sama.",
  },
  hire_import_and_open: { en: "Import and open", id: "Impor dan buka" },
  hire_full_name: { en: "Full name", id: "Nama lengkap" },
  hire_headline: { en: "Headline", id: "Ringkasan" },
  hire_headline_placeholder: { en: "Backend engineer · 6 years", id: "Backend engineer · 6 tahun" },
  hire_source_referral: { en: "Referral", id: "Referensi" },
  hire_source_job_board: { en: "Job board", id: "Papan lowongan" },
  hire_source_manual: { en: "Manual", id: "Manual" },
  hire_consent_hint: {
    en: "Processing and messaging are blocked until consent is granted.",
    id: "Pemrosesan dan pengiriman pesan diblokir sampai persetujuan diberikan.",
  },
  hire_consent_pending: { en: "Pending", id: "Menunggu" },
  hire_consent_granted: { en: "Granted", id: "Diberikan" },
  hire_consent_withdrawn: { en: "Withdrawn", id: "Ditarik" },
  hire_no_auto: {
    en: "No auto-rejection. This import creates a case file; every decision stays with you.",
    id: "Tanpa penolakan otomatis. Impor ini membuat berkas kasus; setiap keputusan tetap di tangan Anda.",
  },
  hire_extract_title: { en: "Extract evidence and score", id: "Ekstrak bukti dan nilai" },
  hire_extract_subtitle: {
    en: "PDF, DOCX, or pasted text · {name} · every score needs a quote",
    id: "PDF, DOCX, atau teks tempel · {name} · setiap skor memerlukan kutipan",
  },
  hire_extracting: { en: "Extracting…", id: "Mengekstrak…" },
  hire_run_extraction: { en: "Run extraction", id: "Jalankan ekstraksi" },
  hire_choose_cv_aria: { en: "Choose a CV file", id: "Pilih berkas CV" },
  hire_choose_file: { en: "Choose .txt / .pdf / .docx", id: "Pilih .txt / .pdf / .docx" },
  hire_parsed_rust: { en: "parsed in Rust, then scored", id: "diurai di Rust, lalu dinilai" },
  hire_read_text: { en: "read as text, then scored", id: "dibaca sebagai teks, lalu dinilai" },
  hire_cv_text: { en: "CV or portfolio text", id: "Teks CV atau portofolio" },
  hire_cv_text_hint: {
    en: "Paste the text you want scored. Prompt-injection text is treated as data.",
    id: "Tempel teks yang ingin dinilai. Teks prompt injection diperlakukan sebagai data.",
  },
  hire_file_notice: {
    en: "{name} will be uploaded, parsed to text in Rust, and scored with evidence quotes pointing at the stored file.",
    id: "{name} akan diunggah, diurai menjadi teks di Rust, dan dinilai dengan kutipan bukti yang menunjuk ke berkas tersimpan.",
  },
  hire_live_model: {
    en: "Use live model when configured (DeepSeek via provider key). Costs a fraction of a cent per run. Falls back to offline automatically when the key or network is missing.",
    id: "Gunakan model langsung bila terkonfigurasi (DeepSeek melalui kunci penyedia). Biayanya sebagian kecil sen per proses. Otomatis kembali ke offline bila kunci atau jaringan tidak tersedia.",
  },
  hire_live_fallback: {
    en: "Live model unavailable ({error}). Used offline extractor instead.",
    id: "Model langsung tidak tersedia ({error}). Menggunakan ekstraktor offline.",
  },
  hire_edit_rubric: { en: "Edit rubric", id: "Ubah rubrik" },
  hire_rubric_title: { en: "Rubric for {name}", id: "Rubrik untuk {name}" },
  hire_rubric_subtitle: {
    en: "Weights must sum to 100%. Scorer is deterministic; rubric is audited.",
    id: "Bobot harus berjumlah 100%. Penilai bersifat deterministik; rubrik diaudit.",
  },
  hire_preset: { en: "Preset", id: "Praset" },
  hire_preset_hint: { en: "Start from a template, then tune weights.", id: "Mulai dari templat, lalu sesuaikan bobot." },
  hire_custom: { en: "Custom", id: "Kustom" },
  hire_dimension_label_aria: { en: "Dimension label", id: "Label dimensi" },
  hire_weight_aria: { en: "Weight percent", id: "Persentase bobot" },
  hire_add_dimension: { en: "Add dimension", id: "Tambah dimensi" },
  hire_new_dimension: { en: "New dimension", id: "Dimensi baru" },
  hire_merit_floor: { en: "Merit floor %", id: "Ambang mutu %" },
  hire_sigma_limit: { en: "Sigma limit %", id: "Batas sigma %" },
  hire_weights_sum: {
    en: "Weights sum to {total}%, must be 100%.",
    id: "Jumlah bobot {total}%, harus 100%.",
  },
  hire_save_percent: { en: "Save ({percent}%)", id: "Simpan ({percent}%)" },
  hire_interview_kit: {
    en: "Interview kit · deterministic from evidence",
    id: "Perangkat wawancara · deterministik dari bukti",
  },
  hire_interview_no_model: {
    en: "No model calls. Copy into your interview notes.",
    id: "Tanpa panggilan model. Salin ke catatan wawancara Anda.",
  },
  hire_interview_q_missing: {
    en: "Tell me about a time that shows {dimension} — we have no written evidence yet, so probe for a concrete example.",
    id: "Ceritakan pengalaman yang menunjukkan {dimension} — belum ada bukti tertulis, jadi gali contoh konkret.",
  },
  hire_interview_q_weak: {
    en: "You wrote \"{quote}…\" — what was your personal contribution vs the team's, and what would you do differently?",
    id: "Anda menulis \"{quote}…\" — apa kontribusi pribadi Anda dibanding tim, dan apa yang akan Anda lakukan berbeda?",
  },
  hire_interview_q_strong: {
    en: "You wrote \"{quote}…\" — what was the scale, constraint, and measurable outcome?",
    id: "Anda menulis \"{quote}…\" — apa skalanya, kendalanya, dan hasil yang terukur?",
  },
  hire_interview_q_inconsistent: {
    en: "Scores varied across runs — ask for a second concrete example to resolve the inconsistency.",
    id: "Skor bervariasi antar proses — minta contoh konkret kedua untuk menyelesaikan ketidakkonsistenan.",
  },
  hire_compare: { en: "Compare {count} candidates", id: "Bandingkan {count} kandidat" },
  hire_no_score: { en: "no score", id: "belum ada skor" },
  hire_no_flags: { en: "no flags", id: "tanpa penanda" },
  hire_scores_only: { en: "Scores only. The decision stays with you.", id: "Hanya skor. Keputusan tetap di tangan Anda." },

  schedule_interviews: { en: "Interviews", id: "Wawancara" },
  schedule_propose: { en: "Propose slots", id: "Usulkan slot" },
  schedule_none: { en: "No interview proposed yet.", id: "Belum ada wawancara diusulkan." },
  schedule_confirm_slot: { en: "Confirm this slot", id: "Konfirmasi slot ini" },
  schedule_confirmed: { en: "confirmed", id: "terkonfirmasi" },
  schedule_calendar: { en: "Calendar file", id: "Berkas kalender" },
  schedule_dialog_title: { en: "Propose an interview", id: "Usulkan wawancara" },
  schedule_dialog_subtitle: {
    en: "Up to five slots; the candidate confirms one. Times are stored as UTC instants.",
    id: "Hingga lima slot; kandidat mengonfirmasi satu. Waktu disimpan sebagai instan UTC.",
  },
  schedule_proposing: { en: "Proposing…", id: "Mengusulkan…" },
  schedule_propose_slot: { en: "Propose slot", id: "Usulkan slot" },
  schedule_starts_at: { en: "Starts at", id: "Mulai pada" },
  schedule_duration: { en: "Duration (minutes)", id: "Durasi (menit)" },
  schedule_mode: { en: "Mode", id: "Mode" },
  schedule_remote: { en: "Remote", id: "Jarak jauh" },
  schedule_onsite: { en: "Onsite", id: "Di lokasi" },
  schedule_phone: { en: "Phone", id: "Telepon" },
  schedule_location: { en: "Location", id: "Lokasi" },
  schedule_location_hint: { en: "Required for onsite interviews.", id: "Wajib untuk wawancara di lokasi." },
  schedule_location_placeholder: { en: "Jakarta office, room 3", id: "Kantor Jakarta, ruang 3" },

  offer_title: { en: "Offers", id: "Penawaran" },
  offer_new: { en: "New offer", id: "Penawaran baru" },
  offer_none: {
    en: "No offer yet. A draft needs HR approval before it can be sent.",
    id: "Belum ada penawaran. Draf memerlukan persetujuan HR sebelum dapat dikirim.",
  },
  offer_move_first: {
    en: "Move the application to the offer stage first",
    id: "Pindahkan lamaran ke tahap penawaran terlebih dahulu",
  },
  offer_starts: { en: "starts {date}", id: "mulai {date}" },
  offer_no_start: { en: "no start date", id: "belum ada tanggal mulai" },
  offer_expires: { en: "expires {date}", id: "kedaluwarsa {date}" },
  offer_mark_sent: { en: "Mark sent", id: "Tandai terkirim" },
  offer_regenerate_letter: { en: "Regenerate letter", id: "Buat ulang surat" },
  offer_generate_letter: { en: "Generate letter", id: "Buat surat" },
  offer_letter_ready: { en: "letter ready", id: "surat siap" },
  offer_sign: { en: "Sign & accept", id: "Tanda tangan & terima" },
  offer_decline: { en: "Record decline", id: "Catat penolakan" },
  offer_create_employee: { en: "Create employee record", id: "Buat data karyawan" },
  offer_hired: {
    en: "{name} is now in People with an onboarding plan.",
    id: "{name} kini ada di Karyawan dengan rencana orientasi.",
  },
  offer_draft_title: { en: "Draft an offer", id: "Susun penawaran" },
  offer_draft_subtitle: {
    en: "A draft until an HR operator approves it with a fresh password.",
    id: "Masih draf sampai operator HR menyetujuinya dengan kata sandi baru.",
  },
  offer_save_draft: { en: "Save draft", id: "Simpan draf" },
  offer_position: { en: "Position", id: "Posisi" },
  offer_salary: { en: "Monthly salary (IDR)", id: "Gaji bulanan (IDR)" },
  offer_start_date: { en: "Start date", id: "Tanggal mulai" },
  offer_expires_on: { en: "Expires on", id: "Kedaluwarsa pada" },
  offer_approve_title: { en: "Approve this offer?", id: "Setujui penawaran ini?" },
  offer_approving: { en: "Approving…", id: "Menyetujui…" },
  offer_approve_notice: {
    en: "Approval is a named-human gate: it needs your password and lands on the audit chain.",
    id: "Persetujuan adalah gerbang manusia bernama: memerlukan kata sandi Anda dan tercatat di rantai audit.",
  },
  offer_sign_title: { en: "Record signed acceptance", id: "Catat penerimaan bertanda tangan" },
  offer_record_acceptance: { en: "Record acceptance", id: "Catat penerimaan" },
  offer_sign_notice: {
    en: "The stored offer letter is hashed and the typed name is checked against the candidate record. This is an audit-grade local attestation, not a qualified e-signature.",
    id: "Surat penawaran tersimpan di-hash dan nama yang diketik dicocokkan dengan data kandidat. Ini atestasi lokal berstandar audit, bukan tanda tangan elektronik tersertifikasi.",
  },
  offer_legal_name: { en: "Candidate's full legal name", id: "Nama lengkap resmi kandidat" },
  offer_consent: {
    en: "The candidate has read the offer letter and accepts these terms.",
    id: "Kandidat telah membaca surat penawaran dan menerima ketentuan ini.",
  },
  message_title: { en: "Messages", id: "Pesan" },
  message_draft: { en: "Draft message", id: "Susun pesan" },
  message_none: {
    en: "No messages yet. Drafts need a preview and a queued approval before they count as sent.",
    id: "Belum ada pesan. Draf memerlukan pratinjau dan persetujuan antrean sebelum dianggap terkirim.",
  },
  message_reply: { en: "← Reply", id: "← Balasan" },
  message_queue: { en: "Queue (needs password)", id: "Antrekan (perlu kata sandi)" },
  message_open_mail: { en: "Open mail app", id: "Buka aplikasi email" },
  message_copy: { en: "Copy message", id: "Salin pesan" },
  message_mark_sent: { en: "Mark sent", id: "Tandai terkirim" },
  message_queue_prompt: {
    en: "Confirm your password to queue this message:",
    id: "Konfirmasi kata sandi Anda untuk mengantrekan pesan ini:",
  },
  message_queue_required: { en: "Queueing needs your password.", id: "Mengantrekan memerlukan kata sandi Anda." },
  message_dialog_title: { en: "Draft a message", id: "Susun pesan" },
  message_dialog_subtitle: {
    en: "Preview first. Queueing needs your password; nothing sends itself.",
    id: "Pratinjau dahulu. Mengantrekan memerlukan kata sandi Anda; tidak ada yang terkirim sendiri.",
  },
  message_channel: { en: "Channel", id: "Saluran" },
  message_email: { en: "Email", id: "Email" },
  message_whatsapp: { en: "WhatsApp", id: "WhatsApp" },
  message_phone_note: { en: "Phone note", id: "Catatan telepon" },
  message_internal_note: { en: "Internal note", id: "Catatan internal" },
  message_subject: { en: "Subject", id: "Subjek" },
  message_body: { en: "Body", id: "Isi" },
  message_body_hint: {
    en: "At least 10 characters. This exact text is what gets queued.",
    id: "Minimal 10 karakter. Teks persis inilah yang masuk antrean.",
  },
  feedback_title: { en: "Candidate feedback", id: "Umpan balik kandidat" },
  feedback_regenerate: { en: "Regenerate", id: "Buat ulang" },
  feedback_generate: { en: "Generate", id: "Buat" },
  feedback_from_eval: { en: "from evaluation", id: "dari evaluasi" },
  feedback_none: {
    en: "No feedback yet. It is generated from the reviewed evaluation: summary plus strengths and growth areas. No scores, no sigma, no internal notes.",
    id: "Belum ada umpan balik. Dibuat dari evaluasi yang ditinjau: ringkasan serta kekuatan dan area pengembangan. Tanpa skor, tanpa sigma, tanpa catatan internal.",
  },
  feedback_strengths: { en: "Strengths:", id: "Kekuatan:" },
  feedback_growth: { en: "Areas to develop:", id: "Area pengembangan:" },
  feedback_generated: {
    en: "Generated {date} · candidate-safe text only",
    id: "Dibuat {date} · hanya teks yang aman untuk kandidat",
  },

  pay_subtitle: {
    en: "Prepare, reconcile, and sign off. This app never executes a payment.",
    id: "Siapkan, rekonsiliasi, dan setujui. Aplikasi ini tidak pernah mengeksekusi pembayaran.",
  },
  pay_reconciliation: { en: "1721-A1 reconciliation", id: "Rekonsiliasi 1721-A1" },
  pay_rate_tables: { en: "Rate tables", id: "Tabel tarif" },
  pay_tables_verified: { en: "rate tables verified", id: "tabel tarif terverifikasi" },
  pay_tables_verified_count: { en: "{verified}/7 tables verified", id: "{verified}/7 tabel terverifikasi" },
  pay_tables_notice: {
    en: "Statutory tables are operator-maintained. Payroll refuses to compute until they are entered, effective-dated, and verified. The demo fixture can seed the shape, but real installs must verify every figure against the current regulation.",
    id: "Tabel statutori dipelihara oleh operator. Penggajian menolak menghitung sampai tabel diisi, diberi tanggal berlaku, dan diverifikasi. Fixture demo dapat mengisi bentuknya, tetapi instalasi nyata wajib memverifikasi setiap angka terhadap regulasi yang berlaku.",
  },
  pay_enter_rates: { en: "Enter / verify rates", id: "Isi / verifikasi tarif" },
  pay_load_demo: { en: "Load demo shapes", id: "Muat bentuk demo" },
  pay_new_run: { en: "New run", id: "Proses baru" },
  pay_new_run_sub: { en: "monthly, THR, final, adjustment", id: "bulanan, THR, final, penyesuaian" },
  pay_review_run: { en: "Review & run", id: "Tinjau & jalankan" },
  pay_base_salary: { en: "Base salary (IDR)", id: "Gaji pokok (IDR)" },
  pay_fixed_allow: { en: "Fixed allowances (IDR)", id: "Tunjangan tetap (IDR)" },
  pay_service_months: { en: "Service months", id: "Masa kerja (bulan)" },
  pay_kind: { en: "Kind", id: "Jenis" },
  pay_kind_monthly: { en: "Monthly", id: "Bulanan" },
  pay_kind_thr: { en: "THR / termination", id: "THR / pemutusan" },
  pay_kind_final: { en: "Final settlement", id: "Penyelesaian akhir" },
  pay_kind_adjustment: { en: "Adjustment (needs an exception)", id: "Penyesuaian (perlu pengecualian)" },
  pay_period: { en: "Period", id: "Periode" },
  pay_manual_notice: {
    en: "Advanced manual run: this bypasses compensation, attendance, hire/exit, and THR previews. Use Review & run for a real company payroll.",
    id: "Proses manual lanjutan: ini melewati kompesasi, kehadiran, masuk/keluar, dan pratinjau THR. Gunakan Tinjau & jalankan untuk penggajian perusahaan yang sebenarnya.",
  },
  pay_computing: { en: "Computing…", id: "Menghitung…" },
  pay_compute_manual: { en: "Compute manual run", id: "Hitung proses manual" },
  pay_integer_note: {
    en: "Payroll is integer sen end to end. Rounding is half away from zero, once, and invariants reconcile gross, deductions, net, and employer cost.",
    id: "Penggajian menggunakan bilangan bulat sen dari awal sampai akhir. Pembulatan setengah menjauhi nol, sekali, dan invarian merekonsiliasi bruto, potongan, neto, dan biaya pemberi kerja.",
  },
  pay_runs: { en: "Runs", id: "Proses" },
  pay_no_runs: { en: "No payroll runs yet.", id: "Belum ada proses penggajian." },
  pay_runs_aria: { en: "Payroll runs", id: "Proses penggajian" },
  pay_run_line: { en: "{kind} · {period}", id: "{kind} · {period}" },
  pay_run_meta: {
    en: "{count} employee(s) · net {net}",
    id: "{count} karyawan · neto {net}",
  },
  pay_lines: { en: "{count} line(s)", id: "{count} baris" },
  pay_no_run_selected: { en: "No run selected", id: "Belum ada proses dipilih" },
  pay_no_run_body: {
    en: "Compute a run to review lines, anomalies, and totals.",
    id: "Hitung proses untuk meninjau baris, anomali, dan total.",
  },
  pay_net_pay: { en: "Net pay", id: "Gaji neto" },
  pay_gross: { en: "Gross", id: "Bruto" },
  pay_employee_deductions: { en: "Employee deductions", id: "Potongan karyawan" },
  pay_employer_cost: { en: "Employer cost", id: "Biaya pemberi kerja" },
  pay_sign_off: { en: "Sign off payroll", id: "Setujui penggajian" },
  pay_export_packet: { en: "Export review packet", id: "Ekspor paket tinjauan" },
  pay_ready: { en: "Ready to sign off", id: "Siap disetujui" },
  pay_must_fix: { en: "{count} must-fix item(s)", id: "{count} hal wajib diperbaiki" },
  pay_blocking: { en: "{count} blocking anomaly(ies)", id: "{count} anomali penghambat" },
  pay_no_blocking: { en: "No blocking anomalies", id: "Tidak ada anomali penghambat" },
  pay_anomalies: { en: "Anomalies", id: "Anomali" },
  pay_resolve: { en: "Resolve", id: "Selesaikan" },
  pay_employee: { en: "Employee", id: "Karyawan" },
  pay_bpjs: { en: "BPJS", id: "BPJS" },
  pay_pph21: { en: "PPh 21", id: "PPh 21" },
  pay_deductions: { en: "Deductions", id: "Potongan" },
  pay_net: { en: "Net", id: "Neto" },
  pay_payslip: { en: "Payslip", id: "Slip gaji" },
  pay_base: { en: "base {amount}", id: "pokok {amount}" },
  pay_view: { en: "View", id: "Lihat" },
  pay_view_payslip_aria: { en: "View payslip for {name}", id: "Lihat slip gaji {name}" },
  pay_no_payment_notice: {
    en: "No payment execution. Export is a review packet for payroll/finance.",
    id: "Tanpa eksekusi pembayaran. Ekspor adalah paket tinjauan untuk penggajian/keuangan.",
  },
  pay_resolve_title: { en: "Resolve blocking anomaly", id: "Selesaikan anomali penghambat" },
  pay_resolve_subtitle: {
    en: "This is a named exception, not a silent override. The reason is audited with the run.",
    id: "Ini pengecualian bernama, bukan pengesampingan diam-diam. Alasan diaudit bersama proses.",
  },
  pay_recording: { en: "Recording…", id: "Mencatat…" },
  pay_record_exception: { en: "Record exception", id: "Catat pengecualian" },
  pay_resolve_notice: {
    en: "{code} stays visible in the audit receipt. A human owns the treatment; the app does not recalculate the line.",
    id: "{code} tetap terlihat di bukti audit. Manusia yang bertanggung jawab atas perlakuan; aplikasi tidak menghitung ulang baris.",
  },
  pay_reason_hint: {
    en: "At least 10 characters. Who reviewed it, and why is this correct?",
    id: "Minimal 10 karakter. Siapa yang meninjau, dan mengapa ini benar?",
  },
  pay_payslip_title: { en: "Payslip", id: "Slip gaji" },
  pay_payslip_subtitle: { en: "{kind} · {period} · read-only", id: "{kind} · {period} · hanya baca" },
  pay_loading_payslip: { en: "Loading payroll line…", id: "Memuat baris penggajian…" },
  pay_loading_payslip_body: { en: "Loading payslip…", id: "Memuat slip gaji…" },
  pay_company: { en: "Company", id: "Perusahaan" },
  pay_employee_fallback: { en: "Employee", id: "Karyawan" },
  pay_earnings: { en: "Earnings", id: "Pendapatan" },
  pay_gross_pay: { en: "Gross pay", id: "Gaji bruto" },
  pay_total_deductions: { en: "Total deductions", id: "Total potongan" },
  pay_take_home: { en: "Take-home pay", id: "Gaji bersih" },
  pay_employer_contrib: {
    en: "Employer contributions (not deducted)",
    id: "Kontribusi pemberi kerja (tidak dipotong)",
  },
  pay_no_employer_contrib: {
    en: "No employer contributions on this line.",
    id: "Tidak ada kontribusi pemberi kerja pada baris ini.",
  },
  pay_notes: { en: "Notes", id: "Catatan" },
  pay_reconciled_note: {
    en: "Reconciled from the stored payroll line. Read-only; this app never executes a payment.",
    id: "Direkonsiliasi dari baris penggajian tersimpan. Hanya baca; aplikasi ini tidak pernah mengeksekusi pembayaran.",
  },
  pay_none_line: { en: "None on this line.", id: "Tidak ada pada baris ini." },
  pay_approve_title: { en: "Sign off this payroll run", id: "Setujui proses penggajian ini" },
  pay_approve_subtitle: {
    en: "{kind} {period} · {count} employee(s)",
    id: "{kind} {period} · {count} karyawan",
  },
  pay_signing: { en: "Signing…", id: "Menyetujui…" },
  pay_approve_freeze: { en: "Approve and freeze", id: "Setujui dan kunci" },
  pay_approve_notice: {
    en: "Sign-off requires a fresh password. The run becomes immutable, the actor is {name}, and the audit receipt records the totals and payload hash. Corrections after this point supersede the run with a reason.",
    id: "Pengesahan memerlukan kata sandi baru. Proses menjadi tidak dapat diubah, pelakunya {name}, dan bukti audit mencatat total serta hash muatan. Koreksi setelah titik ini menggantikan proses dengan alasan.",
  },
  pay_confirm_password: { en: "Confirm your password", id: "Konfirmasi kata sandi Anda" },
  pay_preview_title: { en: "Review payroll inputs", id: "Tinjau masukan penggajian" },
  pay_preview_subtitle: {
    en: "{period} · hire/exit, holidays, and approved leave are server-derived; attendance is confirmed here",
    id: "{period} · masuk/keluar, hari libur, dan cuti disetujui berasal dari server; kehadiran dikonfirmasi di sini",
  },
  pay_compute_confirmed: { en: "Compute confirmed run", id: "Hitung proses terkonfirmasi" },
  pay_loading_preview: { en: "Loading preview…", id: "Memuat pratinjau…" },
  pay_preview_meta: {
    en: "{count} employee(s) · {blocking} attendance advisor(ies). Zero means pay the preview as proposed; any deduction or approved overtime needs a reason.",
    id: "{count} karyawan · {blocking} saran kehadiran. Nol berarti bayar pratinjau sesuai usulan; setiap potongan atau lembur yang disetujui memerlukan alasan.",
  },
  pay_thr_policy: { en: "THR policy: {state}", id: "Kebijakan THR: {state}" },
  pay_thr_absence: { en: "absence prorates", id: "ketidakhadiran diprorata" },
  pay_thr_no_proration: { en: "no absence proration", id: "tanpa prorata ketidakhadiran" },
  pay_not_confirmed: { en: "not confirmed", id: "belum dikonfirmasi" },
  pay_thr_policy_recorded: {
    en: "This policy is recorded on the run.",
    id: "Kebijakan ini tercatat pada proses.",
  },
  pay_no_absence_proration: { en: "No absence proration", id: "Tanpa prorata ketidakhadiran" },
  pay_prorate_absence: { en: "Prorate by absence", id: "Prorata berdasarkan ketidakhadiran" },
  pay_password_to_confirm: { en: "Password to confirm", id: "Kata sandi untuk konfirmasi" },
  pay_confirming: { en: "Confirming…", id: "Mengonfirmasi…" },
  pay_confirm_policy: { en: "Confirm policy", id: "Konfirmasi kebijakan" },
  pay_thr_pph: { en: "THR PPh 21: {state}", id: "PPh 21 THR: {state}" },
  pay_withhold_ter: { en: "withhold at TER", id: "dipotong dengan TER" },
  pay_defer_annual: { en: "defer to annual reconciliation", id: "ditangguhkan ke rekonsiliasi tahunan" },
  pay_pph_recorded: {
    en: "The choice is recorded on the run and audited.",
    id: "Pilihan tercatat pada proses dan diaudit.",
  },
  pay_withhold_pph: { en: "Withhold PPh 21 at TER", id: "Potong PPh 21 dengan TER" },
  pay_defer_pph: { en: "Defer to annual reconciliation", id: "Tangguhkan ke rekonsiliasi tahunan" },
  pay_confirm_pph: { en: "Confirm PPh policy", id: "Konfirmasi kebijakan PPh" },
  pay_col_eligible: { en: "Eligible", id: "Memenuhi syarat" },
  pay_col_present: { en: "Present", id: "Hadir" },
  pay_col_unpaid: { en: "Unpaid", id: "Tidak dibayar" },
  pay_col_deduct_half: { en: "Deduct ½d", id: "Potong ½h" },
  pay_col_overtime: { en: "Overtime min", id: "Lembur mnt" },
  pay_col_bonus: { en: "Bonus", id: "Bonus" },
  pay_col_additional: { en: "Add'l", id: "Tambahan" },
  pay_col_loan: { en: "Loan", id: "Pinjaman" },
  pay_col_other: { en: "Other ded.", id: "Potongan lain" },
  pay_col_severance: { en: "Severance", id: "Pesangon" },
  pay_col_unused_half: { en: "Unused ½d", id: "Sisa ½h" },
  pay_col_leave_per_day: { en: "Leave/day", id: "Cuti/hari" },
  pay_col_reason: { en: "Reason", id: "Alasan" },
  pay_row_workdays: {
    en: "{workdays} workdays · {non} non-employed",
    id: "{workdays} hari kerja · {non} non-karyawan",
  },
  pay_row_leave_loan: {
    en: "leave {days}d · loan {amount}",
    id: "cuti {days}h · pinjaman {amount}",
  },
  pay_row_severance: { en: "table severance {amount}", id: "pesangon tabel {amount}" },
  pay_days_short: { en: "{count}d", id: "{count}h" },
  pay_aria_deduct: { en: "Deduct half-days for {name}", id: "Potong setengah hari untuk {name}" },
  pay_aria_overtime: { en: "Approved overtime minutes for {name}", id: "Menit lembur disetujui untuk {name}" },
  pay_aria_bonus: { en: "Bonus for {name}", id: "Bonus untuk {name}" },
  pay_aria_additional: { en: "Additional allowance for {name}", id: "Tunjangan tambahan untuk {name}" },
  pay_aria_loan: { en: "Loan for {name}", id: "Pinjaman untuk {name}" },
  pay_aria_loan_deduction: { en: "Loan deduction for {name}", id: "Potongan pinjaman untuk {name}" },
  pay_aria_other: { en: "Other deductions for {name}", id: "Potongan lain untuk {name}" },
  pay_aria_severance: { en: "Severance for {name}", id: "Pesangon untuk {name}" },
  pay_aria_unused: { en: "Unused half-days for {name}", id: "Sisa setengah hari untuk {name}" },
  pay_aria_leave_payout: { en: "Leave payout per day for {name}", id: "Pembayaran cuti per hari untuk {name}" },
  pay_aria_reason: { en: "Reason for {name}", id: "Alasan untuk {name}" },
  pay_no_loan: { en: "No loan", id: "Tanpa pinjaman" },
  pay_active_loan: { en: "Active loan", id: "Pinjaman aktif" },
  pay_reason_placeholder: { en: "10+ chars if adjusting", id: "10+ karakter jika menyesuaikan" },
  pay_preview_footer: {
    en: "The server rebuilds this preview and rejects any salary, calendar, or leave value that is not in it.",
    id: "Server membangun ulang pratinjau ini dan menolak nilai gaji, kalender, atau cuti yang tidak ada di dalamnya.",
  },
  pay_annual_title: { en: "Annual PPh 21 · 1721-A1 reconciliation", id: "PPh 21 tahunan · rekonsiliasi 1721-A1" },
  pay_annual_subtitle: {
    en: "Approved monthly and THR runs only. Final-settlement severance follows a separate tax treatment. This is a review report, not a payment instruction.",
    id: "Hanya proses bulanan dan THR yang disetujui. Pesangon penyelesaian akhir mengikuti perlakuan pajak terpisah. Ini laporan tinjauan, bukan instruksi pembayaran.",
  },
  pay_tax_year: { en: "Tax year", id: "Tahun pajak" },
  pay_withheld: { en: "Withheld", id: "Dipotong" },
  pay_annual_due: { en: "Annual tax due", id: "Pajak tahunan terutang" },
  pay_over_withheld: { en: "Over-withheld", id: "Kelebihan potong" },
  pay_col_jht_jp: { en: "JHT + JP", id: "JHT + JP" },
  pay_col_occupational: { en: "Occupational", id: "Jabatan" },
  pay_col_ptkp: { en: "PTKP", id: "PTKP" },
  pay_col_taxable: { en: "Taxable", id: "Kena pajak" },
  pay_col_tax_due: { en: "Tax due", id: "Pajak terutang" },
  pay_col_withheld: { en: "Withheld", id: "Dipotong" },
  pay_col_delta: { en: "Delta", id: "Selisih" },
  pay_no_annual_runs: {
    en: "No approved monthly or THR runs in {year}.",
    id: "Tidak ada proses bulanan atau THR yang disetujui pada {year}.",
  },
  pay_annual_notice: {
    en: "A positive delta means more tax was withheld than the annual liability. A negative delta means the employee still owes tax. A named human must decide how the true-up is settled; this app never transfers money.",
    id: "Selisih positif berarti pajak yang dipotong lebih besar dari kewajiban tahunan. Selisih negatif berarti karyawan masih berutang pajak. Manusia bernama harus memutuskan cara penyelesaian selisih; aplikasi ini tidak pernah mentransfer uang.",
  },
  pay_export_title: { en: "Export the payroll review packet", id: "Ekspor paket tinjauan penggajian" },
  pay_cancel_export: { en: "Cancel export", id: "Batalkan ekspor" },
  pay_writing: { en: "Writing…", id: "Menulis…" },
  pay_write_xlsx: { en: "Write XLSX", id: "Tulis XLSX" },
  pay_export_notice: {
    en: "This is a review packet for payroll/finance, not a bank instruction. The workbook contains a summary sheet and one line per employee. The export is written to the audit chain.",
    id: "Ini paket tinjauan untuk penggajian/keuangan, bukan instruksi bank. Buku kerja berisi lembar ringkasan dan satu baris per karyawan. Ekspor dicatat di rantai audit.",
  },
  pay_destination: { en: "Destination path", id: "Lokasi tujuan" },
  pay_destination_hint: {
    en: "Absolute path on this machine. In browser preview the file is simulated.",
    id: "Lokasi absolut di perangkat ini. Di pratinjau browser berkas disimulasikan.",
  },
  pay_writing_line: {
    en: "Writing line {current} of {total}…",
    id: "Menulis baris {current} dari {total}…",
  },

  settings_subtitle: {
    en: "Company, operators, statutory tables, backup, and the audit chain.",
    id: "Perusahaan, operator, tabel statutori, cadangan, dan rantai audit.",
  },
  settings_local_only: { en: "local-only install", id: "instalasi lokal saja" },
  settings_company: { en: "Company", id: "Perusahaan" },
  settings_legal_name: { en: "Legal name", id: "Nama legal" },
  settings_npwp: { en: "NPWP", id: "NPWP" },
  settings_address: { en: "Address", id: "Alamat" },
  settings_timezone: { en: "Timezone", id: "Zona waktu" },
  settings_currency: { en: "Currency", id: "Mata uang" },
  settings_currency_value: { en: "IDR · integer sen", id: "IDR · sen bilangan bulat" },
  settings_role_model: { en: "Role model", id: "Model peran" },
  settings_role_model_value: { en: "one hr_operator role", id: "satu peran hr_operator" },
  settings_operators: { en: "Operators", id: "Operator" },
  settings_operators_sub: {
    en: "same permissions, separate names",
    id: "izin sama, nama terpisah",
  },
  settings_add_operator: { en: "Add operator", id: "Tambah operator" },
  settings_disable_operator_prompt: {
    en: "Password for {name}, to disable @{username}",
    id: "Kata sandi untuk {name}, untuk menonaktifkan @{username}",
  },
  settings_disable: { en: "Disable", id: "Nonaktifkan" },
  settings_operators_note: {
    en: "Up to three HR operators share one role. Every audit entry records which person acted. There is no admin, manager, finance, employee, or candidate login.",
    id: "Hingga tiga operator HR berbagi satu peran. Setiap entri audit mencatat siapa yang bertindak. Tidak ada login admin, manajer, keuangan, karyawan, atau kandidat.",
  },
  settings_audit_chain: { en: "Audit chain", id: "Rantai audit" },
  settings_audit_sub: { en: "SHA-256 · append-only", id: "SHA-256 · hanya tambah" },
  settings_verify_chain: { en: "Verify chain", id: "Verifikasi rantai" },
  settings_verify_hint: {
    en: "Runs on demand and on the daily scheduler tick while unlocked.",
    id: "Berjalan sesuai permintaan dan pada penjadwal harian saat tidak terkunci.",
  },
  settings_verified_entries: { en: "Verified {count} entries.", id: "Memverifikasi {count} entri." },
  settings_head_hash: { en: "head {hash}…", id: "kepala {hash}…" },
  settings_anchor: { en: "Anchor:", id: "Jangkar:" },
  settings_anchor_live: {
    en: " · {detail} (live {seq})",
    id: " · {detail} (langsung {seq})",
  },
  settings_checking: { en: "checking", id: "memeriksa" },
  anchor_file: { en: "File", id: "Berkas" },
  anchor_keychain: { en: "Keychain", id: "Keychain" },
  anchor_sequence: { en: "Sequence {seq} · live {live}", id: "Urutan {seq} · langsung {live}" },
  anchor_repair: { en: "Repair anchor", id: "Perbaiki jangkar" },
  anchor_repair_title: { en: "Repair partial audit anchor", id: "Perbaiki jangkar audit parsial" },
  anchor_repair_warning: {
    en: "The intact slot will be copied to both locations after fresh authentication. No audit history is changed.",
    id: "Slot yang utuh akan disalin ke kedua lokasi setelah autentikasi ulang. Riwayat audit tidak diubah.",
  },
  anchor_reanchor: { en: "Re-anchor chain", id: "Jangkar ulang rantai" },
  anchor_reanchor_title: { en: "Explicitly re-anchor audit chain", id: "Jangkar ulang rantai audit secara eksplisit" },
  anchor_reanchor_warning: {
    en: "This declares the current database head authoritative and overwrites both anchor slots. Use only after verifying a backup or investigating the mismatch. The decision is audited.",
    id: "Ini menyatakan kepala database saat ini sebagai acuan dan menimpa kedua slot jangkar. Gunakan hanya setelah memverifikasi cadangan atau menyelidiki ketidakcocokan. Keputusan diaudit.",
  },
  anchor_reason: { en: "Reason", id: "Alasan" },
  anchor_confirmation: { en: "Type REANCHOR", id: "Ketik REANCHOR" },
  anchor_confirmation_hint: {
    en: "Required only for an explicit re-anchor.",
    id: "Diwajibkan hanya untuk jangkar ulang eksplisit.",
  },
  anchor_login_prompt: {
    en: "Audit anchor verification blocked sign-in. Inspect and repair the anchor, then sign in again.",
    id: "Verifikasi jangkar audit memblokir masuk. Periksa dan perbaiki jangkar, lalu masuk kembali.",
  },
  settings_diagnostics_aria: { en: "Diagnostic bundle path", id: "Lokasi bundel diagnostik" },
  settings_diagnostics_export: { en: "Export diagnostics", id: "Ekspor diagnostik" },
  settings_audit_export_aria: { en: "Audit export path", id: "Lokasi ekspor audit" },
  settings_audit_export: { en: "Export audit JSON", id: "Ekspor audit JSON" },
  settings_audit_filter_placeholder: {
    en: "Filter audit by action, actor, subject…",
    id: "Saring audit berdasarkan tindakan, pelaku, subjek…",
  },
  settings_audit_filter_aria: { en: "Filter audit entries", id: "Saring entri audit" },
  settings_recent: { en: "{count} recent", id: "{count} terbaru" },
  settings_recent_aria: { en: "Recent audit entries", id: "Entri audit terbaru" },
  settings_no_audit: { en: "No audit entries yet.", id: "Belum ada entri audit." },
  settings_audit_note: {
    en: "Each entry hashes its content and the previous hash. A changed row invalidates every later hash. Audit rows survive erasure and payroll retention.",
    id: "Setiap entri me-hash isinya dan hash sebelumnya. Baris yang berubah membatalkan setiap hash berikutnya. Baris audit bertahan dari penghapusan dan retensi penggajian.",
  },
  settings_backup: { en: "Backup", id: "Cadangan" },
  settings_backup_sub: { en: "Database + documents + key, hashed", id: "Basis data + dokumen + kunci, di-hash" },
  settings_backup_path: { en: "Backup path", id: "Lokasi cadangan" },
  settings_backup_hint_desktop: {
    en: "One encrypted archive with the database, documents, and key.",
    id: "Satu arsip terenkripsi berisi basis data, dokumen, dan kunci.",
  },
  settings_backup_hint_browser: {
    en: "Browser preview does not write a file.",
    id: "Pratinjau browser tidak menulis berkas.",
  },
  settings_create_backup: { en: "Create encrypted backup set", id: "Buat set cadangan terenkripsi" },
  settings_backup_written: {
    en: "Encrypted backup set written: {size} KB (database + documents + key vault). Store it offline.",
    id: "Set cadangan terenkripsi ditulis: {size} KB (basis data + dokumen + brankas kunci). Simpan secara offline.",
  },
  settings_diagnostics_wrote: { en: "Wrote {size} KB to {path}", id: "Menulis {size} KB ke {path}" },
  settings_audit_export_wrote: { en: "Exported {size} KB to {path}", id: "Mengekspor {size} KB ke {path}" },
  settings_tables: { en: "Statutory rate tables", id: "Tabel tarif statutori" },
  settings_tables_verified: { en: "{verified}/7 verified", id: "{verified}/7 terverifikasi" },
  settings_tables_reviewed: { en: "{reviewed}/7 reviewed", id: "{reviewed}/7 ditinjau" },
  settings_tables_empty: {
    en: "No rate tables yet. Payroll refuses to compute until the seven required tables are entered, effective-dated, and verified against a source.",
    id: "Belum ada tabel tarif. Penggajian menolak menghitung sampai tujuh tabel wajib diisi, diberi tanggal berlaku, dan diverifikasi terhadap sumber.",
  },
  settings_table_kind: { en: "Kind", id: "Jenis" },
  settings_verified: { en: "verified", id: "terverifikasi" },
  settings_unverified: { en: "unverified", id: "belum terverifikasi" },
  settings_security: { en: "Security posture", id: "Postur keamanan" },
  settings_security_local: { en: "Local login + app lock", id: "Login lokal + kunci aplikasi" },
  settings_security_reauth: {
    en: "Re-auth for payroll, erasure, rejection",
    id: "Autentikasi ulang untuk penggajian, penghapusan, penolakan",
  },
  settings_security_no_payment: { en: "No payment execution", id: "Tanpa eksekusi pembayaran" },
  settings_security_no_logins: { en: "No employee/manager logins", id: "Tanpa login karyawan/manajer" },
  settings_security_no_telemetry: { en: "No telemetry by default", id: "Tanpa telemetri secara bawaan" },
  settings_security_sqlcipher: { en: "SQLCipher database at rest", id: "Basis data SQLCipher saat disimpan" },
  settings_security_documents: { en: "Encrypted documents + backups", id: "Dokumen + cadangan terenkripsi" },
  settings_security_vault: { en: "Password-bound key vault", id: "Brankas kunci terikat kata sandi" },
  settings_on: { en: "on", id: "aktif" },
  settings_off: { en: "off", id: "nonaktif" },
  settings_browser_preview: { en: "browser preview", id: "pratinjau browser" },
  settings_argon: { en: "Argon2id + wrapped data key", id: "Argon2id + kunci data terbungkus" },
  settings_chacha: { en: "ChaCha20-Poly1305", id: "ChaCha20-Poly1305" },
  settings_encryption_notice: {
    en: "The database and uploaded documents are encrypted with a random data key. Your password wraps the vault key; the 64-hex recovery key opens the database if the password or vault file is lost. File it offline.",
    id: "Basis data dan dokumen yang diunggah dienkripsi dengan kunci data acak. Kata sandi Anda membungkus kunci brankas; kunci pemulihan 64 heksadesimal membuka basis data jika kata sandi atau berkas brankas hilang. Simpan secara offline.",
  },
  settings_recovery_key: { en: "Recovery key", id: "Kunci pemulihan" },
  settings_recovery_copy: {
    en: "Export the 64-character key for offline storage, or re-protect the key file with the current Windows user. Both actions require your password.",
    id: "Ekspor kunci 64 karakter untuk penyimpanan offline, atau lindungi ulang berkas kunci dengan pengguna Windows saat ini. Kedua tindakan memerlukan kata sandi Anda.",
  },
  settings_manage_recovery: { en: "Manage recovery key", id: "Kelola kunci pemulihan" },
  settings_change_password: { en: "Change password", id: "Ubah kata sandi" },
  settings_appearance: { en: "Appearance & language", id: "Tampilan & bahasa" },
  settings_appearance_hint: {
    en: "The theme applies across every surface. All interface content is translated; company records, names, and server messages stay as entered.",
    id: "Tema berlaku di setiap permukaan. Seluruh konten antarmuka diterjemahkan; data perusahaan, nama, dan pesan server tetap seperti dimasukkan.",
  },
  settings_theme: { en: "Theme", id: "Tema" },
  settings_theme_system: { en: "System ({mode})", id: "Sistem ({mode})" },
  settings_theme_light: { en: "Light", id: "Terang" },
  settings_theme_dark: { en: "Dark", id: "Gelap" },
  settings_language: { en: "Language", id: "Bahasa" },
  settings_language_en: { en: "English", id: "Inggris" },
  settings_language_id: { en: "Bahasa Indonesia", id: "Bahasa Indonesia" },
  settings_i18n_pending: { en: "Bahasa native-speaker review: pending.", id: "Tinjauan penutur bahasa Bahasa: menunggu." },
  settings_i18n_stale: { en: "Bahasa review is stale; the catalog changed after sign-off.", id: "Tinjauan Bahasa sudah kedaluwarsa; katalog berubah setelah persetujuan." },
  settings_i18n_reviewed: { en: "Bahasa reviewed by {name} on {date}.", id: "Bahasa ditinjau oleh {name} pada {date}." },
  settings_updates: { en: "Updates", id: "Pembaruan" },
  settings_updates_hint: {
    en: "Everything works offline. No account, no subscription, no update server.",
    id: "Semua berfungsi offline. Tanpa akun, tanpa langganan, tanpa server pembaruan.",
  },
  settings_updates_body: {
    en: "Automatic updates are off in this free edition — there is no hosted update server and no telemetry. To upgrade, install a newer build from the same source you got this one. Your database and audit chain stay compatible.",
    id: "Pembaruan otomatis dimatikan pada edisi gratis ini — tidak ada server pembaruan dan tidak ada telemetri. Untuk meningkatkan versi, pasang build yang lebih baru dari sumber yang sama. Basis data dan rantai audit Anda tetap kompatibel.",
  },
  settings_session: { en: "Session", id: "Sesi" },
  settings_signed_in: { en: "Signed in {date}", id: "Masuk {date}" },
  settings_reauth_fresh: { en: "Re-auth fresh: {value}", id: "Autentikasi ulang baru: {value}" },
  settings_auto_lock: { en: "Automatic lock", id: "Kunci otomatis" },
  settings_auto_lock_hint: { en: "1–120 minutes of inactivity", id: "1–120 menit tanpa aktivitas" },
  settings_auto_lock_note: {
    en: "Inactivity closes the database and clears cached payroll, people, and documents. Ctrl+Shift+L locks immediately.",
    id: "Tidak ada aktivitas menutup basis data dan membersihkan cache penggajian, karyawan, serta dokumen. Ctrl+Shift+L mengunci segera.",
  },
  settings_compliance: { en: "Compliance", id: "Kepatuhan" },
  settings_compliance_sub: {
    en: "Retention, erasure, and breach response. Nothing here sends data anywhere.",
    id: "Retensi, penghapusan, dan respons kebocoran. Tidak ada yang mengirim data ke mana pun.",
  },
  settings_company_title: { en: "Company profile", id: "Profil perusahaan" },
  settings_company_subtitle: {
    en: "Used on payslips, offers, and the payroll review packet.",
    id: "Digunakan pada slip gaji, penawaran, dan paket tinjauan penggajian.",
  },
  settings_save_company: { en: "Save company", id: "Simpan perusahaan" },
  settings_holidays: { en: "Public holidays", id: "Hari libur nasional" },
  settings_holidays_sub: {
    en: "excluded from workdays, leave, and proration",
    id: "dikecualikan dari hari kerja, cuti, dan prorata",
  },
  settings_no_holidays: {
    en: "No holidays yet. Payroll, leave, and attendance share this calendar.",
    id: "Belum ada hari libur. Penggajian, cuti, dan kehadiran berbagi kalender ini.",
  },
  settings_holiday_date_aria: { en: "Holiday date", id: "Tanggal hari libur" },
  settings_holiday_name: { en: "Holiday name", id: "Nama hari libur" },
  settings_add_holiday: { en: "Add holiday", id: "Tambah hari libur" },
  settings_provider: { en: "Provider", id: "Penyedia" },
  settings_provider_sub: { en: "server-side configuration", id: "konfigurasi sisi server" },
  settings_provider_current: {
    en: "Current: {value}. The key itself is never stored; it is read from the environment at call time.",
    id: "Saat ini: {value}. Kuncinya sendiri tidak pernah disimpan; dibaca dari lingkungan saat panggilan.",
  },
  settings_provider_offline: { en: "offline (no provider configured)", id: "offline (belum ada penyedia terkonfigurasi)" },
  settings_configured: { en: "configured", id: "terkonfigurasi" },
  settings_offline: { en: "offline", id: "luring" },
  settings_last_check: { en: "last check {code}", id: "pemeriksaan terakhir {code}" },
  settings_checked: {
    en: "Checked {date} · {ms} ms · {message}",
    id: "Diperiksa {date} · {ms} ms · {message}",
  },
  settings_provider_label: { en: "Provider", id: "Penyedia" },
  settings_base_url: { en: "Base URL", id: "URL dasar" },
  settings_base_url_hint: {
    en: "HTTPS, or http://localhost for local models. OpenCode Go ignores this.",
    id: "HTTPS, atau http://localhost untuk model lokal. OpenCode Go mengabaikan ini.",
  },
  settings_model: { en: "Model", id: "Model" },
  settings_model_placeholder: { en: "model id", id: "id model" },
  settings_key_env: { en: "Key environment variable", id: "Variabel lingkungan kunci" },
  settings_current_password: { en: "Current password", id: "Kata sandi saat ini" },
  settings_current_password_hint: {
    en: "Required to change or clear the provider.",
    id: "Diperlukan untuk mengubah atau menghapus penyedia.",
  },
  settings_save_provider: { en: "Save provider", id: "Simpan penyedia" },
  settings_testing: { en: "Testing…", id: "Menguji…" },
  settings_test_connection: { en: "Test connection", id: "Uji koneksi" },
  settings_disable_provider: { en: "Disable provider", id: "Nonaktifkan penyedia" },
  settings_legacy: { en: "Legacy export", id: "Ekspor lama" },
  settings_legacy_sub: { en: "frozen JSON, audited", id: "JSON beku, diaudit" },
  settings_legacy_body: {
    en: "Import an export from the previous edition. A pre-import backup set is written first; re-running the same file is idempotent.",
    id: "Impor ekspor dari edisi sebelumnya. Set cadangan pra-impor ditulis terlebih dahulu; menjalankan ulang berkas yang sama bersifat idempoten.",
  },
  settings_choose_export: { en: "Choose export…", id: "Pilih ekspor…" },
  settings_file_picking: {
    en: "File picking is available in the desktop app.",
    id: "Pemilihan berkas tersedia di aplikasi desktop.",
  },
  settings_ready_import: {
    en: "{count} row(s) ready to import · {skipped} skipped table(s)",
    id: "{count} baris siap diimpor · {skipped} tabel dilewati",
  },
  settings_table_import: {
    en: "{table}: {inserted} inserted, {skipped} skipped",
    id: "{table}: {inserted} dimasukkan, {skipped} dilewati",
  },
  settings_password_write_hint: {
    en: "Required before writing imported records.",
    id: "Diperlukan sebelum menulis data hasil impor.",
  },
  settings_importing: { en: "Importing…", id: "Mengimpor…" },
  settings_import_export: { en: "Import this export", id: "Impor ekspor ini" },
  settings_import_committed: { en: "Import committed.", id: "Impor dikomit." },
  settings_import_errors: {
    en: "The export has validation errors; nothing was written.",
    id: "Ekspor memiliki kesalahan validasi; tidak ada yang ditulis.",
  },
  settings_already_imported: {
    en: " This source was already imported.",
    id: " Sumber ini sudah pernah diimpor.",
  },
  settings_add_operator_title: { en: "Add an HR operator", id: "Tambah operator HR" },
  settings_add_operator_sub: {
    en: "Same role and permissions. The audit chain records which person acted.",
    id: "Peran dan izin sama. Rantai audit mencatat siapa yang bertindak.",
  },
  settings_display_name: { en: "Display name", id: "Nama tampilan" },
  settings_their_password: { en: "Their password", id: "Kata sandi mereka" },
  settings_password_hint: { en: "At least 12 characters.", id: "Minimal 12 karakter." },
  settings_confirm_their_password: { en: "Confirm their password", id: "Konfirmasi kata sandi mereka" },
  settings_your_password: { en: "Your password", id: "Kata sandi Anda" },
  settings_your_password_hint: {
    en: "Confirms the operator add and wraps the vault for the new account.",
    id: "Mengonfirmasi penambahan operator dan membungkus brankas untuk akun baru.",
  },
  settings_adding: { en: "Adding…", id: "Menambahkan…" },
  settings_change_password_title: { en: "Change password", id: "Ubah kata sandi" },
  settings_change_password_sub: {
    en: "Rewraps the key vault; the database key and recovery key stay the same.",
    id: "Membungkus ulang brankas kunci; kunci basis data dan kunci pemulihan tetap sama.",
  },
  settings_password_changed: {
    en: "Password changed. The recovery key is unchanged.",
    id: "Kata sandi diubah. Kunci pemulihan tidak berubah.",
  },
  settings_changing: { en: "Changing…", id: "Mengubah…" },
  settings_import_csv_title: { en: "Import employees from CSV", id: "Impor karyawan dari CSV" },
  settings_import_csv_body: {
    en: "Required columns: employee_no, full_name, job_title, org_unit, hire_date. Optional: email, phone, ptkp_status, dependents, jkk_risk_class, npwp, bank_name, bank_account, bpjs_kesehatan_no, bpjs_ketenagakerjaan_no. All rows validate before anything is written.",
    id: "Kolom wajib: employee_no, full_name, job_title, org_unit, hire_date. Opsional: email, phone, ptkp_status, dependents, jkk_risk_class, npwp, bank_name, bank_account, bpjs_kesehatan_no, bpjs_ketenagakerjaan_no. Semua baris divalidasi sebelum ada yang ditulis.",
  },
  settings_import_csv_aria: { en: "Import employees CSV", id: "Impor CSV karyawan" },
  settings_imported_employees: {
    en: "Imported {count} employee(s).",
    id: "{count} karyawan diimpor.",
  },
  settings_rejected: { en: "Rejected: {errors}", id: "Ditolak: {errors}" },
  settings_recovery_modal_sub: {
    en: "Anyone with this key and the database can read the data. Store it offline.",
    id: "Siapa pun yang memiliki kunci ini dan basis datanya dapat membaca data. Simpan secara offline.",
  },
  settings_password_before_key: {
    en: "Required before the key can be shown or rotated.",
    id: "Diperlukan sebelum kunci dapat ditampilkan atau dirotasi.",
  },
  settings_copy: { en: "Copy", id: "Salin" },
  settings_recovery_keep: {
    en: "Keep this in a password manager or offline safe. It is the only way to open the data if this Windows user or machine is lost.",
    id: "Simpan di pengelola kata sandi atau brankas offline. Ini satu-satunya cara membuka data jika pengguna Windows atau mesin ini hilang.",
  },
  settings_checking_button: { en: "Checking…", id: "Memeriksa…" },
  settings_show_recovery: { en: "Show recovery key", id: "Tampilkan kunci pemulihan" },
  settings_rotate_title: { en: "Rotate the data key", id: "Rotasi kunci data" },
  settings_rotate_body: {
    en: "Rekeys the database and re-encrypts every document. The old recovery key stops working immediately. A sealed journal lets an interrupted rotation resume on the next launch.",
    id: "Mengganti kunci basis data dan mengenkripsi ulang setiap dokumen. Kunci pemulihan lama langsung berhenti berfungsi. Jurnal tersegel memungkinkan rotasi yang terputus dilanjutkan saat peluncuran berikutnya.",
  },
  settings_rotate_confirm: {
    en: "I understand the old recovery key will stop working.",
    id: "Saya memahami kunci pemulihan lama akan berhenti berfungsi.",
  },
  settings_rotate_button: { en: "Rotate data key", id: "Rotasi kunci data" },
  settings_rotate_notice: {
    en: "Data key rotated. The old recovery key no longer works; store this new one before closing.",
    id: "Kunci data dirotasi. Kunci pemulihan lama tidak lagi berfungsi; simpan kunci baru ini sebelum menutup.",
  },
  settings_copied_notice: {
    en: "Recovery key copied. The clipboard is cleared in 60 seconds.",
    id: "Kunci pemulihan disalin. Papan klip dibersihkan dalam 60 detik.",
  },
  settings_copy_failed: {
    en: "Copy failed; select the key text and copy it manually.",
    id: "Penyalinan gagal; pilih teks kunci dan salin secara manual.",
  },

  compliance_retention: { en: "Retention", id: "Retensi" },
  compliance_active_due: {
    en: "{active} active policies · {due} due",
    id: "{active} kebijakan aktif · {due} jatuh tempo",
  },
  compliance_seed: { en: "Seed default policies", id: "Isi kebijakan bawaan" },
  compliance_purge_due: { en: "Purge due ({count})", id: "Hapus yang jatuh tempo ({count})" },
  compliance_hold: { en: "Hold", id: "Tangguhkan" },
  compliance_no_policies: {
    en: "No retention policies yet. Seed the defaults: candidates purge after 24 months, payroll archives after 10 years, audit rows are never erased.",
    id: "Belum ada kebijakan retensi. Isi bawaan: kandidat dihapus setelah 24 bulan, arsip penggajian setelah 10 tahun, baris audit tidak pernah dihapus.",
  },
  compliance_col_record: { en: "Record", id: "Data" },
  compliance_col_keep: { en: "Keep", id: "Simpan" },
  compliance_col_then: { en: "Then", id: "Lalu" },
  compliance_col_basis: { en: "Basis", id: "Dasar" },
  compliance_months: { en: "{count} months", id: "{count} bulan" },
  compliance_due_under: { en: "Due under policy", id: "Jatuh tempo menurut kebijakan" },
  compliance_due_aria: { en: "Retention-due records", id: "Data jatuh tempo retensi" },
  compliance_created: { en: "created {date}", id: "dibuat {date}" },
  compliance_due_on: { en: "due {date}", id: "jatuh tempo {date}" },
  compliance_on_hold: { en: "on hold", id: "ditangguhkan" },
  compliance_due_badge: { en: "due", id: "jatuh tempo" },
  compliance_holds: { en: "Holds", id: "Penangguhan" },
  compliance_holds_aria: { en: "Retention holds", id: "Penangguhan retensi" },
  compliance_until: { en: "until {date}", id: "sampai {date}" },
  compliance_indefinite: { en: "indefinite", id: "tanpa batas" },
  compliance_erasures: { en: "Erasure requests", id: "Permintaan penghapusan" },
  compliance_erasures_sub: {
    en: "approve → execute, both named, holds block",
    id: "setujui → jalankan, keduanya bernama, penangguhan menghalangi",
  },
  compliance_new_request: { en: "New request", id: "Permintaan baru" },
  compliance_no_erasures: {
    en: "No erasure requests. Execution purges candidate PII (or clears employee contact fields); audit rows and payroll records always survive.",
    id: "Tidak ada permintaan penghapusan. Eksekusi menghapus PII kandidat (atau membersihkan kolom kontak karyawan); baris audit dan data penggajian selalu bertahan.",
  },
  compliance_erasure_aria: { en: "Erasure requests", id: "Permintaan penghapusan" },
  compliance_requested: { en: "requested {date}", id: "diminta {date}" },
  compliance_retained: { en: "retained: {items}", id: "dipertahankan: {items}" },
  compliance_breaches: { en: "Breach incidents", id: "Insiden kebocoran" },
  compliance_breaches_sub: {
    en: "report → contain → notify → close",
    id: "laporkan → tangani → beri tahu → tutup",
  },
  compliance_report: { en: "Report", id: "Laporkan" },
  compliance_no_breaches: { en: "No incidents reported.", id: "Belum ada insiden dilaporkan." },
  compliance_breaches_aria: { en: "Breach incidents", id: "Insiden kebocoran" },
  compliance_containment_steps: {
    en: "{count} containment step(s)",
    id: "{count} langkah penanganan",
  },
  compliance_mark_notified: { en: "Mark notified", id: "Tandai diberitahukan" },
  compliance_erasure_title: { en: "Request erasure", id: "Minta penghapusan" },
  compliance_erasure_sub: {
    en: "Needs a reason of 10+ characters. Approval and execution are separate named gates.",
    id: "Memerlukan alasan 10+ karakter. Persetujuan dan eksekusi adalah gerbang bernama yang terpisah.",
  },
  compliance_subject_type: { en: "Subject type", id: "Jenis subjek" },
  compliance_candidate: { en: "Candidate", id: "Kandidat" },
  compliance_subject_id: { en: "Subject ID", id: "ID subjek" },
  compliance_subject_id_hint: {
    en: "Paste the full record ID from the directory or pipeline.",
    id: "Tempel ID data lengkap dari direktori atau alur.",
  },
  compliance_create_request: { en: "Create request", id: "Buat permintaan" },
  retention_review: { en: "Review", id: "Tinjau" },
  retention_title: { en: "Retention review · {name}", id: "Tinjauan retensi · {name}" },
  retention_subtitle: {
    en: "Preview the exact records and residual evidence before anonymizing.",
    id: "Pratinjau data dan bukti yang tersisa sebelum anonimisasi.",
  },
  retention_documents: { en: "Documents", id: "Dokumen" },
  retention_payroll: { en: "Payroll runs", id: "Penggajian" },
  retention_audit: { en: "Audit entries", id: "Entri audit" },
  retention_residual: {
    en: "Anonymization removes direct identity from the live profile, but statutory evidence remains:",
    id: "Anonimisasi menghapus identitas langsung dari profil aktif, tetapi bukti statutori tetap tersimpan:",
  },
  retention_employee_no: { en: "Type employee number", id: "Ketik nomor karyawan" },
  retention_archive_path: { en: "Archive destination", id: "Tujuan arsip" },
  retention_archive_path_hint: {
    en: "The encrypted .hrarchive file must not already exist.",
    id: "Berkas .hrarchive terenkripsi belum boleh ada.",
  },
  retention_passphrase: { en: "Archive passphrase", id: "Frasa sandi arsip" },
  retention_passphrase_hint: {
    en: "At least 12 characters. Store it with the archive; HRAgents cannot recover it.",
    id: "Minimal 12 karakter. Simpan bersama arsip; HRAgents tidak dapat memulihkannya.",
  },
  retention_passphrase_confirm: { en: "Confirm passphrase", id: "Konfirmasi frasa sandi" },
  retention_acknowledge: {
    en: "I understand payroll/audit history remains and direct anonymization deletes employee documents.",
    id: "Saya memahami riwayat penggajian/audit tetap tersimpan dan anonimisasi langsung menghapus dokumen karyawan.",
  },
  retention_anonymize: { en: "Anonymize without archive", id: "Anonimkan tanpa arsip" },
  retention_archive: { en: "Archive and anonymize", id: "Arsipkan dan anonimkan" },
  retention_done: {
    en: "Live profile anonymized; {count} document deletion(s) queued.",
    id: "Profil aktif dianonimkan; {count} penghapusan dokumen masuk antrean.",
  },
  compliance_purge_title: {
    en: "Purge retention-due candidates",
    id: "Hapus kandidat yang jatuh tempo retensi",
  },
  compliance_purge_sub: {
    en: "Every subject is purged through the erasure lifecycle and audited individually.",
    id: "Setiap subjek dihapus melalui siklus hidup penghapusan dan diaudit satu per satu.",
  },
  compliance_purging: { en: "Purging…", id: "Menghapus…" },
  compliance_purge_button: { en: "Purge due subjects", id: "Hapus subjek jatuh tempo" },
  compliance_purge_notice: {
    en: "This deletes candidate profiles, documents, communications, evaluations and applications whose retention window has elapsed. Holds are skipped. Audit rows and payroll records survive.",
    id: "Ini menghapus profil kandidat, dokumen, komunikasi, evaluasi, dan lamaran yang masa retensinya telah berakhir. Penangguhan dilewati. Baris audit dan data penggajian bertahan.",
  },
  compliance_purge_confirm: {
    en: "I have reviewed the due list and authorise this irreversible purge.",
    id: "Saya telah meninjau daftar jatuh tempo dan mengizinkan penghapusan permanen ini.",
  },
  compliance_execute_title: { en: "Execute erasure?", id: "Jalankan penghapusan?" },
  compliance_execute_sub: {
    en: "{type} {id} · holds block, audit survives",
    id: "{type} {id} · penangguhan menghalangi, audit bertahan",
  },
  compliance_executing: { en: "Executing…", id: "Menjalankan…" },
  compliance_execute_now: { en: "Execute now", id: "Jalankan sekarang" },
  compliance_execute_notice: {
    en: "This purges candidate PII (or clears employee contact fields) immediately. Payroll records and audit rows survive. A retention hold blocks it.",
    id: "Ini menghapus PII kandidat (atau membersihkan kolom kontak karyawan) segera. Data penggajian dan baris audit bertahan. Penangguhan retensi menghalanginya.",
  },
  compliance_breach_title: { en: "Report an incident", id: "Laporkan insiden" },
  compliance_breach_sub: {
    en: "Open → contained → notified → closed. Notification itself happens outside the app.",
    id: "Terbuka → ditangani → diberitahukan → ditutup. Pemberitahuan itu sendiri terjadi di luar aplikasi.",
  },
  compliance_what_happened: { en: "What happened", id: "Apa yang terjadi" },
  compliance_severity: { en: "Severity", id: "Keparahan" },
  compliance_low: { en: "Low", id: "Rendah" },
  compliance_medium: { en: "Medium", id: "Sedang" },
  compliance_high: { en: "High", id: "Tinggi" },
  compliance_critical: { en: "Critical", id: "Kritis" },
  compliance_hold_title: { en: "Place a retention hold", id: "Pasang penangguhan retensi" },
  compliance_hold_sub: {
    en: "Blocks erasure and retention purges for one subject until released or expired.",
    id: "Menghalangi penghapusan dan pembersihan retensi untuk satu subjek sampai dilepaskan atau kedaluwarsa.",
  },
  compliance_place_hold: { en: "Place hold", id: "Pasang penangguhan" },
  compliance_until_optional: { en: "Until (optional)", id: "Sampai (opsional)" },
  compliance_hold_reason_placeholder: { en: "Tax audit", id: "Pemeriksaan pajak" },
  compliance_consent_grant_prompt: {
    en: "Where did the consent come from? (email, signed form, date)",
    id: "Dari mana persetujuan ini berasal? (email, formulir bertanda tangan, tanggal)",
  },
  compliance_consent_withdraw_prompt: {
    en: "Why is consent being withdrawn? (min 5 characters)",
    id: "Mengapa persetujuan ditarik? (minimal 5 karakter)",
  },
  compliance_withdraw: { en: "Withdraw", id: "Tarik" },
  compliance_record_consent: { en: "Record consent", id: "Catat persetujuan" },

  review_title: { en: "Record accountant review", id: "Catat tinjauan akuntan" },
  review_subtitle: { en: "Review for {subject}", id: "Tinjauan untuk {subject}" },
  review_attestation: {
    en: "This records an external accountant's named attestation. HRAgents cannot verify the accountant or replace professional review.",
    id: "Ini mencatat pengesahan akuntan eksternal. HRAgents tidak dapat memverifikasi akuntan atau menggantikan tinjauan profesional.",
  },
  review_reviewer_name: { en: "Reviewer name", id: "Nama peninjau" },
  review_reviewer_firm: { en: "Firm", id: "Firma" },
  review_reference: { en: "Reference", id: "Referensi" },
  review_reference_hint: {
    en: "Engagement, licence, or correspondence reference.",
    id: "Referensi pekerjaan, lisensi, atau korespondensi.",
  },
  review_reviewed_on: { en: "Reviewed on", id: "Ditinjau pada" },
  review_note: { en: "Scope / note", id: "Ruang lingkup / catatan" },
  review_password: { en: "Your password", id: "Kata sandi Anda" },
  review_password_hint: {
    en: "Fresh authentication is required to record the attestation.",
    id: "Autentikasi ulang diperlukan untuk mencatat pengesahan.",
  },
  review_submit: { en: "Record review", id: "Catat tinjauan" },
  review_pending: { en: "review pending", id: "menunggu tinjauan" },
  review_latest: { en: "Latest: {name} · {date}", id: "Terbaru: {name} · {date}" },
  review_ready: {
    en: "All required statutory reviews are current.",
    id: "Semua tinjauan statutori yang diperlukan sudah berlaku.",
  },
  review_blocked: { en: "{count} review(s) required", id: "{count} tinjauan diperlukan" },
  review_hash: { en: "Hash {hash}", id: "Hash {hash}" },
  review_record: { en: "Record review", id: "Catat tinjauan" },
  review_export_packet: { en: "Review packet", id: "Paket tinjauan" },
  review_thr_policy: { en: "THR PPh 21 policy", id: "Kebijakan PPh 21 THR" },
  review_final_run: { en: "Final-settlement run", id: "Penggajian penyelesaian akhir" },
  review_annual_report: { en: "Annual 1721-A1 report", id: "Laporan 1721-A1 tahunan" },
  review_export: { en: "Export packet", id: "Ekspor paket" },
  review_export_title: { en: "Statutory review packet", id: "Paket tinjauan statutori" },
  review_export_subtitle: {
    en: "XLSX + JSON packet for a named accountant.",
    id: "Paket XLSX + JSON untuk akuntan yang ditunjuk.",
  },
  review_export_hint: {
    en: "Includes every table, effective date, formula row, content hash, demo warning, and a signature block.",
    id: "Berisi setiap tabel, tanggal berlaku, baris formula, hash isi, peringatan demo, dan blok tanda tangan.",
  },
  review_export_path_hint: {
    en: "The JSON sibling is written automatically.",
    id: "Berkas JSON di folder yang sama ditulis otomatis.",
  },
  review_export_result: {
    en: "Wrote {xlsx} and {json}.",
    id: "Menulis {xlsx} dan {json}.",
  },
  review_annual_export: { en: "Export reviewed report", id: "Ekspor laporan yang ditinjau" },
  review_annual_export_title: { en: "Export annual 1721-A1 review", id: "Ekspor tinjauan 1721-A1 tahunan" },
  review_annual_export_result: {
    en: "Wrote {path} · hash {hash}.",
    id: "Menulis {path} · hash {hash}.",
  },
  rates_title: { en: "Statutory rate tables", id: "Tabel tarif statutori" },
  rates_subtitle: {
    en: "Enter, effective-date, and verify every figure. Payroll refuses unverified tables.",
    id: "Isi, beri tanggal berlaku, dan verifikasi setiap angka. Penggajian menolak tabel yang belum terverifikasi.",
  },
  rates_verified_count: {
    en: "{verified} verified of {total}",
    id: "{verified} terverifikasi dari {total}",
  },
  rates_new_table: { en: "New table", id: "Tabel baru" },
  rates_empty: {
    en: "No tables yet. Create one, or seed the demo shapes in Pay and edit the figures.",
    id: "Belum ada tabel. Buat satu, atau isi bentuk demo di Gaji lalu ubah angkanya.",
  },
  rates_col_kind: { en: "Kind", id: "Jenis" },
  rates_col_effective: { en: "Effective", id: "Berlaku" },
  rates_col_rows: { en: "Rows", id: "Baris" },
  rates_col_state: { en: "State", id: "Status" },
  rates_col_source: { en: "Source", id: "Sumber" },
  rates_edit: { en: "Edit", id: "Ubah" },
  rates_edit_table: { en: "Edit table", id: "Ubah tabel" },
  rates_new_table_title: { en: "New table", id: "Tabel baru" },
  rates_effective_from: { en: "Effective from", id: "Berlaku mulai" },
  rates_effective_to: { en: "Effective to", id: "Berlaku sampai" },
  rates_optional: { en: "Optional.", id: "Opsional." },
  rates_amounts_note: {
    en: "Amounts are rupiah; rates are percent. Leave a field blank when the kind does not use it.",
    id: "Nominal dalam rupiah; tarif dalam persen. Biarkan kolom kosong bila jenis tidak menggunakannya.",
  },
  rates_col_key: { en: "Key / class", id: "Kunci / kelas" },
  rates_col_employee_pct: { en: "Employee %", id: "Karyawan %" },
  rates_col_employer_pct: { en: "Employer %", id: "Pemberi kerja %" },
  rates_col_wage_cap: { en: "Wage cap", id: "Batas upah" },
  rates_col_flat: { en: "Flat", id: "Flat" },
  rates_col_multiplier: { en: "Multiplier %", id: "Pengali %" },
  rates_col_lower: { en: "Lower", id: "Bawah" },
  rates_col_upper: { en: "Upper", id: "Atas" },
  rates_col_hours: { en: "Hours/month", id: "Jam/bulan" },
  rates_col_note: { en: "Note", id: "Catatan" },
  rates_remove_row_aria: { en: "Remove row {row}", id: "Hapus baris {row}" },
  rates_add_row: { en: "Add row", id: "Tambah baris" },
  rates_save_unverified: { en: "Save unverified", id: "Simpan belum terverifikasi" },
  rates_verify_title: { en: "Verify {kind}", id: "Verifikasi {kind}" },
  rates_source_note: { en: "Source note", id: "Catatan sumber" },
  rates_source_hint: {
    en: "Regulation, publication, or accountant reference. Required.",
    id: "Regulasi, publikasi, atau referensi akuntan. Wajib.",
  },
  rates_verifying: { en: "Verifying…", id: "Memverifikasi…" },
  rates_verify_table: { en: "Verify table", id: "Verifikasi tabel" },
  rates_demo_note: {
    en: "Demo rows are shapes only. Saving always clears verification; verify is a separate re-authenticated action.",
    id: "Baris demo hanya bentuk. Menyimpan selalu menghapus verifikasi; verifikasi adalah tindakan terpisah dengan autentikasi ulang.",
  },
  rates_saved_notice: {
    en: "Saved as unverified. Verify it with a source note before payroll can use it.",
    id: "Disimpan sebagai belum terverifikasi. Verifikasi dengan catatan sumber sebelum penggajian dapat memakainya.",
  },
  rates_verified_notice: {
    en: "Table verified and audited. Payroll can use it for the effective period.",
    id: "Tabel terverifikasi dan diaudit. Penggajian dapat memakainya untuk periode berlaku.",
  },
  rates_add_entry_error: { en: "Add at least one entry.", id: "Tambahkan minimal satu entri." },
} satisfies Record<string, { en: string; id: string }>;

export type StringKey = keyof typeof STRINGS;
export function hasString(key: string): key is StringKey {
  return key in STRINGS;
}
export type TranslateVars = Record<string, string | number>;
export type Translate = (key: StringKey, vars?: TranslateVars) => string;

const CATALOG = {
  en: Object.fromEntries(
    Object.entries(STRINGS).map(([key, value]) => [key, value.en]),
  ) as Record<StringKey, string>,
  id: Object.fromEntries(
    Object.entries(STRINGS).map(([key, value]) => [key, value.id]),
  ) as Record<StringKey, string>,
};

type LanguageContextValue = [Language, (language: Language) => void];
type ThemeContextValue = {
  theme: Theme;
  resolved: "light" | "dark";
  setTheme: (theme: Theme) => void;
};

const LanguageContext = createContext<LanguageContextValue | null>(null);
const ThemeContext = createContext<ThemeContextValue | null>(null);

function interpolate(template: string, vars?: TranslateVars): string {
  if (!vars) return template;
  return template.replaceAll(/\{(\w+)\}/g, (match, name: string) =>
    name in vars ? String(vars[name]) : match,
  );
}

export function LanguageProvider({ children }: { children: ReactNode }) {
  const [language, setLanguage] = useState<Language>(() => {
    try {
      return (localStorage.getItem("hragents.language") as Language) || "en";
    } catch {
      return "en";
    }
  });

  // Date/time helpers are module-level utilities used outside hooks. Keep their
  // locale in sync before children render so the first paint is already local.
  setFormatLocale(language === "id" ? "id-ID" : "en-GB");

  useEffect(() => {
    try {
      localStorage.setItem("hragents.language", language);
    } catch {
      // ignore
    }
    document.documentElement.lang = language === "id" ? "id" : "en";
  }, [language]);

  useEffect(() => {
    command<string | null>("setting_get", { key: "ui.language" })
      .then((value) => {
        if (value === "id" || value === "en") setLanguage(value);
      })
      .catch(() => undefined);
  }, []);

  const value = useMemo<LanguageContextValue>(
    () => [
      language,
      (next: Language) => {
        setLanguage(next);
        command("setting_set", { key: "ui.language", value: next }).catch(() => undefined);
      },
    ],
    [language],
  );
  return <LanguageContext.Provider value={value}>{children}</LanguageContext.Provider>;
}

export function useLanguage(): LanguageContextValue {
  const value = useContext(LanguageContext);
  if (!value) throw new Error("useLanguage must be used inside LanguageProvider");
  return value;
}

export function useStrings(language: Language): Record<StringKey, string> {
  return CATALOG[language];
}

export function useT(): Translate {
  const context = useContext(LanguageContext);
  const language = context?.[0] ?? "en";
  return useMemo<Translate>(() => {
    const translate: Translate = (key, vars) => interpolate(STRINGS[key][language], vars);
    setRuntimeTranslator((runtimeKey, vars) => {
      const entry = STRINGS[runtimeKey as StringKey];
      return entry ? interpolate(entry[language], vars) : runtimeKey;
    });
    return translate;
  }, [language]);
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [theme, setTheme] = useState<Theme>(() => {
    try {
      return (localStorage.getItem("hragents.theme") as Theme) || "system";
    } catch {
      return "system";
    }
  });
  const [resolved, setResolved] = useState<"light" | "dark">("light");

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const compute = (): "light" | "dark" => {
      if (theme === "dark") return "dark";
      if (theme === "light") return "light";
      return media.matches ? "dark" : "light";
    };
    const apply = () => {
      const next = compute();
      setResolved(next);
      document.documentElement.dataset.theme = next;
      document.documentElement.style.colorScheme = next;
    };
    apply();
    media.addEventListener("change", apply);
    try {
      localStorage.setItem("hragents.theme", theme);
    } catch {
      // ignore
    }
    return () => media.removeEventListener("change", apply);
  }, [theme]);

  useEffect(() => {
    command<string | null>("setting_get", { key: "ui.theme" })
      .then((value) => {
        if (value === "light" || value === "dark" || value === "system") setTheme(value);
      })
      .catch(() => undefined);
  }, []);

  const value = useMemo<ThemeContextValue>(
    () => ({
      theme,
      resolved,
      setTheme: (next: Theme) => {
        setTheme(next);
        command("setting_set", { key: "ui.theme", value: next }).catch(() => undefined);
      },
    }),
    [theme, resolved],
  );
  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
  const value = useContext(ThemeContext);
  if (!value) throw new Error("useTheme must be used inside ThemeProvider");
  return value;
}

export function i18nParity(): { missing: string[] } {
  const missing = Object.entries(STRINGS)
    .filter(([, value]) => !value.en.trim() || !value.id.trim())
    .map(([key]) => key);
  return { missing };
}
