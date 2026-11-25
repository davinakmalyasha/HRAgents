# 07 — UI/UX: the cockpit as built

**Status:** current build · **Default:** 1280×860 · **Minimum:** 1024×700

This page describes the UI that exists in `rust/apps/desktop/ui`. The target
interaction model (command palette, URL routes, full i18n, dark theme,
Storybook/axe CI) is not built and lives in the backlog, not here.

## 1. Principles the current UI follows

- Person-first: names and roles lead; IDs are shortened where shown.
- One primary action per card or screen.
- Status is always icon + label, never colour alone.
- Design tokens live in `ui/src/theme.css`; the pre-React shell in
  `ui/index.html` duplicates a few hex values and is the known exception.
- Empty states offer an action; destructive actions use a modal.
- Keyboard: `Ctrl/Cmd+K` or `/` focuses search, `?` opens shortcuts,
  `Ctrl/Cmd+Shift+L` locks, `g` then `t/h/p/y/e/r/a/s` navigates.
- Reduced motion is respected in CSS; skip link and visible focus rings exist.

## 2. Information architecture

Eight flat surfaces switched in local state. There is no router and no URL.

| Surface | What it contains |
|---|---|
| **Today** | KPI strip (headcount, decisions, onboarding, payroll), decisions, onboarding in progress, morning briefing, reminders/outbox, audit receipts, leave snapshot, expiring documents |
| **Hire** | Job pills, candidate list with compare checkboxes, case file with score/evidence/interview kit, rubric editor, schedule, offer, messages, feedback, document vault |
| **People** | Directory, create employee, profile tabs: Overview, Onboarding, Leave, Growth, Offboarding, Documents |
| **Pay** | New run form, run list, run detail with anomalies, payslip modal, sign-off, XLSX export, rate-table status, readiness explainer |
| **Attendance** | Record check-in (employee, date, in/out), monthly summary |
| **Reports** | Headcount, hiring funnel, leave recap, payroll cost, ranked shortlist, org tree |
| **Ask** | Cited policy chat, suggestions, policy library import/delete |
| **Settings** | Company facts, operators, audit chain verify/export, backup set, statutory tables, security posture, recovery key modal, updates notice, session facts, compliance section |

Login, recovery, and lock are full-window states, not surfaces.

## 3. State and interaction rules

- TanStack Query owns server state; `staleTime` is 10 seconds and window-focus
  refetch is off.
- A successful mutation invalidates the queries it actually changes; some
  secondary caches (document health, company report, search) are not yet
  invalidated.
- Modals trap focus, restore it on close, support Escape, and render an
  `aria-labelledby` title. Dirty-form protection is not built.
- Destructive actions (reject, erase, rotate, disable) use a modal; several
  compliance actions are still one click and need confirmation/reasons.
- The browser preview (`npm run dev`) uses the same command names through a
  mock in `api.ts`. It is a review surface, not a second backend.

## 4. Known UI gaps

- Loading and error states are often rendered as empty states; only Today has a
  skeleton + retry.
- Search hits now open the employee/candidate record and document owner, but a
  job hit still lands on the surface.
- Today’s Review buttons land on the owning surface, not always the exact row.
- PDF previews render in a sandboxed `blob:` iframe; very large PDFs still base64
  the whole file over IPC.
- Payroll has both a single-line form and a company run from effective-dated
  compensation; there is no inline grid for per-line corrections.
- Employee edit, contracts, compensation, leave types, shifts, and rate tables
  are reachable; the rate-table editor is an advanced JSON editor.
- The recovery key can be copied/downloaded, but there is no print stylesheet.
- No i18n, no dark theme, no virtualization for 1,000-row tables.
- The 1024×700 rail hides lock/sign-out labels without `aria-label`s on those
  buttons.

## 5. Definition of “polished” for this edition

A screen is done when it answers, without a click:

1. Whose record is this? Name, role, company, job.
2. What state is it in? Status, age, owner, deadline.
3. What can I do next? One primary action plus safe secondary actions.
4. Who decided last, and why? A visible audit receipt.

A journey is done only when it passes on a packaged build with a real encrypted
database, a real lock/unlock cycle, and an audit chain that verifies after
restart.
