import { useEffect, useState } from "react";
import { AuthProvider, useAuth, userDisplayName } from "./auth";
import { ToastProvider, useToast } from "./components/ui";
import { applySwUpdate, canInstall, INSTALL_EVENT, promptInstall, UPDATE_EVENT } from "./pwa";
import { Link, useRoute, type RouteName } from "./router";
import Home from "./pages/Home";
import JobDetail from "./pages/JobDetail";
import { LoginPage, RegisterPage } from "./pages/AuthPages";
import Dashboard from "./pages/Dashboard";
import ProfilePage from "./pages/Profile";
import Applications from "./pages/Applications";
import PsikotesPage from "./pages/Psikotes";

const NAV_ROUTE: Record<RouteName, string> = {
  home: "home",
  job: "home",
  login: "login",
  register: "register",
  dashboard: "dashboard",
  profile: "profile",
  applications: "applications",
  psikotes: "psikotes",
  "not-found": "home",
};

function Header() {
  const { me, loading, logout } = useAuth();
  const route = useRoute();
  const toast = useToast();
  const [showInstall, setShowInstall] = useState(canInstall());

  useEffect(() => {
    const onInstall = () => setShowInstall(canInstall());
    window.addEventListener(INSTALL_EVENT, onInstall);
    return () => window.removeEventListener(INSTALL_EVENT, onInstall);
  }, []);

  const active = NAV_ROUTE[route.name];
  const navLink = (name: string, to: string, label: string) => (
    <Link key={name} to={to} aria-current={active === name ? "page" : undefined}>
      {label}
    </Link>
  );

  const handleInstall = async () => {
    const outcome = await promptInstall();
    setShowInstall(canInstall());
    if (outcome === "accepted") toast.success("Karier dipasang sebagai aplikasi.");
  };

  return (
    <header className="site-header">
      <div className="header-inner">
        <Link className="brand" to="/">
          <span className="brand-mark" aria-hidden="true">K</span>
          <span>
            <strong>Karier di Perusahaan Contoh</strong>
            <small>Portal rekrutmen — lamar, lacak, dan kerjakan psikotes</small>
          </span>
        </Link>
        <nav className="site-nav" aria-label="Navigasi utama">
          {navLink("home", "/", "Lowongan")}
          {showInstall ? (
            <button type="button" className="btn ghost small" onClick={() => void handleInstall()}>
              Pasang aplikasi
            </button>
          ) : null}
          {loading ? (
            <span className="nav-user" aria-hidden="true">…</span>
          ) : me ? (
            <>
              {navLink("dashboard", "/dashboard", "Dashboard")}
              <Link
                className="nav-user"
                to="/profile"
                aria-current={active === "profile" ? "page" : undefined}
                title={me.email}
              >
                {userDisplayName(me)}
              </Link>
              {navLink("applications", "/applications", "Lamaran Saya")}
              {navLink("psikotes", "/psikotes", "Psikotes")}
              <button
                type="button"
                className="btn ghost small"
                onClick={() => void logout()}
              >
                Keluar
              </button>
            </>
          ) : (
            <>
              <Link
                className="btn ghost small"
                to="/login"
                aria-current={active === "login" ? "page" : undefined}
              >
                Masuk
              </Link>
              <Link
                className="btn small"
                to="/register"
                aria-current={active === "register" ? "page" : undefined}
              >
                Daftar
              </Link>
            </>
          )}
        </nav>
      </div>
    </header>
  );
}

function SwUpdateToast() {
  const toast = useToast();
  useEffect(() => {
    const onUpdate = () => {
      toast.show("info", "Versi baru Karier tersedia.", {
        label: "Perbarui",
        onClick: () => applySwUpdate(),
      });
    };
    window.addEventListener(UPDATE_EVENT, onUpdate);
    return () => window.removeEventListener(UPDATE_EVENT, onUpdate);
  }, [toast]);
  return null;
}

function NotFound() {
  return (
    <div className="empty-state card">
      <h1>Halaman tidak ditemukan</h1>
      <p>Alamat ini tidak tersedia. Kembali ke daftar lowongan untuk melanjutkan.</p>
      <Link className="btn" to="/">
        Lihat lowongan
      </Link>
    </div>
  );
}

function Shell() {
  const route = useRoute();
  return (
    <>
      <a className="skip-link" href="#main-content">
        Lewati ke konten utama
      </a>
      <Header />
      <SwUpdateToast />
      <main id="main-content" tabIndex={-1}>
        {route.name === "home" ? <Home /> : null}
        {route.name === "job" ? <JobDetail key={route.params.id} jobId={route.params.id} /> : null}
        {route.name === "login" ? <LoginPage route={route} /> : null}
        {route.name === "register" ? <RegisterPage route={route} /> : null}
        {route.name === "dashboard" ? <Dashboard /> : null}
        {route.name === "profile" ? <ProfilePage /> : null}
        {route.name === "applications" ? <Applications /> : null}
        {route.name === "psikotes" ? <PsikotesPage route={route} /> : null}
        {route.name === "not-found" ? <NotFound /> : null}
      </main>
      <footer className="site-footer">
        <p>
          Karier di Perusahaan Contoh — portal lamaran rekrutmen. Data lamaran Anda hanya digunakan
          untuk proses seleksi posisi yang Anda lamar.
        </p>
        <nav aria-label="Navigasi footer" className="footer-nav">
          <Link to="/">Lowongan</Link>
          <Link to="/dashboard">Dashboard</Link>
          <Link to="/applications">Lamaran Saya</Link>
          <Link to="/psikotes">Psikotes</Link>
        </nav>
      </footer>
    </>
  );
}

export default function App() {
  return (
    <ToastProvider>
      <AuthProvider>
        <Shell />
      </AuthProvider>
    </ToastProvider>
  );
}
