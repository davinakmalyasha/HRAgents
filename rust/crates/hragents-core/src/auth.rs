use crate::Role;
use crate::audit::AuditActor;
use crate::error::{DomainError, DomainResult};
use crate::ids::{OperatorId, SessionId};
use crate::password::{PasswordError, verify_password};
use crate::time::UtcInstant;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operator {
    pub id: OperatorId,
    pub username: String,
    pub display_name: String,
    pub password_hash: String,
    pub role: Role,
    pub active: bool,
    pub created_at: UtcInstant,
}

impl Operator {
    pub fn new(
        username: impl Into<String>,
        display_name: impl Into<String>,
        password_hash: impl Into<String>,
        created_at: UtcInstant,
    ) -> Self {
        Self {
            id: OperatorId::new(),
            username: username.into(),
            display_name: display_name.into(),
            password_hash: password_hash.into(),
            role: Role::HrOperator,
            active: true,
            created_at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPolicy {
    /// Idle timeout, in seconds. `0` (the default) disables the idle lock:
    /// the session stays valid until the absolute timeout, manual lock, or
    /// sign-out. Kept as a field for backwards-compatible deserialization.
    pub idle_timeout_seconds: i64,
    /// Hard session cap, in seconds. Default 12 hours.
    pub absolute_timeout_seconds: i64,
    /// How long a re-auth remains fresh for payroll sign-off, erasure, and
    /// rejection overrides. Default 5 minutes.
    pub reauth_window_seconds: i64,
    /// Failed attempts before the first lockout.
    pub max_failed_attempts: u32,
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            // No automatic idle lock in core policy (the desktop shell
            // enforces idle lock separately): the operator stays signed in
            // until they lock, sign out, or the 12-hour cap is reached.
            idle_timeout_seconds: 0,
            absolute_timeout_seconds: 12 * 60 * 60,
            reauth_window_seconds: 5 * 60,
            max_failed_attempts: 5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub operator_id: OperatorId,
    pub operator_name: String,
    pub role: Role,
    pub started_at: UtcInstant,
    pub last_activity_at: UtcInstant,
    pub last_reauth_at: Option<UtcInstant>,
    pub locked: bool,
}

impl Session {
    pub fn actor(&self) -> AuditActor {
        AuditActor::human_with_role(
            self.operator_id,
            self.operator_name.clone(),
            self.role.as_str(),
        )
    }

    pub fn is_active(&self, now: UtcInstant, policy: SessionPolicy) -> bool {
        if self.locked {
            return false;
        }
        if now.seconds_since(self.started_at) >= policy.absolute_timeout_seconds {
            return false;
        }
        // An idle timeout of 0 (the default) disables the idle lock entirely.
        if policy.idle_timeout_seconds > 0
            && now.seconds_since(self.last_activity_at) >= policy.idle_timeout_seconds
        {
            return false;
        }
        true
    }

    /// True when a consequential action may proceed without asking for the
    /// password again.
    pub fn has_fresh_reauth(&self, now: UtcInstant, policy: SessionPolicy) -> bool {
        self.last_reauth_at
            .is_some_and(|at| now.seconds_since(at) < policy.reauth_window_seconds)
    }
}

#[derive(Debug, Clone)]
pub struct LoginOutcome {
    pub session: Session,
    pub rehashed_password: Option<String>,
}

/// Local authentication. There are no server accounts, no email reset, no SSO,
/// and no roles to configure. The only principal is an HR operator.
#[derive(Debug, Clone)]
pub struct AuthService {
    policy: SessionPolicy,
    /// Absolute cap captured at construction. A fresh password login
    /// resets to this base so a previous stay-signed-in window (set via
    /// `set_absolute_timeout_seconds`) cannot leak into later logins in
    /// the same process — neither a minutes-long nor a ~90-day cap.
    base_absolute_timeout_seconds: i64,
    failed_attempts: u32,
    locked_until: Option<UtcInstant>,
    reauth_failed_attempts: u32,
    reauth_locked_until: Option<UtcInstant>,
}

impl Default for AuthService {
    fn default() -> Self {
        Self::new(SessionPolicy::default())
    }
}

impl AuthService {
    pub fn new(policy: SessionPolicy) -> Self {
        Self {
            base_absolute_timeout_seconds: policy.absolute_timeout_seconds,
            policy,
            failed_attempts: 0,
            locked_until: None,
            reauth_failed_attempts: 0,
            reauth_locked_until: None,
        }
    }

    pub fn policy(&self) -> SessionPolicy {
        self.policy
    }

    /// Extend or shorten the absolute session cap for this process. The
    /// desktop shell uses it only for an opt-in, disclosed "stay signed in"
    /// window; the password gate and idle lock are unaffected.
    pub fn set_absolute_timeout_seconds(&mut self, seconds: i64) {
        self.policy.absolute_timeout_seconds = seconds.max(0);
    }

    pub fn login(
        &mut self,
        operator: &Operator,
        password: &str,
        now: UtcInstant,
    ) -> DomainResult<LoginOutcome> {
        if !operator.active {
            return Err(DomainError::Forbidden);
        }
        if let Some(until) = self.locked_until {
            if now < until {
                return Err(DomainError::validation(
                    "E_LOGIN_LOCKED",
                    "too many failed attempts; wait before trying again",
                ));
            }
            self.locked_until = None;
        }
        let valid =
            verify_password(&operator.password_hash, password).map_err(|error| match error {
                PasswordError::InvalidHash => DomainError::Invariant(
                    "operator password hash is not a valid PHC string".into(),
                ),
                _ => DomainError::Unauthenticated,
            })?;
        if !valid {
            self.failed_attempts += 1;
            if self.failed_attempts >= self.policy.max_failed_attempts {
                let backoff = match self.failed_attempts {
                    5 => 30,
                    6..=7 => 300,
                    8..=9 => 900,
                    _ => 3600,
                };
                self.locked_until = Some(now.plus_seconds(backoff));
            }
            return Err(DomainError::Unauthenticated);
        }
        self.failed_attempts = 0;
        self.locked_until = None;
        // Fresh password login: restore the base absolute cap (see field doc).
        self.policy.absolute_timeout_seconds = self.base_absolute_timeout_seconds;
        let session = Session {
            id: SessionId::new(),
            operator_id: operator.id,
            operator_name: operator.display_name.clone(),
            role: operator.role,
            started_at: now,
            last_activity_at: now,
            last_reauth_at: Some(now),
            locked: false,
        };
        // Transparent parameter upgrade: if the stored hash predates the
        // current Argon2 defaults, rehash with the just-verified password
        // so the caller can persist the stronger hash in the same login.
        let rehashed_password = if crate::password::needs_rehash(&operator.password_hash) {
            crate::password::hash_password(password).ok()
        } else {
            None
        };
        Ok(LoginOutcome {
            session,
            rehashed_password,
        })
    }

    /// Unlock requires the password again; biometrics are re-auth only, never a
    /// substitute for the database key.
    pub fn unlock(
        &mut self,
        operator: &Operator,
        password: &str,
        now: UtcInstant,
    ) -> DomainResult<Session> {
        let outcome = self.login(operator, password, now)?;
        Ok(outcome.session)
    }

    pub fn touch(&self, session: &mut Session, now: UtcInstant) -> DomainResult<()> {
        if !session.is_active(now, self.policy) {
            return Err(DomainError::Unauthenticated);
        }
        session.last_activity_at = now;
        Ok(())
    }

    pub fn lock(&self, session: &mut Session) {
        session.locked = true;
    }

    pub fn mark_reauth(
        &mut self,
        session: &mut Session,
        operator: &Operator,
        password: &str,
        now: UtcInstant,
    ) -> DomainResult<()> {
        if !session.is_active(now, self.policy) {
            return Err(DomainError::Unauthenticated);
        }
        if let Some(until) = self.reauth_locked_until {
            if now < until {
                return Err(DomainError::validation(
                    "E_REAUTH_LOCKED",
                    "too many failed re-authentication attempts; wait before trying again",
                ));
            }
            self.reauth_locked_until = None;
        }
        let valid = verify_password(&operator.password_hash, password)
            .map_err(|_| DomainError::Unauthenticated)?;
        if !valid {
            self.reauth_failed_attempts += 1;
            if self.reauth_failed_attempts >= self.policy.max_failed_attempts {
                self.reauth_locked_until = Some(now.plus_seconds(300));
            }
            return Err(DomainError::Unauthenticated);
        }
        self.reauth_failed_attempts = 0;
        self.reauth_locked_until = None;
        session.last_reauth_at = Some(now);
        session.last_activity_at = now;
        Ok(())
    }

    /// Failed reauth attempts recorded since the last success (for audit).
    pub fn reauth_failed_attempts(&self) -> u32 {
        self.reauth_failed_attempts
    }

    /// The named-human gate. Consequential commands call this; read-only
    /// commands only need an active session. There is no actor in the request.
    pub fn require_reauth<'a>(
        &self,
        session: &'a Session,
        now: UtcInstant,
    ) -> DomainResult<&'a Session> {
        if !session.is_active(now, self.policy) {
            return Err(DomainError::Unauthenticated);
        }
        if !session.has_fresh_reauth(now, self.policy) {
            return Err(DomainError::ReauthRequired);
        }
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::password::hash_password;

    fn operator() -> Operator {
        Operator::new(
            "rina",
            "Rina",
            hash_password("correct horse battery staple").unwrap(),
            UtcInstant::from_millis(1_760_000_000_000).unwrap(),
        )
    }

    fn now() -> UtcInstant {
        UtcInstant::from_millis(1_760_000_100_000).unwrap()
    }

    #[test]
    fn login_success_and_wrong_password() {
        let mut service = AuthService::default();
        let operator = operator();
        assert!(
            service
                .login(&operator, "correct horse battery staple", now())
                .is_ok()
        );
        assert!(matches!(
            service.login(&operator, "wrong password", now()),
            Err(DomainError::Unauthenticated)
        ));
    }

    #[test]
    fn no_idle_timeout_by_default() {
        let mut service = AuthService::default();
        let operator = operator();
        let mut session = service
            .login(&operator, "correct horse battery staple", now())
            .unwrap()
            .session;
        // Ten minutes of inactivity used to lock the session. It no longer
        // does: only the 12-hour absolute cap, manual lock, or sign-out ends
        // the session.
        let later = now().plus_seconds(601);
        assert!(service.touch(&mut session, later).is_ok());
        let an_hour_later = now().plus_seconds(3600);
        assert!(service.touch(&mut session, an_hour_later).is_ok());
    }

    #[test]
    fn absolute_timeout_still_ends_the_session() {
        let mut service = AuthService::default();
        let operator = operator();
        let mut session = service
            .login(&operator, "correct horse battery staple", now())
            .unwrap()
            .session;
        let past_cap = now().plus_seconds(12 * 60 * 60 + 1);
        assert!(matches!(
            service.touch(&mut session, past_cap),
            Err(DomainError::Unauthenticated)
        ));
    }

    #[test]
    fn consequential_action_needs_fresh_reauth() {
        let mut service = AuthService::default();
        let operator = operator();
        let session = service
            .login(&operator, "correct horse battery staple", now())
            .unwrap()
            .session;
        let stale = now().plus_seconds(301);
        assert!(matches!(
            service.require_reauth(&session, stale),
            Err(DomainError::ReauthRequired)
        ));
        assert!(
            service
                .require_reauth(&session, now().plus_seconds(60))
                .is_ok()
        );
    }

    #[test]
    fn lockout_after_repeated_failures() {
        let mut service = AuthService::default();
        let operator = operator();
        for _ in 0..5 {
            let _ = service.login(&operator, "wrong password", now());
        }
        assert!(matches!(
            service.login(&operator, "correct horse battery staple", now()),
            Err(DomainError::Validation {
                code: "E_LOGIN_LOCKED",
                ..
            })
        ));
    }
}
