import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import * as api from "./api";
import { navigate } from "./router";
import type { Account } from "./types";

interface AuthContextValue {
  me: Account | null;
  loading: boolean;
  login: (email: string, password: string) => Promise<Account>;
  register: (fullName: string, email: string, password: string) => Promise<Account>;
  logout: () => Promise<void>;
  refresh: () => Promise<Account | null>;
  setMe: (account: Account | null) => void;
}

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [me, setMeState] = useState<Account | null>(null);
  const [loading, setLoading] = useState(true);
  const meRef = useRef<Account | null>(null);
  meRef.current = me;

  const setMe = useCallback((account: Account | null) => {
    setMeState(account);
  }, []);

  const refresh = useCallback(async (): Promise<Account | null> => {
    try {
      const account = await api.getMe();
      setMeState(account);
      return account;
    } catch {
      setMeState(null);
      return null;
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    // A 401 from any protected call clears the session chrome; pages that
    // depend on the data show their login prompt via `me === null`.
    api.setUnauthorizedHandler(() => {
      if (!cancelled) setMeState(null);
    });
    void (async () => {
      try {
        const account = await api.getMe();
        if (!cancelled) setMeState(account);
      } catch {
        if (!cancelled) setMeState(null);
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();
    return () => {
      cancelled = true;
      api.setUnauthorizedHandler(null);
    };
  }, []);

  const login = useCallback(async (email: string, password: string) => {
    const account = await api.login(email, password);
    setMeState(account);
    return account;
  }, []);

  const register = useCallback(async (fullName: string, email: string, password: string) => {
    const account = await api.register(fullName, email, password);
    setMeState(account);
    return account;
  }, []);

  const logout = useCallback(async () => {
    try {
      await api.logout();
    } catch {
      // Even if the call fails, drop local state and go home.
    }
    setMeState(null);
    navigate("/");
  }, []);

  const value = useMemo<AuthContextValue>(
    () => ({ me, loading, login, register, logout, refresh, setMe }),
    [me, loading, login, register, logout, refresh, setMe],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) throw new Error("useAuth harus dipakai di dalam AuthProvider");
  return ctx;
}

export function userDisplayName(me: Account | null): string {
  if (!me) return "";
  return me.profile.full_name || me.full_name || me.email;
}
