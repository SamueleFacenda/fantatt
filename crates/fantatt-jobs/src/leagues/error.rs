//! Why a league operation was refused.

use fantatt_core::error::DomainError;

/// The refusals the league store answers.
#[derive(Debug, thiserror::Error)]
pub enum LeagueError {
    #[error("the league does not exist")]
    LeagueNotFound,

    #[error("the member is not part of the league")]
    NotAMember,

    #[error("the caller already holds a membership in this league")]
    AlreadyMember,

    #[error("the league slug {slug} is taken")]
    SlugTaken { slug: String },

    #[error("competition {competition} is unknown")]
    UnknownCompetition { competition: String },

    #[error("league cannot move from {from} to {to}")]
    IllegalTransition { from: String, to: String },

    #[error("the league carries the unknown lifecycle {state} in mode {mode}")]
    CorruptLifecycle { state: String, mode: String },

    #[error("the league carries an unknown starting budget in {currency}")]
    UnknownBudget { currency: String },

    #[error("the league is {state} and cannot be deleted")]
    NotDeletable { state: String },

    #[error("the league is {state} and takes no join requests")]
    NotOpen { state: String },

    #[error("role {role} cannot be granted inside a league")]
    RoleNotGrantable { role: String },

    #[error("the league keeps its owner")]
    OwnerProtected,

    #[error("the caller already waits on a join request in this league")]
    JoinRequestPending,

    #[error("the invitation is {state} and accepts nothing further")]
    InvitationClosed { state: String },

    #[error("the invitation accepts no other address")]
    InvitationAddressedElsewhere,

    #[error("the invitation does not exist")]
    InvitationNotFound,

    #[error("the join request is {state} and answers nothing further")]
    JoinRequestClosed { state: String },

    #[error("{kind} {id} is not a valid identifier")]
    UnknownIdentifier { kind: &'static str, id: String },

    #[error("the join request does not exist")]
    JoinRequestNotFound,

    #[error(transparent)]
    Domain(#[from] DomainError),

    #[error(transparent)]
    Database(#[from] sqlx::Error),
}
