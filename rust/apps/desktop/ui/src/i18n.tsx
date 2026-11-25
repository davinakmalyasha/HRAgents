import { createContext, useContext, useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import { command } from "./api";

export type Language = "en" | "id";
export type Theme = "light" | "dark" | "system";

const STRINGS = {
  en: {
    app_tagline: "Local-only HR cockpit. No cloud, no telemetry.",
    nav_today: "Today",
    nav_hire: "Hire",
    nav_people: "People",
    nav_pay: "Pay",
    nav_attendance: "Attendance",
    nav_documents: "Documents",
    nav_reports: "Reports",
    nav_ask: "Ask",
    nav_settings: "Settings",
    preview_badge: "Browser preview · demo data",
    lock: "Lock",
    sign_out: "Sign out",
    loading: "Loading…",
    empty: "Nothing here yet.",
    retry: "Retry",
    confirm: "Confirm",
    cancel: "Cancel",
    close: "Close",
  },
  id: {
    app_tagline: "Kokpit HR lokal. Tanpa cloud, tanpa telemetri.",
    nav_today: "Hari ini",
    nav_hire: "Rekrut",
    nav_people: "Karyawan",
    nav_pay: "Gaji",
    nav_attendance: "Kehadiran",
    nav_documents: "Dokumen",
    nav_reports: "Laporan",
    nav_ask: "Tanya",
    nav_settings: "Pengaturan",
    preview_badge: "Pratinjau browser · data demo",
    lock: "Kunci",
    sign_out: "Keluar",
    loading: "Memuat…",
    empty: "Belum ada data.",
    retry: "Coba lagi",
    confirm: "Konfirmasi",
    cancel: "Batal",
    close: "Tutup",
  },
} as const;

export type StringKey = keyof (typeof STRINGS)["en"];

type LanguageContextValue = [Language, (language: Language) => void];
type ThemeContextValue = {
  theme: Theme;
  resolved: "light" | "dark";
  setTheme: (theme: Theme) => void;
};

const LanguageContext = createContext<LanguageContextValue | null>(null);
const ThemeContext = createContext<ThemeContextValue | null>(null);

export function LanguageProvider({ children }: { children: ReactNode }) {
  const [language, setLanguage] = useState<Language>(() => {
    try {
      return (localStorage.getItem("hragents.language") as Language) || "en";
    } catch {
      return "en";
    }
  });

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
  return STRINGS[language];
}

export function useT(): (key: StringKey) => string {
  const [language] = useLanguage();
  return useMemo(() => (key: StringKey) => STRINGS[language][key], [language]);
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
  const en = Object.keys(STRINGS.en);
  const id = new Set(Object.keys(STRINGS.id));
  return { missing: en.filter((key) => !id.has(key)) };
}
