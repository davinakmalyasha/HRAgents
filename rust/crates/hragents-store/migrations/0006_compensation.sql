-- One effective-dated compensation row per employee and start date.
CREATE UNIQUE INDEX IF NOT EXISTS compensation_employee_effective_idx
    ON compensation(employee_id, effective_from);
