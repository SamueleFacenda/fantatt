//! League invitations: how a manager joins a league they were not a member
//! of, and the role the league grants them when they accept.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::authz::Role;
use crate::error::DomainError;
use crate::ids::Identifier;

/// How an invitation has been answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InvitationState {
    Pending,
    Accepted,
    Revoked,
    Expired,
}

impl InvitationState {
    /// Spelling stored in `fantatt.invitations.state`.
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Accepted => "ACCEPTED",
            Self::Revoked => "REVOKED",
            Self::Expired => "EXPIRED",
        }
    }

    /// Parses a stored spelling back into a state.
    pub fn from_db_str(text: &str) -> Option<Self> {
        match text {
            "PENDING" => Some(Self::Pending),
            "ACCEPTED" => Some(Self::Accepted),
            "REVOKED" => Some(Self::Revoked),
            "EXPIRED" => Some(Self::Expired),
            _ => None,
        }
    }
}

/// The roles an invitation may grant: platform superadmin never rides one.
pub const GRANTABLE_ROLES: [Role; 4] = [
    Role::LeagueAdmin,
    Role::Collaborator,
    Role::Manager,
    Role::Member,
];

/// The role invitation requested, refused when it is not grantable.
pub fn grantable_role(role: Role) -> Result<Role, DomainError> {
    if GRANTABLE_ROLES.contains(&role) {
        Ok(role)
    } else {
        Err(DomainError::RoleNotGrantable {
            role: role.as_db_str(),
        })
    }
}

/// Lowercases and trims an address, which is the form invitations compare.
pub fn normalise_email(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

/// Rejects an address with no local part, no domain, or stray whitespace.
pub fn is_valid_email(email: &str) -> bool {
    let trimmed = email.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
}

/// Everything an invitation grants: the league, the address, the role, who
/// invited, and when the link stops working.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationGrant {
    pub league_id: Identifier,
    pub email: String,
    pub role: Role,
    pub invited_by: Identifier,
    pub expires_at: OffsetDateTime,
}

/// Who accepted an invitation, under which address, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitationAcceptance {
    pub acceptor: Identifier,
    pub acceptor_email: String,
    pub accepted_at: OffsetDateTime,
}

/// A pending invitation: a role granted to one address until it expires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invitation {
    league_id: Identifier,
    email: String,
    role: Role,
    invited_by: Identifier,
    state: InvitationState,
    expires_at: OffsetDateTime,
}

impl Invitation {
    /// Validates the grant before the league offers it.
    pub fn new(grant: InvitationGrant) -> Result<Self, DomainError> {
        if !is_valid_email(&grant.email) {
            return Err(DomainError::InvalidEmail { email: grant.email });
        }
        grantable_role(grant.role)?;
        Ok(Self {
            league_id: grant.league_id,
            email: normalise_email(&grant.email),
            role: grant.role,
            invited_by: grant.invited_by,
            state: InvitationState::Pending,
            expires_at: grant.expires_at,
        })
    }

    pub fn league_id(&self) -> &Identifier {
        &self.league_id
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn role(&self) -> Role {
        self.role
    }

    pub fn invited_by(&self) -> &Identifier {
        &self.invited_by
    }

    pub fn state(&self) -> InvitationState {
        self.state
    }

    pub fn expires_at(&self) -> OffsetDateTime {
        self.expires_at
    }

    /// true when the address the invitation is addressed to matches.
    pub fn is_for(&self, email: &str) -> bool {
        self.email == normalise_email(email)
    }

    /// why: an expired link stops answering the moment anyone reads it, so a
    /// stale PENDING row never grants a membership after its deadline.
    pub fn expire_if_due(&mut self, now: OffsetDateTime) {
        if self.state == InvitationState::Pending && now >= self.expires_at {
            self.state = InvitationState::Expired;
        }
    }

    /// Accepts the invitation for its addressee, or refuses it.
    pub fn accept(&mut self, acceptance: &InvitationAcceptance) -> Result<(), DomainError> {
        self.expire_if_due(acceptance.accepted_at);
        if self.state != InvitationState::Pending {
            return Err(self.closed());
        }
        if !self.is_for(&acceptance.acceptor_email) {
            return Err(DomainError::InvitationClosed {
                state: "ADDRESSED_ELSEWHERE",
            });
        }
        self.state = InvitationState::Accepted;
        Ok(())
    }

    /// Revokes a pending invitation, which an organizer may do at any time.
    pub fn revoke(&mut self) -> Result<(), DomainError> {
        if self.state != InvitationState::Pending {
            return Err(self.closed());
        }
        self.state = InvitationState::Revoked;
        Ok(())
    }

    fn closed(&self) -> DomainError {
        DomainError::InvitationClosed {
            state: self.state.as_db_str(),
        }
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

    fn grant(role: Role) -> InvitationGrant {
        InvitationGrant {
            league_id: id(DomainPrefix::League, 'A'),
            email: "Bendoni.Lorenzo@Example.org".to_owned(),
            role,
            invited_by: id(DomainPrefix::User, 'B'),
            expires_at: now() + time::Duration::days(14),
        }
    }

    fn acceptance() -> InvitationAcceptance {
        InvitationAcceptance {
            acceptor: id(DomainPrefix::User, 'C'),
            acceptor_email: "bendoni.lorenzo@example.org".to_owned(),
            accepted_at: now(),
        }
    }

    #[test]
    fn an_invitation_starts_pending_and_normalises_its_address() {
        let invitation = Invitation::new(grant(Role::Manager)).expect("invitation");
        assert_eq!(invitation.email(), "bendoni.lorenzo@example.org");
        assert_eq!(invitation.role(), Role::Manager);
        assert_eq!(invitation.state(), InvitationState::Pending);
        assert!(invitation.is_for("BENDONI.LORENZO@example.ORG"));
        assert!(!invitation.is_for("someone.else@example.org"));
    }

    #[test]
    fn only_grantable_roles_open_an_invitation() {
        assert_eq!(grantable_role(Role::LeagueAdmin), Ok(Role::LeagueAdmin));
        assert_eq!(
            Invitation::new(grant(Role::Superadmin)).map(|_| ()),
            Err(DomainError::RoleNotGrantable { role: "SUPERADMIN" })
        );
    }

    #[test]
    fn a_broken_address_is_rejected() {
        let mut broken = grant(Role::Manager);
        broken.email = "bendoni at example".to_owned();
        assert_eq!(
            Invitation::new(broken).map(|_| ()),
            Err(DomainError::InvalidEmail {
                email: "bendoni at example".to_owned()
            })
        );
        assert!(is_valid_email("bendoni@example.org"));
        assert!(!is_valid_email("bendoni@example"));
        assert!(!is_valid_email("@example.org"));
    }

    #[test]
    fn accepting_closes_the_invitation_for_its_addressee() {
        let mut invitation = Invitation::new(grant(Role::Manager)).expect("invitation");
        invitation.accept(&acceptance()).expect("accepted");
        assert_eq!(invitation.state(), InvitationState::Accepted);
    }

    #[test]
    fn the_wrong_addressee_cannot_accept() {
        let mut invitation = Invitation::new(grant(Role::Manager)).expect("invitation");
        let mut stranger = acceptance();
        stranger.acceptor_email = "stranger@example.org".to_owned();
        assert_eq!(
            invitation.accept(&stranger),
            Err(DomainError::InvitationClosed {
                state: "ADDRESSED_ELSEWHERE"
            })
        );
        assert_eq!(invitation.state(), InvitationState::Pending);
    }

    #[test]
    fn an_expired_invitation_accepts_nothing() {
        let mut late = grant(Role::Manager);
        late.expires_at = now() - time::Duration::days(1);
        let mut invitation = Invitation::new(late).expect("invitation");
        invitation.expire_if_due(now());
        assert_eq!(invitation.state(), InvitationState::Expired);
        assert_eq!(
            invitation.accept(&acceptance()),
            Err(DomainError::InvitationClosed { state: "EXPIRED" })
        );
    }

    #[test]
    fn a_revoked_invitation_accepts_nothing() {
        let mut invitation = Invitation::new(grant(Role::Manager)).expect("invitation");
        invitation.revoke().expect("revoked");
        assert_eq!(invitation.state(), InvitationState::Revoked);
        assert_eq!(
            invitation.revoke(),
            Err(DomainError::InvitationClosed { state: "REVOKED" })
        );
    }

    #[test]
    fn states_round_trip_their_stored_spelling() {
        for state in [
            InvitationState::Pending,
            InvitationState::Accepted,
            InvitationState::Revoked,
            InvitationState::Expired,
        ] {
            assert_eq!(InvitationState::from_db_str(state.as_db_str()), Some(state));
        }
        assert_eq!(InvitationState::from_db_str("OPEN"), None);
    }
}
