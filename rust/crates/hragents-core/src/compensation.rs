use crate::error::{DomainError, DomainResult};
use crate::ids::{CompensationId, EmployeeId};
use crate::money::Money;
use crate::time::{BusinessDate, UtcInstant};
use serde::{Deserialize, Serialize};

/// Effective-dated pay. The employee record keeps identity and statutory
/// attributes; money lives here so a raise never rewrites history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Compensation {
    pub id: CompensationId,
    pub employee_id: EmployeeId,
    pub effective_from: BusinessDate,
    pub base_salary: Money,
    pub fixed_allowances: Money,
    pub variable_allowances: Money,
    pub currency: String,
    pub created_at: UtcInstant,
    pub created_by: String,
}

impl Compensation {
    pub fn new(
        employee_id: EmployeeId,
        effective_from: BusinessDate,
        base_salary: Money,
        fixed_allowances: Money,
        variable_allowances: Money,
        created_by: impl Into<String>,
        now: UtcInstant,
    ) -> DomainResult<Self> {
        let value = Self {
            id: CompensationId::new(),
            employee_id,
            effective_from,
            base_salary,
            fixed_allowances,
            variable_allowances,
            currency: "IDR".into(),
            created_at: now,
            created_by: created_by.into(),
        };
        value.validate()?;
        Ok(value)
    }

    pub fn validate(&self) -> DomainResult<()> {
        for amount in [
            self.base_salary,
            self.fixed_allowances,
            self.variable_allowances,
        ] {
            if amount.is_negative() {
                return Err(DomainError::validation(
                    "E_COMPENSATION_NEGATIVE",
                    "compensation amounts cannot be negative",
                ));
            }
        }
        if self.currency.trim().is_empty() {
            return Err(DomainError::validation(
                "E_COMPENSATION_CURRENCY",
                "currency is required",
            ));
        }
        Ok(())
    }

    pub fn monthly_gross(&self) -> DomainResult<Money> {
        Ok(self
            .base_salary
            .checked_add(self.fixed_allowances)?
            .checked_add(self.variable_allowances)?)
    }
}
