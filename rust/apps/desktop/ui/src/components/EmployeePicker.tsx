import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { command } from "../api";
import type { Employee } from "../types";
import { useT } from "../i18n";
import { errorMessage } from "./ui";

/**
 * Search-as-you-type employee picker backed by the server-side
 * `search_employees` command, so big directories never render into a
 * <select>. Selecting a person pins a removable chip; typing a new query
 * searches again.
 */
export function EmployeePicker({
  value,
  onChange,
  placeholder,
  autoFocus = false,
}: {
  value: Employee | null;
  onChange: (employee: Employee | null) => void;
  placeholder?: string;
  autoFocus?: boolean;
}) {
  const t = useT();
  const [text, setText] = useState("");
  const [results, setResults] = useState<Employee[]>([]);
  const [open, setOpen] = useState(false);
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<string | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const timer = useRef<number | null>(null);
  const seq = useRef(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const clearRef = useRef<HTMLButtonElement>(null);
  const listId = useRef(`emp-picker-${Math.random().toString(36).slice(2, 8)}`).current;

  useEffect(() => {
    if (value) {
      setText("");
      setOpen(false);
      clearRef.current?.focus();
    }
  }, [value]);

  // A pending debounce must not fire (or set state) after unmount.
  useEffect(
    () => () => {
      if (timer.current) window.clearTimeout(timer.current);
      seq.current += 1;
    },
    [],
  );

  function onType(next: string) {
    setText(next);
    setOpen(true);
    setSearchError(null);
    setActiveIndex(0);
    if (timer.current) window.clearTimeout(timer.current);
    const query = next.trim();
    const mine = ++seq.current;
    if (query.length < 2) {
      setResults([]);
      setSearching(false);
      return;
    }
    setSearching(true);
    timer.current = window.setTimeout(() => {
      void command<Employee[]>("search_employees", { query, limit: 8 })
        .then((hits) => {
          if (seq.current !== mine) return; // stale response: a newer query won
          setResults(hits);
          setSearching(false);
        })
        .catch((caught) => {
          if (seq.current !== mine) return;
          // Surface failures instead of collapsing them into "no matches".
          setResults([]);
          setSearching(false);
          setSearchError(errorMessage(caught));
        });
    }, 250);
  }

  if (value) {
    return (
      <span className="row" style={{ gap: 6 }}>
        <span className="pill" style={{ padding: "4px 10px" }}>
          {value.full_name} <span className="faint">· {value.employee_no}</span>
        </span>
        <button
          ref={clearRef}
          className="btn ghost sm"
          type="button"
          aria-label={t("people_picker_clear")}
          onClick={() => {
            onChange(null);
            setText("");
            setResults([]);
            window.setTimeout(() => inputRef.current?.focus(), 0);
          }}
        >
          <X size={13} />
        </button>
      </span>
    );
  }

  return (
    <span style={{ position: "relative", display: "inline-block", minWidth: 220, flex: 1 }}>
      <input
        ref={inputRef}
        type="search"
        value={text}
        autoFocus={autoFocus}
        placeholder={placeholder ?? t("people_picker_placeholder")}
        aria-label={placeholder ?? t("people_picker_placeholder")}
        onChange={(event) => onType(event.target.value)}
        onFocus={() => setOpen(true)}
        onBlur={() => window.setTimeout(() => setOpen(false), 150)}
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open && text.trim().length >= 2}
        aria-controls={listId}
        aria-activedescendant={open && results[activeIndex] ? `${listId}-opt-${results[activeIndex].id}` : undefined}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            setActiveIndex((current) => Math.min(current + 1, Math.max(results.length - 1, 0)));
          } else if (event.key === "ArrowUp") {
            event.preventDefault();
            setActiveIndex((current) => Math.max(current - 1, 0));
          } else if (event.key === "Enter" && open && results.length > 0) {
            event.preventDefault();
            onChange(results[activeIndex] ?? results[0]);
          }
          if (event.key === "Escape") {
            event.stopPropagation();
            setOpen(false);
          }
        }}
        style={{ width: "100%" }}
      />
      {open && text.trim().length >= 2 ? (
        <div
          className="card"
          role="listbox"
          id={listId}
          aria-label={placeholder ?? t("people_picker_placeholder")}
          style={{
            position: "absolute",
            top: "calc(100% + 4px)",
            left: 0,
            right: 0,
            zIndex: 30,
            maxHeight: 260,
            overflowY: "auto",
            boxShadow: "var(--shadow)",
          }}
        >
          {searching ? (
            <div className="card-pad small faint">{t("loading")}</div>
          ) : searchError ? (
            <div className="card-pad small" style={{ color: "var(--danger)" }}>{searchError}</div>
          ) : results.length === 0 ? (
            <div className="card-pad small muted">{t("people_picker_none")}</div>
          ) : (
            results.map((employee, index) => (
              <button
                key={employee.id}
                id={`${listId}-opt-${employee.id}`}
                type="button"
                tabIndex={-1}
                role="option"
                aria-selected={index === activeIndex}
                className="list-row"
                style={{ width: "100%", border: 0, background: "transparent", textAlign: "left", cursor: "pointer" }}
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => onChange(employee)}
              >
                <span className="grow">
                  <span className="title" style={{ display: "block" }}>{employee.full_name}</span>
                  <span className="meta" style={{ display: "block" }}>
                    {employee.employee_no} · {employee.job_title ?? ""} · {employee.org_unit ?? ""}
                  </span>
                </span>
              </button>
            ))
          )}
        </div>
      ) : null}
    </span>
  );
}
