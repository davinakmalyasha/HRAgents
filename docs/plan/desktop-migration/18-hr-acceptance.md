# 18 — HR acceptance walkthrough

**Status:** host packaged E2E pass · **Date:** 2026-11-29 · **Build:** clean-Windows CI binary

This is the "act as the HR operator" pass: a fresh install, realistic Indonesian
company data, and a complete day of work through the packaged WebView2 app — not
the browser mock. The test is `rust/apps/desktop/ui/e2e/packaged.spec.ts`.

## Scenario

Company: **Nusantara Kopi Sejahtera**, a 3-person SME. Operator: **Rina
Pratiwi**, the sole HR generalist. Password and recovery key are test values;
no real personal data is used.

| Step | What Rina does | What the app must prove |
|---|---|---|
| Setup | Company, operator, password, recovery key | First-run wizard, encrypted DB, recovery gate |
| Check for updates | Opens Settings → Updates and checks | Signed channel is wired; no release means "up to date", not an alarm |
| Hire | Creates "Finance & Operations Associate", imports Ayu Lestari, extracts evidence, scores, advances to offer | Deterministic score with quotes; no auto-decision; named offer approval |
| Offer | Drafts Rp8.5m offer, approves with password, marks sent, generates letter, records typed acceptance, creates employee | Offer gate, letter hash, local attestation, employee + compensation + onboarding |
| Team | Adds Budi (senior barista, K/1) and Citra (intern, probation); sets PTKP, JKK, bank, compensation, contracts | Employee records, effective-dated pay, contract history |
| Onboarding | Starts Citra's plan, completes a step | Checklist persists and advances |
| Leave | Creates "Cuti tahunan", sets 12-day entitlement, records 1 day, approves | Balance math, HR decision, audit trail |
| Attendance | Creates "Pagi" shift, records an 08:05–18:15 check-in | Shift, check-in, monthly summary, overtime evidence |
| Statutory gate | Loads demo shapes, verifies the seven required tables against a source, records seven clearly labelled fixture reviews | Signature gate: compute refused until all seven are current; packet export |
| Payroll | Reviews company payroll, computes 3 employees, signs off with password, exports XLSX, opens a payslip | Company preview, anomaly gate, immutable signed run, integer-sen totals, read-only payslip |
| Reports | Checks headcount, payroll cost, hiring funnel | Reports read the real run and roster |
| Ask HR | Writes a cuti policy and asks "Berapa hari cuti tahunan?" | Local citation answer, no network |
| Safety | Creates an encrypted backup, verifies the audit chain, seeds retention policies | Backup set, SHA-256 chain verification, retention defaults |
| Language | Switches to Bahasa and back | 1,340-key catalog and full-shell switch |
| Lock | Locks and unlocks | Database closes while locked; unlock restores the same session |

## Result

**Pass.** The packaged test completed in ~39 seconds on this host against the
clean-Windows CI binary, with a fresh encrypted data directory. It was then
re-run against the **installed signed `0.1.6` release** with a second fresh data
directory and passed again in ~49 seconds, including the live update-card path.

Concrete numbers observed:

- Ayu's signed monthly run: gross Rp8,500,000; BPJS Kesehatan Rp85,000; JHT
  Rp170,000; JP Rp85,000; PPh 21 Rp85,000; take-home **Rp8,075,000**.
- Budi: gross Rp5,600,000; take-home **Rp5,334,000**.
- Citra: gross Rp3,000,000; take-home **Rp2,865,000**.
- The run total was Rp17,100,000 gross / Rp16,274,000 net in the tested build.
- The seven required reviews were recorded as `E2E Fixture Reviewer (not
  production)`; the app correctly blocks production use until a real named
  accountant supplies the attestation.

## Paper cut found and fixed

The "Review & run" button in the 330 px left column of **Pay** overflowed under
the right-hand card, so a real click could land on the empty state instead of
the button. `card-head` now wraps its children, and the packaged E2E clicks the
button normally. This is exactly the kind of defect the role-play pass is meant
to find; the earlier service-level tests could not see it.

## What this does not prove

- No real accountant or native-speaker Bahasa reviewer has signed. The test
  fixture is deliberately labelled and must not be shipped as an attestation.
- The clean-runner job proves packaging/launch; this host run proves the full
  CDP journey, including a rerun against the installed signed release.
  A second interactive clean VM was explicitly waived by the operator
  (2026-11-30) — no VM is available and the clean-CI + host evidence is
  accepted for single-company use.
- The updater checks the real GitHub channel, but a live download-and-install
  cross-version drill is recorded separately in `17-updates.md` when the first
  signed release exists.
