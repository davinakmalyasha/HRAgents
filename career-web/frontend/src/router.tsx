import { useEffect, useState, type AnchorHTMLAttributes, type MouseEvent } from "react";

// Tiny hand-rolled history router (~70 lines). The desktop UI has no router
// dependency (no react-router in rust/apps/desktop/ui/package.json), so this
// app adds none either: one route table, pushState navigation, popstate sync.
export type RouteName =
  | "home"
  | "job"
  | "login"
  | "register"
  | "dashboard"
  | "profile"
  | "applications"
  | "psikotes"
  | "not-found";

export interface Route {
  name: RouteName;
  path: string;
  params: Record<string, string>;
  query: URLSearchParams;
}

export function parseRoute(pathname: string): Route {
  const path = pathname.length > 1 && pathname.endsWith("/") ? pathname.slice(0, -1) : pathname;
  const query = new URLSearchParams(window.location.search);
  const make = (name: RouteName, params: Record<string, string> = {}): Route => ({
    name,
    path: pathname,
    params,
    query,
  });
  if (path === "/" || path === "/index.html") return make("home");
  if (path.startsWith("/jobs/")) {
    const id = decodeURIComponent(path.slice("/jobs/".length));
    if (id) return make("job", { id });
  }
  if (path === "/login") return make("login");
  if (path === "/register") return make("register");
  if (path === "/dashboard") return make("dashboard");
  if (path === "/profile") return make("profile");
  // Brief path + legacy alias both resolve to the same page.
  if (path === "/applications" || path === "/my-applications") return make("applications");
  if (path === "/psikotes" || path === "/psychotest") return make("psikotes");
  return make("not-found");
}

export function currentRoute(): Route {
  return parseRoute(window.location.pathname);
}

export function navigate(to: string, replace = false): void {
  if (replace) window.history.replaceState({}, "", to);
  else window.history.pushState({}, "", to);
  window.dispatchEvent(new PopStateEvent("popstate"));
  if (!replace) window.scrollTo({ top: 0 });
}

export function useRoute(): Route {
  const [route, setRoute] = useState<Route>(() => currentRoute());
  useEffect(() => {
    const onPop = () => setRoute(currentRoute());
    window.addEventListener("popstate", onPop);
    return () => window.removeEventListener("popstate", onPop);
  }, []);
  return route;
}

type LinkProps = AnchorHTMLAttributes<HTMLAnchorElement> & { to: string };

export function Link({ to, onClick, children, ...rest }: LinkProps) {
  const handleClick = (event: MouseEvent<HTMLAnchorElement>) => {
    onClick?.(event);
    if (event.defaultPrevented) return;
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    navigate(to);
  };
  return (
    <a href={to} onClick={handleClick} {...rest}>
      {children}
    </a>
  );
}

// Safe post-login redirect: honour ?next= only for same-origin absolute
// paths, then the legacy sessionStorage slot, then the fallback.
export function consumeNext(fallback: string, query: URLSearchParams): string {
  const fromQuery = query.get("next");
  let candidate: string | null = fromQuery;
  if (!candidate) {
    try {
      candidate = window.sessionStorage.getItem("cw_next");
      window.sessionStorage.removeItem("cw_next");
    } catch {
      candidate = null;
    }
  }
  return candidate && candidate.startsWith("/") && !candidate.startsWith("//")
    ? candidate
    : fallback;
}

export function storeNext(next: string): void {
  try {
    window.sessionStorage.setItem("cw_next", next);
  } catch {
    // sessionStorage unavailable; the ?next= link still carries the target.
  }
}
