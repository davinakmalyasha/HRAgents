# Accountant pack — statutory review packet + §6u ratification

**Owner:** external accountant (named person; firm + engagement/licence
reference required). **Software gate exists; the human attestation is the only
missing half** (`13-implementation-status.md` §6u, §7 item 1).

## 1. Exact packet contents

The operator exports from the desktop app (**Settings → statutory review
packet**, dialog `StatutoryPacketDialog`: `export_statutory_packet`). One
export writes two sibling files (a `.json` destination is rewritten to
`.xlsx`); the JSON sibling must not already exist — the exporter refuses to
overwrite it, so pick a fresh filename per packet.

| Artifact | Contents (verified in `crates/hragents-ipc/src/lib.rs`, `export_statutory_review_packet`) |
|---|---|
| XLSX `Cover` sheet | Company, Generated (UTC instant), **Packet hash**, demo-warning text, and blank signature fields: Reviewer name / Firm / Reference / Reviewed on / Signature |
| XLSX one sheet per rate table (`Table NN <kind>`, ≤31 chars) | Kind, Effective from/to, **Content hash**, Verified, Verified by, Source note, Accountant review (name or `pending`), Review reference; then entry rows: `key, employee_share_bp, employer_share_bp, wage_cap, flat_amount, multiplier_bp, lower_bound, upper_bound, hours_per_month, note` |
| JSON sibling | `format: "hragents.statutory-review-packet.v1"`, `company`, `generated_at`, `demo_warning`, empty `signature_block` (`reviewer_name/firm/reference/reviewed_on/signature`), `tables[]` each `{table, content_hash, review}`, `reviews[]` (all recorded reviews), and `packet_hash` = canonical-JSON SHA-256 over the payload before the hash is inserted |

Hash fields to check before signing: per-table `content_hash` (each sheet +
each JSON `tables[]` entry) and the top-level `packet_hash` (Cover sheet).
If any rate-table content changes after export, its `content_hash` changes
and prior reviews for that content no longer count — re-export, re-review.

Review subjects the software tracks (`ReviewSubjectKind` →
`ReviewScope`, enforced server-side — a mismatched scope is rejected
`E_REVIEW_SCOPE`):

| subject_kind | scope | What it covers |
|---|---|---|
| `rate_table` (per table id) | `rate_table` | TER/PPh 21, BPJS, minimum-wage and other operator-maintained rate tables in the packet |
| `policy` (per THR policy id) | `thr_policy` | THR policy |
| `payroll_run` (per run id) | `final_settlement` | Final-settlement runs |
| `annual_report` (report hash) | `annual_pph21` | Annual PPh 21 / 1721-A1 report |

## 2. §6u delta-semantics ratification checklist

Adjustment runs landed in §6u as **deltas — corrected minus approved
baseline**. The semantics below are implemented; ratifying (or amending) them
is the accountant's act at pilot (`13-implementation-status.md` §6u, §7 item 3).
Tick each line: **Accept / Amend (note) / Reject (note)**.

- [ ] **Recompute-subtract.** The corrected Monthly line is recomputed in
  full, then the approved Monthly line is subtracted component-wise.
  BPJS/TER deltas are differences of recomputed totals — never rates applied
  to a delta amount. Loans excluded (next item).
- [ ] **In-month TER delta.** The TER (monthly PPh 21) delta is withheld
  in the same month as the correction (not deferred to annual settlement).
- [ ] **Clawbacks allowed.** Negative-net clawback lines are permitted and
  reconcile via delta invariants; payslips label the delta and name the
  baseline run + combined net; XLSX packets carry the baseline run id and
  "delta only" scope.
- [ ] **Approved-Monthly baseline.** Baseline must be an **Approved Monthly**
  run. Missing baseline refuses compute (`E_ADJUSTMENT_NO_BASELINE`, listed
  in preview as `missing_baseline`); a baseline that is no longer the
  approved Monthly refuses approval (`E_ADJUSTMENT_BASELINE_NOT_APPROVED`);
  superseding a referenced baseline is refused (`E_BASELINE_IN_USE`).
  One Adjustment lineage per employee per month; each approved Adjustment
  coexists with its Monthly root and with chained adjustments (§6aa).
- [ ] **Loans excluded.** Loan repayments are zeroed on both sides of an
  Adjustment (a delta repayment would need negative ledger postings).
  Preview rejects loan repayments inside Adjustment runs; approval refuses
  Adjustment runs carrying stored loan repayments.
- [ ] **Chained adjustments (Adj₂ on Adj₁).** Shipped in §6aa
  (`13-implementation-status.md`): the effective baseline is the approved
  Monthly line plus every approved chained delta summed component-wise
  (`effective_baseline_line`, checked arithmetic, loans excluded both
  sides); Adj₂ prices corrected-minus-effective and stamps its immediate
  predecessor as `baseline_run_id`; the chain is validated at compute and
  sign-off (Monthly root, Approved links, same period, no cycles, employee
  present in every link; schema v31 allows one approved Adjustment per
  `(period, baseline_run_id)`). Checks to ratify: Monthly + Adj₁ + Adj₂
  equals the latest corrected full monthly line (and a loan-collecting
  Monthly baseline still reconciles); competing approvals onto the same
  predecessor and superseding a live baseline are refused. Ratify the
  cumulative reading, or record "do not rely on chained adjustments".
- [ ] **1721-A1 Final component.** Annual PPh 21 (1721-A1) includes Final
  runs' **regular-wage component**; severance/leave payout components stay
  excluded (§6z). Adjustment lines are included in the annual total
  (Monthly + delta = corrected year); severance/leave stay Final-only.
- [ ] **`ptkp_status_missing` block.** An employee with no PTKP status is a
  **blocking anomaly** — TER category and PTKP exemption can no longer
  diverge / fail open to TER category A (§6z, `crates/hragents-core/src/payroll.rs`).
- [ ] **Annual export gate.** Annual export requires a current-hash review
  bound to the annual report (§6u follow-ups; `annual_report` subject above).

## 3. Attestation statement template

Copy, complete, sign. One statement may cover multiple subjects if every
`content_hash` is listed; otherwise one per subject.

```text
STATUTORY REVIEW ATTESTATION — HRAgents
Packet file (XLSX): ____________  Packet hash (SHA-256): ____________
Packet JSON sibling: ____________  Its packet_hash matches: [ ]
Company: ____________  Exported by (operator): ____________  Date: ____________

Subjects reviewed (one line each: kind / id / content_hash / scope):
1. rate_table / ____________ / ____________ / rate_table
2. policy     / ____________ / ____________ / thr_policy
3. payroll_run/ ____________ / ____________ / final_settlement
4. annual_report / ____________ / ____________ / annual_pph21

§6u checklist (§2 of accountant-pack.md): every item Accept except:
____________ (amendations/rejections, or "none")

Statement: I have reviewed the rate-table content, effective dates,
formulas and tax policy in this packet, and the §6u delta semantics above,
as they apply to the operator's statutory tables and runs. Figures in demo
data are not legal advice; this attestation covers the packet identified by
the hashes above, and only those hashes.

Reviewer name (print): ____________________  Firm: ____________________
Engagement/licence reference: ____________________
Signature: ____________________  Reviewed on (date): ____________
```

Note: the reference must be ≥3 chars and the name ≥2 chars or the in-app
recorder rejects it (`E_REVIEWER_NAME` / `E_REVIEWER_REFERENCE`); the review
date cannot be in the future (`E_REVIEW_DATE`).

## 4. What acceptance looks like in-app

1. A **checker-lane** operator (HrOperator/HrAdmin/PayrollApprover — the
   preparer seat cannot self-record) opens the `Record accountant review`
   dialog (`StatutoryReview.tsx` `RecordReviewModal`; reauth password
   required), enters reviewer name / firm / reference / reviewed-on / note
   exactly as signed, and submits (`record_statutory_review`).
2. The server recomputes the subject's current `content_hash` itself — the
   review binds to current content, not to a typed hash — saves a
   `statutory_reviews` row, and audits `statutory.review_recorded` with
   `{content_hash, reviewer, reference, scope, reviewed_on, attestation: true}`.
3. Readiness surfaces clear: Settings rate tables show reviewer + date,
   Pay readiness and annual-tax queries invalidate (`payroll-readiness`,
   `annual-tax`), and compute/sign-off/export unblock for that hash.
4. Acceptance evidence to file: this signed statement + packet XLSX/JSON +
   a screenshot/export of the readiness panel showing the reviewer name.
   Test fixtures labelled "not a real attestation" in the test suite are
   deliberately not production evidence.
