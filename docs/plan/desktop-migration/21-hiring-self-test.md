# 21 — Hiring self-test: run the whole picture flow yourself

**Status:** active · **Date:** 2026-12-17 · **Companion:** [`18-hr-acceptance.md`](18-hr-acceptance.md)

This is the manual walkthrough for testing hiring end-to-end on your own
machine, with the built-in test career website and its 20 seeded candidates.
Everything is synthetic data (`@example.com`, invented names). No real
candidate data, no network calls to real providers.

> **Production path vs this walkthrough's fixture.** The production
> candidate-facing intake is the repo-root one-folder connect kit,
> `career-web/` (PostgreSQL/Supabase migrations + company config done and
> verified on real PostgreSQL 18; Rust axum server + React frontend in the
> current milestone — see the connect-kit README on GitHub:
> <https://github.com/davinakmalyasha/HRAgents/blob/main/career-web/README.md>
> and the [docs roadmap](../../index.md#roadmap)). The steps below keep using
> `tools/career-web/`, now a **legacy Node test harness** (`eval.mjs` fixture +
> live-export generator), so the self-test stays reproducible offline. Where a
> step says "the test career website", read it as that harness fixture — not
> as the production server.

## 0. Start the pieces

```bash
# Terminal 1 — the app (dev build you already have, or your packaged build)
# Terminal 2 — the legacy Node test harness (fixture, not production):
cd tools/career-web
npm run seed     # deterministic: 2 jobs, CV-01..CV-20, 20 applications
npm run start    # http://127.0.0.1:18741/
```

Optional sanity check of the harness itself: `npm run eval` should print
`EVAL PASS`.

## 1. First run in the app

1. Create the installation (company name, your name, username, password).
   Print/store the recovery key — the app will not let you continue without
   confirming you stored it.
2. **Recommended for a realistic test:** add a second operator (Settings →
   operators) and act as that second person for approvals. With only one
   operator, approvals are allowed but flagged; with two, maker–checker
   separation is enforced (the person who created a requisition/offer cannot
   approve it).

## 2. Create a job the gated way (FPPK → approval → Open)

1. Hire → **New job**. Fill the FPPK requisition form (position, unit,
   headcount/openings, and the FAD absolute criteria: minimum major(s),
   minimum GPA, minimum accreditation, minimum experience).
2. Submit — the job is created as **Draft** with a pending requisition
   approval. It is *not* open yet, and no candidates can be attached.
3. Open the approval (Today inbox / approvals) and approve it as the checker
   (password confirmation; your name lands in the audit trail).
   The job becomes **Open**. Only now can applications be imported for it.

Try the negative case: import a candidate against the job *before* approval
(the picker/import will refuse or the job will not be listed as Open).

## 3. Get candidates through the test career website (legacy Node harness fixture)

The page flow below is the harness fixture behaviour (home = landing + job
listing, form only behind **Lamar** on the job detail, login-gated psikotes,
guest applications auto-linking to a same-email account). In the production
`career-web/` folder the same candidate journey is served by the Rust server
and React frontend in the current milestone; the export contract the desktop
imports (`hragents-web-applications/1`) is unchanged.

1. In the browser on `http://127.0.0.1:18741/`: the home page is only a
   landing + job listing — there is **no form on the home page**. Click a
   seed job to open its detail page (`/jobs/<id>`), then click **Lamar**;
   only now does the application form appear. Upload a seeded CV
   (`tools/career-web/seed/cvs/`, `.txt` or `.pdf`) and use "Isi formulir
   dari CV ini" to auto-fill, then review the fields before submitting —
   or just apply manually with invented data. Consent must be ticked —
   try submitting once without it to see the refusal (400). Applying
   works without an account; if you are signed in, the form pre-fills
   from your candidate profile (also try it from **Dashboard →
   profile** — completeness % is shown there). An expired job (`expires_on`
   in the past) is refused server-side at submit (400).
2. The **simulated psikotes** (DISC forced-choice + number series;
   aptitude ≥ 6000 bp passes) is **login-gated per application**: after
   applying, register/log in with the same email as the application
   (guest applications with that email auto-link to the account), then
   take the test from the success prompt, **Dashboard** ("Kerjakan
   Psikotes"), or Lamaran Saya. Without login the submit is refused
   (401). Complete it for at least one candidate. (Dashboard and
   profile pages likewise require login.)
3. Export the applications (`/api/export`, or the download button) — a
   `hragents-web-applications/1` JSON file.
4. In the app: Hire → import (web export). Each candidate lands at stage
   **Imported** with consent recorded, CV stored encrypted, and psikotes
   (when present) attached.

Expected seed physics (if you import the seeded export file
`seed/seed-applications.json` instead): FAD passes 13 / fails 7
(WEB-0001/2/13/14/20 pass everything; WEB-0003 passes exactly at the GPA,
experience, and accreditation boundaries and psikotes exactly at 6000),
psikotes present for 12 (8 pass, 4 fail: WEB-0006, WEB-0008, WEB-0015,
WEB-0019), missing for 8, DCK incomplete for 3 (WEB-0009 no phone, WEB-0010
no address, WEB-0011 no GPA).

## 4. Screening → Review (FAD + DCK, deterministic reports)

1. Advance an application **Imported → Screening** (one stage at a time —
   the app refuses skips). Run extraction/scoring from the stored CV.
2. Open the candidate case file and read the **FAD report**: each absolute
   criterion (major contains-match, GPA, accreditation rank, experience)
   shows pass/fail computed by deterministic code, with the candidate's
   actual values. If data is missing you will see "Data incomplete" —
   deliberately distinct from "Not eligible".
3. Check the **DCK completeness** (phone, address, GPA present).
   WEB-0009/10/11 show exactly which field is missing.
4. Try **Download full candidate folder** on the candidate detail: a
   `.zip` with `candidate.json`, the candidate's documents (incl. CV),
   `fad-report.json`/`dck-report.json`, `assessments.json`,
   `evaluation.json` (when present), and `manifest.json` with per-file
   SHA-256 hashes. It is evidence export only — nothing is recomputed.
   Submitted career-web CVs are also kept by the harness under
   `data/cvs/<external_id>-cv.txt` and downloadable by the owning
   candidate account.
5. Advance **Screening → Review** for a passing candidate. For a failing
   one, try rejecting: without a reason of ≥10 characters and your named
   sign-off the app refuses — that is the no-auto-rejection rule. FAD
   failure alone never rejects; a named human confirms with a reason.

## 5. Psikotes gate (pending ≠ failed)

1. On a candidate whose psikotes is missing, open the final-review path
   later and notice the block reason says `psikotes_pending`; on WEB-0008
   (FAD pass, psikotes 4000) it says `psikotes_failed`. Both block; the
   labels differ so you can tell "no data yet" from "failed the standard".
2. Record or override: HR can record a psikotes manually, and can override
   a failed standard only with reauth + reason (audited).

## 6. DAA — hiring-user approval before any interview

1. In the candidate panel, request the **DAA** (user-interview approval).
2. Try scheduling an interview session before the DAA is approved — refused.
3. Approve the DAA (checker, password). Now scheduling works.

## 7. Interview → Offer stage

1. Create an interview session (date/time, interviewer, mode) and run the
   AI-assisted interview: the model extracts/transcribes evidence, the
   human rates dimensions 1–5, deterministic code aggregates the
   recommendation band. The model never decides.
2. Advance **Review → Interview** (already at Interview if you scheduled
   from there), complete the scorecard, then advance to **Offer**.

## 8. Final review (D4E) — the offer gate

1. Record the final review checklist (documents verified, evaluation
   reviewed, user approved). It *fails closed* while the latest psikotes
   is failed-or-pending (see §5) — for WEB-0008 it will block until you
   either record a passing psikotes or apply the audited override.
2. Only with a passing final review can you draft the offer.

## 9. Offer: draft → approve → letter → send → sign (order matters)

1. Draft the offer (salary, start date).
2. **Approve** it (checker + password).
3. **Generate letter** — while it is still Approved. (After sending, the
   button disappears by design: the letter you hash at signing must be the
   letter that was approved.)
4. **Mark sent**.
5. **Sign & accept** — type the candidate's full legal name exactly as
   recorded and tick the read-and-accept box. The app hashes the stored
   letter and audits the attestation. Note: this is an audit-grade local
   attestation, explicitly not a qualified e-signature.
6. Signing decrements the job's remaining openings; at zero the job
   auto-closes. (Test: set openings = 1 on the FPPK and watch the job close.)

## 10. Onboard → employee

1. **Create employee record** from the accepted offer. Verify in People that
   the employee exists with compensation/contract from the offer terms, and
   that repeating the click does not create a duplicate (idempotent).

## 11. Negative tests worth 2 minutes each

- Advance a stage by two steps → refused (`E_STAGE_ORDER`).
- Reject without a ≥10-character reason → refused.
- Import against a Draft (unapproved) job → refused.
- Generate the letter after marking sent → button gone / refused.
- Withdraw a candidate (candidate panel → Withdraw): afterwards the agent
  can no longer read their data, and they cannot be advanced or offered.
- Ask HR (chat) "apa syarat FAD kandidat ini?" for a consent-withdrawn
  candidate → the tools return nothing about them.

## 12. What "done" looks like

One candidate travels Imported → Screening → Review → Interview → Offer →
Hired with every gate leaving a named-human audit entry; FAD/DCK/psikotes
expected values match the seed table in §3; the offer letter PDF downloads
and its hash matches the signing audit entry; People shows the new employee.
The automated equivalent of this walkthrough is
`rust/apps/desktop/ui/e2e/packaged.spec.ts` (real app binary, CDP-driven).
