import { useCallback, useState } from "react";

/**
 * useState persisted in sessionStorage so filters/selection survive
 * surface switches within one app run (surfaces unmount on navigation)
 * but clear on quit — search terms for people/candidates never outlive
 * the session on disk.
 */
export function usePersistedState<T>(
  key: string,
  initial: T,
): [T, (next: T | ((prev: T) => T)) => void] {
  const storageKey = `hragents:${key}`;
  const [value, setValue] = useState<T>(() => {
    try {
      const raw = sessionStorage.getItem(storageKey);
      return raw === null ? initial : (JSON.parse(raw) as T);
    } catch {
      return initial;
    }
  });

  const set = useCallback(
    (next: T | ((prev: T) => T)) => {
      setValue((prev) => {
        const resolved = typeof next === "function" ? (next as (p: T) => T)(prev) : next;
        try {
          sessionStorage.setItem(storageKey, JSON.stringify(resolved));
        } catch {
          // Storage full/blocked: keep the in-memory value only.
        }
        return resolved;
      });
    },
    [storageKey],
  );

  return [value, set];
}
