//! League join requests: how a manager asks to enter a league it was not
//! invited to, and what the organizer answers.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::authz::Role;
use crate::error::DomainError;
use crate::ids::Identifier;
use crate::invitation::grantable_role;

/// How a join request has been answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinRequestState {
    Pending,
    Approved,
    Rejected,
}

impl JoinRequestState {
    /// Spelling stored in `fantatt.join_requests.state`.
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Approved => "APPROVED",
            Self::Rejected => "REJECTED",
        }
    }

    /// Parses a stored spelling back into a state.
    pub fn from_db_str(text: &str) -> Option<Self> {
        match text {
            "PENDING" => Some(Self::Pending),
            "APPROVED" => Some(Self::Approved),
            "REJECTED" => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// What a manager asks for: the league, who asks, and the role they want.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequestGrant {
    pub league_id: Identifier,
    pub manager_id: Identifier,
    pub requested_role: Role,
    pub message: Option<String>,
}

/// Who answered a request, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizerDecision {
    pub organizer: Identifier,
    pub decided_at: OffsetDateTime,
}

/// A request to join a league, which an organizer answers exactly once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    league_id: Identifier,
    manager_id: Identifier,
    requested_role: Role,
    message: Option<String>,
    state: JoinRequestState,
    organizer: Option<Identifier>,
    responded_at: Option<OffsetDateTime>,
}

impl JoinRequest {
    /// Validates the request before the league records it.
    pub fn new(grant: JoinRequestGrant) -> Result<Self, DomainError> {
        grantable_role(grant.requested_role)?;
        Ok(Self {
            league_id: grant.league_id,
            manager_id: grant.manager_id,
            requested_role: grant.requested_role,
            message: grant.message,
            state: JoinRequestState::Pending,
            organizer: None,
            responded_at: None,
        })
    }

    pub fn league_id(&self) -> &Identifier {
        &self.league_id
    }

    pub fn manager_id(&self) -> &Identifier {
        &self.manager_id
    }

    pub fn requested_role(&self) -> Role {
        self.requested_role
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn state(&self) -> JoinRequestState {
        self.state
    }

    pub fn organizer(&self) -> Option<&Identifier> {
        self.organizer.as_ref()
    }

    pub fn responded_at(&self) -> Option<OffsetDateTime> {
        self.responded_at
    }

    pub fn is_pending(&self) -> bool {
        self.state == JoinRequestState::Pending
    }

    /// Approves the request, which grants the requested role on acceptance.
    pub fn approve(&mut self, decision: &OrganizerDecision) -> Result<(), DomainError> {
        self.answer(decision, JoinRequestState::Approved)
    }

    /// Rejects the request, leaving the caller outside the league.
    pub fn reject(&mut self, decision: &OrganizerDecision) -> Result<(), DomainError> {
        self.answer(decision, JoinRequestState::Rejected)
    }

    fn answer(
        &mut self,
        decision: &OrganizerDecision,
        outcome: JoinRequestState,
    ) -> Result<(), DomainError> {
        if !self.is_pending() {
            return Err(DomainError::JoinRequestClosed {
                state: self.state.as_db_str(),
            });
        }
        self.state = outcome;
        self.organizer = Some(decision.organizer.clone());
        self.responded_at = Some(decision.decided_at);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::DomainPrefix;

    fn id(prefix: DomainPrefix, last: char) -> Identifier {
        let suffix = format!("01ARZ3XK7M0C4V6B8N2QWE9RT{last}");
        Identifier::new(prefix, &suffix).expect("valid id")
    }

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_800_000_000).expect("instant")
    }

    fn grant(role: Role) -> JoinRequestGrant {
        JoinRequestGrant {
            league_id: id(DomainPrefix::League, 'A'),
            manager_id: id(DomainPrefix::User, 'C'),
            requested_role: role,
            message: Some("count me in".to_owned()),
        }
    }

    fn decision() -> OrganizerDecision {
        OrganizerDecision {
            organizer: id(DomainPrefix::User, 'B'),
            decided_at: now(),
        }
    }

    #[test]
    fn a_request_starts_pending_and_carries_its_message() {
        let request = JoinRequest::new(grant(Role::Manager)).expect("request");
        assert!(request.is_pending());
        assert_eq!(request.message(), Some("count me in"));
        assert_eq!(request.requested_role(), Role::Manager);
        assert_eq!(request.manager_id(), &id(DomainPrefix::User, 'C'));
        assert_eq!(request.league_id(), &id(DomainPrefix::League, 'A'));
        assert!(request.organizer().is_none());
        assert!(request.responded_at().is_none());
    }

    #[test]
    fn a_request_cannot_ask_for_the_superadmin_role() {
        assert_eq!(
            JoinRequest::new(grant(Role::Superadmin)).map(|_| ()),
            Err(DomainError::RoleNotGrantable { role: "SUPERADMIN" })
        );
    }

    #[test]
    fn approving_records_the_organizer_and_the_moment() {
        let mut request = JoinRequest::new(grant(Role::Manager)).expect("request");
        request.approve(&decision()).expect("approved");
        assert!(!request.is_pending());
        assert_eq!(request.state(), JoinRequestState::Approved);
        assert_eq!(request.organizer(), Some(&id(DomainPrefix::User, 'B')));
        assert_eq!(request.responded_at(), Some(now()));
    }

    #[test]
    fn an_answered_request_is_final() {
        let mut request = JoinRequest::new(grant(Role::Manager)).expect("request");
        request.reject(&decision()).expect("rejected");
        let outcome = request.state().as_db_str();
        assert_eq!(
            request.approve(&decision()),
            Err(DomainError::JoinRequestClosed { state: outcome })
        );
        assert_eq!(
            request.reject(&decision()),
            Err(DomainError::JoinRequestClosed { state: outcome })
        );
    }

    #[test]
    fn rejecting_keeps_the_caller_outside_the_league() {
        let mut request = JoinRequest::new(grant(Role::Member)).expect("request");
        request.reject(&decision()).expect("rejected");
        assert_eq!(request.state(), JoinRequestState::Rejected);
    }

    #[test]
    fn states_round_trip_their_stored_spelling() {
        for state in [
            JoinRequestState::Pending,
            JoinRequestState::Approved,
            JoinRequestState::Rejected,
        ] {
            assert_eq!(
                JoinRequestState::from_db_str(state.as_db_str()),
                Some(state)
            );
        }
        assert_eq!(JoinRequestState::from_db_str("OPEN"), None);
    }
}
