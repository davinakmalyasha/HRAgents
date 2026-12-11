import type { Role } from "./types";

/**
 * Role capability mirrors of the backend gates (hragents-core `Role` +
 * ipc `require_role` call sites). The UI disables/hides controls the
 * signed-in seat could never complete; the backend remains the actual
 * enforcement — these helpers only prevent dead-end interactions.
 */

/** Any write at all (read-only auditors mutate nothing). */
export function canMutate(role: Role | null | undefined): boolean {
  return role != null && role !== "read_only_auditor";
}

export function isReadOnlyAuditor(role: Role | null | undefined): boolean {
  return role === "read_only_auditor";
}

/** Payroll preparation lane: compute runs, set compensation. */
export function canComputePayroll(role: Role | null | undefined): boolean {
  return role === "hr_operator" || role === "hr_admin" || role === "payroll_preparer";
}

/** Checker lane: sign off payroll, verify rate tables, resolve anomalies, set THR policy. */
export function canApprovePayroll(role: Role | null | undefined): boolean {
  return role === "hr_operator" || role === "hr_admin" || role === "payroll_approver";
}

/** Rate-table verification is the same checker lane as sign-off. */
export const canVerifyRates = canApprovePayroll;

/** Operator administration / company settings lane. */
export function canAdmin(role: Role | null | undefined): boolean {
  return role === "hr_operator" || role === "hr_admin";
}
