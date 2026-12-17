import { useEffect, useState } from "react";
import { useAuth } from "../auth";
import { FieldError, SkeletonPanel } from "../components/ui";
import { isPlausibleEmail } from "../format";
import { consumeNext, Link, navigate, type Route } from "../router";

export function LoginPage({ route }: { route: Route }) {
  const { me, loading, login } = useAuth();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [errors, setErrors] = useState<{ email?: string; password?: string }>({});
  const [message, setMessage] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!loading && me) {
      navigate(consumeNext("/dashboard", route.query), true);
    }
  }, [loading, me, route.query]);

  if (loading) return <SkeletonPanel lines={4} />;
  if (me) return null;

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    setMessage(null);
    const nextErrors: { email?: string; password?: string } = {};
    if (!email.trim()) nextErrors.email = "Email wajib diisi.";
    else if (!isPlausibleEmail(email.trim())) nextErrors.email = "Email yang valid wajib diisi.";
    if (!password) nextErrors.password = "Kata sandi wajib diisi.";
    setErrors(nextErrors);
    if (Object.keys(nextErrors).length) return;

    setSubmitting(true);
    try {
      await login(email.trim(), password);
      navigate(consumeNext("/dashboard", route.query));
    } catch (err) {
      setMessage(err instanceof Error ? err.message : "Gagal masuk. Silakan coba lagi.");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="narrow card">
      <h1>Masuk</h1>
      <p className="hint">
        Masuk untuk melihat lamaran Anda, mengedit profil, dan mengerjakan psikotes.
      </p>
      <form onSubmit={handleSubmit} noValidate aria-busy={submitting}>
        <div className="field">
          <label htmlFor="login_email">Email</label>
          <input
            id="login_email"
            name="email"
            type="email"
            autoComplete="email"
            value={email}
            required
            aria-invalid={errors.email ? true : undefined}
            aria-describedby={errors.email ? "login_email-error" : undefined}
            onChange={(e) => {
              setEmail(e.target.value);
              setErrors((prev) => ({ ...prev, email: undefined }));
            }}
          />
          <FieldError id="login_email-error" message={errors.email} />
        </div>
        <div className="field">
          <label htmlFor="login_password">Kata sandi</label>
          <input
            id="login_password"
            name="password"
            type="password"
            autoComplete="current-password"
            value={password}
            required
            aria-invalid={errors.password ? true : undefined}
            aria-describedby={errors.password ? "login_password-error" : undefined}
            onChange={(e) => {
              setPassword(e.target.value);
              setErrors((prev) => ({ ...prev, password: undefined }));
            }}
          />
          <FieldError id="login_password-error" message={errors.password} />
        </div>
        <button type="submit" className="btn big btn-block" disabled={submitting}>
          {submitting ? "Memproses…" : "Masuk"}
        </button>
        {message ? (
          <p className="message error" role="alert" aria-live="polite">
            {message}
          </p>
        ) : null}
      </form>
      <p className="hint">
        Belum punya akun? <Link to="/register">Daftar</Link>
      </p>
    </div>
  );
}

export function RegisterPage({ route }: { route: Route }) {
  const { me, loading, register } = useAuth();
  const [fullName, setFullName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  const [errors, setErrors] = useState<Record<string, string | undefined>>({});
  const [message, setMessage] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!loading && me) {
      navigate(consumeNext("/dashboard", route.query), true);
    }
  }, [loading, me, route.query]);

  if (loading) return <SkeletonPanel lines={5} />;
  if (me) return null;

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    setMessage(null);
    const nextErrors: Record<string, string | undefined> = {};
    if (!fullName.trim()) nextErrors.full_name = "Nama lengkap wajib diisi.";
    if (!email.trim()) nextErrors.email = "Email wajib diisi.";
    else if (!isPlausibleEmail(email.trim())) nextErrors.email = "Email yang valid wajib diisi.";
    if (password.length < 8) nextErrors.password = "Kata sandi minimal 8 karakter.";
    if (confirm !== password) nextErrors.confirm = "Konfirmasi kata sandi tidak cocok.";
    setErrors(nextErrors);
    if (Object.values(nextErrors).some(Boolean)) return;

    setSubmitting(true);
    try {
      await register(fullName.trim(), email.trim(), password);
      navigate(consumeNext("/dashboard", route.query));
    } catch (err) {
      setMessage(err instanceof Error ? err.message : "Gagal mendaftar. Silakan coba lagi.");
    } finally {
      setSubmitting(false);
    }
  };

  const clear = (key: string) => setErrors((prev) => ({ ...prev, [key]: undefined }));

  return (
    <div className="narrow card">
      <h1>Daftar akun pelamar</h1>
      <p className="hint">
        Satu akun untuk melamar, melacak lamaran, mengedit profil, dan mengerjakan psikotes.
        Lamaran yang sudah Anda kirim dengan email yang sama otomatis tertaut ke akun ini.
      </p>
      <form onSubmit={handleSubmit} noValidate aria-busy={submitting}>
        <div className="field">
          <label htmlFor="reg_full_name">Nama lengkap *</label>
          <input
            id="reg_full_name"
            name="full_name"
            type="text"
            autoComplete="name"
            value={fullName}
            required
            aria-invalid={errors.full_name ? true : undefined}
            aria-describedby={errors.full_name ? "reg_full_name-error" : undefined}
            onChange={(e) => {
              setFullName(e.target.value);
              clear("full_name");
            }}
          />
          <FieldError id="reg_full_name-error" message={errors.full_name} />
        </div>
        <div className="field">
          <label htmlFor="reg_email">Email *</label>
          <input
            id="reg_email"
            name="email"
            type="email"
            autoComplete="email"
            value={email}
            required
            aria-invalid={errors.email ? true : undefined}
            aria-describedby={errors.email ? "reg_email-error" : undefined}
            onChange={(e) => {
              setEmail(e.target.value);
              clear("email");
            }}
          />
          <FieldError id="reg_email-error" message={errors.email} />
        </div>
        <div className="field">
          <label htmlFor="reg_password">Kata sandi *</label>
          <input
            id="reg_password"
            name="password"
            type="password"
            autoComplete="new-password"
            value={password}
            required
            aria-describedby="reg_password-error reg_password-hint"
            aria-invalid={errors.password ? true : undefined}
            onChange={(e) => {
              setPassword(e.target.value);
              clear("password");
            }}
          />
          <p className="hint" id="reg_password-hint">Minimal 8 karakter.</p>
          <FieldError id="reg_password-error" message={errors.password} />
        </div>
        <div className="field">
          <label htmlFor="reg_password_confirm">Konfirmasi kata sandi *</label>
          <input
            id="reg_password_confirm"
            name="password_confirm"
            type="password"
            autoComplete="new-password"
            value={confirm}
            required
            aria-invalid={errors.confirm ? true : undefined}
            aria-describedby={errors.confirm ? "reg_password_confirm-error" : undefined}
            onChange={(e) => {
              setConfirm(e.target.value);
              clear("confirm");
            }}
          />
          <FieldError id="reg_password_confirm-error" message={errors.confirm} />
        </div>
        <button type="submit" className="btn big btn-block" disabled={submitting}>
          {submitting ? "Memproses…" : "Daftar"}
        </button>
        {message ? (
          <p className="message error" role="alert" aria-live="polite">
            {message}
          </p>
        ) : null}
      </form>
      <p className="hint">
        Sudah punya akun? <Link to="/login">Masuk</Link>
      </p>
    </div>
  );
}
