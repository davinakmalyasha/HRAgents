use crate::error::{DomainError, DomainResult};
use crate::ids::{EmployeeId, LoanId};
use crate::money::Money;
use crate::time::{BusinessDate, UtcInstant};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoanStatus {
    Active,
    Closed,
}

impl LoanStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Closed => "closed",
        }
    }
}

/// A staff advance or loan with an outstanding balance. Payroll may only
/// deduct against a recorded loan, and approval posts the repayment so a
/// second run cannot collect the same balance again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct EmployeeLoan {
    pub id: LoanId,
    pub employee_id: EmployeeId,
    pub principal: Money,
    pub monthly_installment: Money,
    pub outstanding: Money,
    pub start_date: BusinessDate,
    pub status: LoanStatus,
    pub note: Option<String>,
    pub created_at: UtcInstant,
    pub updated_at: UtcInstant,
}

impl EmployeeLoan {
    pub fn new(
        employee_id: EmployeeId,
        principal: Money,
        monthly_installment: Money,
        start_date: BusinessDate,
        note: Option<String>,
        now: UtcInstant,
    ) -> DomainResult<Self> {
        if principal.is_negative() || principal.is_zero() {
            return Err(DomainError::validation(
                "E_LOAN_PRINCIPAL",
                "a loan principal must be greater than zero",
            ));
        }
        if monthly_installment.is_negative() || monthly_installment.is_zero() {
            return Err(DomainError::validation(
                "E_LOAN_INSTALLMENT",
                "a loan installment must be greater than zero",
            ));
        }
        if monthly_installment > principal {
            return Err(DomainError::validation(
                "E_LOAN_INSTALLMENT",
                "a loan installment cannot exceed the principal",
            ));
        }
        Ok(Self {
            id: LoanId::new(),
            employee_id,
            principal,
            monthly_installment,
            outstanding: principal,
            start_date,
            status: LoanStatus::Active,
            note: note.filter(|value| !value.trim().is_empty()),
            created_at: now,
            updated_at: now,
        })
    }

    /// Post a repayment. The caller must have validated that the amount is
    /// covered by this loan; this method enforces the balance again.
    pub fn repay(&mut self, amount: Money, now: UtcInstant) -> DomainResult<()> {
        if self.status != LoanStatus::Active {
            return Err(DomainError::conflict(
                "E_LOAN_CLOSED",
                "this loan is already closed",
            ));
        }
        if amount.is_negative() || amount.is_zero() {
            return Err(DomainError::validation(
                "E_LOAN_REPAYMENT",
                "a loan repayment must be greater than zero",
            ));
        }
        if amount > self.outstanding {
            return Err(DomainError::validation(
                "E_LOAN_OVERPAYMENT",
                "the repayment exceeds the outstanding loan balance",
            ));
        }
        self.outstanding = self.outstanding.checked_sub(amount)?;
        if self.outstanding.is_zero() {
            self.status = LoanStatus::Closed;
        }
        self.updated_at = now;
        Ok(())
    }

    /// Reverse a repayment posted by a superseded payroll run. Restoring
    /// a positive outstanding balance reopens the loan: a repayment that
    /// reached zero had closed it, and stranding it Closed with a balance
    /// would block the corrected run from deducting again.
    pub fn reverse_repayment(&mut self, amount: Money, now: UtcInstant) -> DomainResult<bool> {
        if amount.is_negative() || amount.is_zero() {
            return Err(DomainError::validation(
                "E_LOAN_REPAYMENT",
                "a loan repayment reversal must be greater than zero",
            ));
        }
        let was_closed = self.status == LoanStatus::Closed;
        self.outstanding = self.outstanding.checked_add(amount)?;
        let reopened = was_closed && !self.outstanding.is_zero();
        if reopened {
            self.status = LoanStatus::Active;
        }
        self.updated_at = now;
        Ok(reopened)
    }

    pub fn close(&mut self, now: UtcInstant) -> DomainResult<()> {
        if self.status == LoanStatus::Closed {
            return Err(DomainError::conflict(
                "E_LOAN_CLOSED",
                "this loan is already closed",
            ));
        }
        self.status = LoanStatus::Closed;
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversing_a_full_repayment_reopens_the_loan() {
        let now = UtcInstant::now();
        let mut loan = EmployeeLoan::new(
            EmployeeId::new(),
            Money::from_rupiah(500_000).unwrap(),
            Money::from_rupiah(500_000).unwrap(),
            BusinessDate::parse("2026-01-01").unwrap(),
            None,
            now,
        )
        .unwrap();
        loan.repay(Money::from_rupiah(500_000).unwrap(), now)
            .unwrap();
        assert_eq!(loan.status, LoanStatus::Closed);
        let reopened = loan
            .reverse_repayment(Money::from_rupiah(500_000).unwrap(), now)
            .unwrap();
        assert!(reopened);
        assert_eq!(loan.status, LoanStatus::Active);
        assert_eq!(loan.outstanding, Money::from_rupiah(500_000).unwrap());
        // And repayment works again afterwards (corrected run posts once).
        loan.repay(Money::from_rupiah(500_000).unwrap(), now)
            .unwrap();
        assert_eq!(loan.status, LoanStatus::Closed);
    }
}
