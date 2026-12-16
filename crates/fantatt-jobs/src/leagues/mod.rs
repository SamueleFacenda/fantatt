//! The database side of the league lifecycle (docs/07-api-spec.md §5).
//!
//! Leagues carry their settings, their members, their invitations and the
//! requests to join them. Every mutation appends one entry to the append-only
//! hash-chained audit log of docs/19-database-schema.md, so a league's whole
//! history is tamper-evident and the chain can be verified again.

pub mod audit;
pub mod create;
pub mod error;
pub mod invitations;
pub mod join_requests;
pub mod members;

pub use audit::{AuditEntry, AuditPage, AuditQuery, ChainBreak, ChainReport};
pub use create::{
    LeagueQuery, LeagueRow, LeagueSummary, LeagueTransition, LeagueUpdate, NewLeague,
};
pub use error::LeagueError;
pub use invitations::{
    InvitationAcceptance, InvitationGrant, InvitationRevocation, InvitationRow, InvitationToken,
};
pub use join_requests::{JoinRequestGrant, JoinRequestRow, OrganizerAnswer};
pub use members::{MemberRow, MemberUpdate, RemovedMember};

use std::str::FromStr;

use sqlx::PgPool;

use fantatt_core::ids::Identifier;

/// The league a stored id names.
pub fn league_identifier(id: &str) -> Result<Identifier, LeagueError> {
    identifier("league", id)
}

/// The account a stored id names.
pub fn user_identifier(id: &str) -> Result<Identifier, LeagueError> {
    identifier("account", id)
}

fn identifier(kind: &'static str, id: &str) -> Result<Identifier, LeagueError> {
    Identifier::from_str(id).map_err(|_| LeagueError::UnknownIdentifier {
        kind,
        id: id.to_owned(),
    })
}

/// The audit action a league creation appends.
pub const LEAGUE_CREATED: &str = "league.created";
/// The audit action a league update appends.
pub const LEAGUE_UPDATED: &str = "league.updated";
/// The audit action a lifecycle transition appends.
pub const LEAGUE_STATE_CHANGED: &str = "league.state_changed";
/// The audit action a league deletion appends.
pub const LEAGUE_DELETED: &str = "league.deleted";
/// The audit action a membership role change appends.
pub const MEMBER_ROLE_ASSIGNED: &str = "member.role_assigned";
/// The audit action a membership removal appends.
pub const MEMBER_REMOVED: &str = "member.removed";
/// The audit action an invitation creation appends.
pub const INVITATION_CREATED: &str = "invitation.created";
/// The audit action an invitation revocation appends.
pub const INVITATION_REVOKED: &str = "invitation.revoked";
/// The audit action an invitation acceptance appends.
pub const INVITATION_ACCEPTED: &str = "invitation.accepted";
/// The audit action a join request appends.
pub const JOIN_REQUEST_CREATED: &str = "join_request.created";
/// The audit action an approved join request appends.
pub const JOIN_REQUEST_APPROVED: &str = "join_request.approved";
/// The audit action a rejected join request appends.
pub const JOIN_REQUEST_REJECTED: &str = "join_request.rejected";
/// The audit action a denied request appends.
pub const AUTHORIZATION_DENIED: &str = "authorization.denied";

/// The store every league operation runs through.
pub struct LeagueStore {
    pool: PgPool,
}

impl LeagueStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Creates one league and its owner membership.
    pub async fn create_league(&self, league: NewLeague<'_>) -> Result<String, LeagueError> {
        create::create(&self.pool, league).await
    }

    /// Reads one league.
    pub async fn league(&self, league_id: &str) -> Result<Option<LeagueRow>, LeagueError> {
        create::read(&self.pool, league_id).await
    }

    /// Lists the leagues one caller belongs to.
    pub async fn leagues_of(
        &self,
        caller_id: &str,
        query: LeagueQuery<'_>,
    ) -> Result<Vec<LeagueSummary>, LeagueError> {
        create::list_for_member(&self.pool, caller_id, query).await
    }

    /// Lists every league, for a platform superadmin.
    pub async fn all_leagues(
        &self,
        query: LeagueQuery<'_>,
    ) -> Result<Vec<LeagueSummary>, LeagueError> {
        create::list_all(&self.pool, query).await
    }

    /// Updates one league.
    pub async fn update_league(
        &self,
        league_id: &str,
        update: &LeagueUpdate<'_>,
    ) -> Result<LeagueRow, LeagueError> {
        create::update(&self.pool, league_id, update).await
    }

    /// Moves one league through its lifecycle.
    pub async fn change_league_state(
        &self,
        transition: &LeagueTransition<'_>,
    ) -> Result<LeagueRow, LeagueError> {
        create::change_state(&self.pool, transition).await
    }

    /// Deletes a league that never left draft.
    pub async fn delete_league(&self, league_id: &str, actor_id: &str) -> Result<(), LeagueError> {
        create::delete(&self.pool, league_id, actor_id).await
    }

    /// Lists one league's members.
    pub async fn members(&self, league_id: &str) -> Result<Vec<MemberRow>, LeagueError> {
        members::list(&self.pool, league_id).await
    }

    /// Assigns one member a new role.
    pub async fn assign_role(&self, update: &MemberUpdate<'_>) -> Result<MemberRow, LeagueError> {
        members::set_role(&self.pool, update).await
    }

    /// Removes one member from the league.
    pub async fn remove_member(&self, removal: &RemovedMember<'_>) -> Result<(), LeagueError> {
        members::remove(&self.pool, removal).await
    }

    /// Offers one address a role in the league.
    pub async fn invite(
        &self,
        grant: &InvitationGrant<'_>,
    ) -> Result<InvitationToken, LeagueError> {
        invitations::create(&self.pool, grant).await
    }

    /// Lists one league's invitations.
    pub async fn invitations(&self, league_id: &str) -> Result<Vec<InvitationRow>, LeagueError> {
        invitations::list(&self.pool, league_id).await
    }

    /// Closes one invitation.
    pub async fn revoke_invitation(
        &self,
        revocation: &InvitationRevocation<'_>,
    ) -> Result<(), LeagueError> {
        invitations::revoke(&self.pool, revocation).await
    }

    /// Answers one invitation link.
    pub async fn accept_invitation(
        &self,
        acceptance: &InvitationAcceptance<'_>,
    ) -> Result<String, LeagueError> {
        invitations::accept(&self.pool, acceptance).await
    }

    /// Records one request to join a league.
    pub async fn request_to_join(
        &self,
        grant: &JoinRequestGrant<'_>,
    ) -> Result<String, LeagueError> {
        join_requests::create(&self.pool, grant).await
    }

    /// Lists one league's join requests.
    pub async fn join_requests(&self, league_id: &str) -> Result<Vec<JoinRequestRow>, LeagueError> {
        join_requests::list(&self.pool, league_id).await
    }

    /// Answers one join request.
    pub async fn answer_join_request(
        &self,
        answer: &OrganizerAnswer<'_>,
    ) -> Result<JoinRequestRow, LeagueError> {
        join_requests::decide(&self.pool, answer).await
    }

    /// Reads one league's audit entries, newest first.
    pub async fn audit_entries(
        &self,
        league_id: &str,
        query: AuditQuery,
    ) -> Result<AuditPage, LeagueError> {
        audit::entries(&self.pool, league_id, query).await
    }

    /// Verifies the whole audit chain.
    pub async fn verify_audit_chain(&self) -> Result<ChainReport, LeagueError> {
        audit::verify_chain(&self.pool).await
    }
}
