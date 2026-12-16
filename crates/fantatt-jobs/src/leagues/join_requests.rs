//! League join requests: how a manager asks to enter a league it holds no
//! invitation for, and what the organizer answers.

use fantatt_core::authz::Role;
use fantatt_core::join_request::{
    JoinRequest as Request, JoinRequestGrant as Grant, OrganizerDecision,
};
use fantatt_core::league::LeagueState;
use sqlx::{PgPool, Postgres, Transaction};
use time::OffsetDateTime;

use super::audit::{self, AuditWrite};
use super::create::league_budget;
use super::members::{deterministic_membership_id, grantable};
use super::{JOIN_REQUEST_APPROVED, JOIN_REQUEST_CREATED, JOIN_REQUEST_REJECTED, LeagueError};
use crate::ids::ulid;

// why: the short spellings keep every signature and call on one line.
use self::OrganizerAnswer as Answer;

/// The states a league takes join requests in.
const REQUESTABLE_STATES: [LeagueState; 4] = [
    LeagueState::Open,
    LeagueState::Auction,
    LeagueState::Rostering,
    LeagueState::Active,
];

/// What a manager asks the league for.
#[derive(Debug)]
pub struct JoinRequestGrant<'a> {
    pub league_id: &'a str,
    pub user_id: &'a str,
    pub requested_role: &'a str,
    pub message: Option<&'a str>,
}

/// One request as the reads return it.
#[derive(Debug, Clone)]
pub struct JoinRequestRow {
    pub request_id: String,
    pub league_id: String,
    pub user_id: String,
    pub display_name: String,
    pub email: String,
    pub message: Option<String>,
    pub requested_role: String,
    pub state: String,
    pub decided_by: Option<String>,
    pub created_at: OffsetDateTime,
    pub responded_at: Option<OffsetDateTime>,
}

/// What the organizer answers one request with.
#[derive(Debug)]
pub struct OrganizerAnswer<'a> {
    pub request_id: &'a str,
    pub approved: bool,
    pub organizer_id: &'a str,
    pub answered_at: OffsetDateTime,
}

/// The stored request one organizer answers.
struct StoredRequest {
    request_id: String,
    league_id: String,
    user_id: String,
    requested_role: String,
    state: String,
}

/// The outcome one organizer answer carries.
struct Outcome<'a> {
    answer: &'a Answer<'a>,
    stored: &'a StoredRequest,
    approved: bool,
    state: &'static str,
    action: &'static str,
}

/// Records one request to join a league.
pub async fn create(pool: &PgPool, grant: &JoinRequestGrant<'_>) -> Result<String, LeagueError> {
    let role = grantable(grant.requested_role)?;
    let mut transaction = pool.begin().await?;
    let request = validated(&mut transaction, grant, role).await?;
    let inserted = insert_request(&mut transaction, grant, &request).await;
    let request_id = inserted.map_err(request_error)?;
    audit::record(&mut transaction, request_entry(grant, &request_id, role)).await?;
    transaction.commit().await?;
    Ok(request_id)
}

/// Lists one league's requests, newest first.
pub async fn list(pool: &PgPool, league_id: &str) -> Result<Vec<JoinRequestRow>, LeagueError> {
    let rows = sqlx::query_as!(JoinRequestRow, "SELECT r.request_id, r.league_id, r.user_id, u.display_name, u.email, r.message, r.requested_role, r.state, r.decided_by, r.created_at, r.responded_at FROM fantatt.join_requests r JOIN fantatt.users u ON u.user_id = r.user_id WHERE r.league_id = $1 ORDER BY r.created_at DESC, r.request_id DESC", league_id)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Answers one request, granting the requested role on an approval.
pub async fn decide(pool: &PgPool, answer: &Answer<'_>) -> Result<JoinRequestRow, LeagueError> {
    let mut transaction = pool.begin().await?;
    let stored = stored_in(&mut transaction, answer.request_id).await?;
    let role = grantable(&stored.requested_role)?;
    let outcome = answered_request(answer, &stored, role)?;
    let answered = answer_row(&mut transaction, &outcome).await?;
    if outcome.approved {
        grant_membership(&mut transaction, outcome.stored, role).await?;
    }
    let entry = answer_entry(&outcome);
    audit::record(&mut transaction, entry).await?;
    transaction.commit().await?;
    Ok(answered)
}

/// Reads the stored request one organizer answers.
async fn stored_in(
    transaction: &mut Transaction<'_, Postgres>,
    request_id: &str,
) -> Result<StoredRequest, LeagueError> {
    let stored = fetch(transaction, request_id)
        .await?
        .ok_or(LeagueError::JoinRequestNotFound)?;
    Ok(stored)
}

/// Validates one request: the league takes requests, and the caller holds no
/// membership in it yet.
async fn validated(
    transaction: &mut Transaction<'_, Postgres>,
    grant: &JoinRequestGrant<'_>,
    role: Role,
) -> Result<Request, LeagueError> {
    let (state, _) = super::create::lifecycle_in(transaction, grant.league_id)
        .await?
        .ok_or(LeagueError::LeagueNotFound)?;
    if !REQUESTABLE_STATES.contains(&state) {
        return Err(LeagueError::NotOpen {
            state: state.to_string(),
        });
    }
    if is_active_member(transaction, grant.league_id, grant.user_id).await? {
        return Err(LeagueError::AlreadyMember);
    }
    Request::new(Grant {
        league_id: super::league_identifier(grant.league_id)?,
        manager_id: super::user_identifier(grant.user_id)?,
        requested_role: role,
        message: grant.message.map(str::to_owned),
    })
    .map_err(LeagueError::from)
}

/// Stores one validated request.
async fn insert_request(
    transaction: &mut Transaction<'_, Postgres>,
    grant: &JoinRequestGrant<'_>,
    request: &Request,
) -> Result<String, sqlx::Error> {
    let requested_role = request.requested_role().as_db_str();
    let request_id = ulid();
    sqlx::query!("INSERT INTO fantatt.join_requests (request_id, league_id, user_id, message, requested_role) VALUES ($1, $2, $3, $4, $5)",
        request_id,
        grant.league_id,
        grant.user_id,
        request.message(),
        requested_role
    )
    .execute(&mut **transaction)
    .await?;
    Ok(request_id)
}

/// The entry one request appends.
fn request_entry<'a>(
    grant: &JoinRequestGrant<'a>,
    request_id: &'a str,
    role: Role,
) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: grant.user_id,
        league_id: grant.league_id,
        action: JOIN_REQUEST_CREATED,
        entity_type: "join_request",
        entity_id: request_id,
        payload: serde_json::json!({ "requested_role": role.as_db_str() }),
    }
}

/// The answer one organizer gave, as the domain states it.
fn answered_request<'a>(
    answer: &'a Answer<'a>,
    stored: &'a StoredRequest,
    role: Role,
) -> Result<Outcome<'a>, LeagueError> {
    let mut request = requested(stored, role)?;
    let action = decides(&mut request, answer)?;
    Ok(Outcome {
        answer,
        stored,
        approved: answer.approved,
        state: request.state().as_db_str(),
        action,
    })
}

/// Answers one request the way the organizer decided, and names the audit
/// action the decision carries.
fn decides(request: &mut Request, answer: &Answer<'_>) -> Result<&'static str, LeagueError> {
    let organizer = super::user_identifier(answer.organizer_id)?;
    let decision = OrganizerDecision {
        organizer,
        decided_at: answer.answered_at,
    };
    match answer.approved {
        true => {
            request.approve(&decision)?;
            Ok(JOIN_REQUEST_APPROVED)
        }
        false => {
            request.reject(&decision)?;
            Ok(JOIN_REQUEST_REJECTED)
        }
    }
}

/// The stored request the domain answers.
fn requested(stored: &StoredRequest, role: Role) -> Result<Request, LeagueError> {
    Request::new(Grant {
        league_id: super::league_identifier(&stored.league_id)?,
        manager_id: super::user_identifier(&stored.user_id)?,
        requested_role: role,
        message: None,
    })
    .map_err(LeagueError::from)
}

/// Writes the answer onto one pending request.
async fn answer_row(
    transaction: &mut Transaction<'_, Postgres>,
    outcome: &Outcome<'_>,
) -> Result<JoinRequestRow, LeagueError> {
    let answer = outcome.answer;
    let stored = outcome.stored;
    let row = sqlx::query_as!(JoinRequestRow, "UPDATE fantatt.join_requests SET state = $2, decided_by = $3, responded_at = now() WHERE request_id = $1 AND state = 'PENDING' RETURNING request_id, league_id, user_id, (SELECT display_name FROM fantatt.users WHERE user_id = $4) AS \"display_name!\", (SELECT email FROM fantatt.users WHERE user_id = $4) AS \"email!\", message, requested_role, state, decided_by, created_at, responded_at", answer.request_id, outcome.state, answer.organizer_id, stored.user_id)
        .fetch_optional(&mut **transaction)
        .await?
        .ok_or(LeagueError::JoinRequestClosed {
            state: stored.state.clone(),
        })?;
    Ok(row)
}

/// The entry one answer appends.
fn answer_entry<'a>(outcome: &Outcome<'a>) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: outcome.answer.organizer_id,
        league_id: &outcome.stored.league_id,
        action: outcome.action,
        entity_type: "join_request",
        entity_id: &outcome.stored.request_id,
        payload: serde_json::json!({ "requested_role": outcome.stored.requested_role }),
    }
}

/// Grants the membership an approval carries.
async fn grant_membership(
    transaction: &mut Transaction<'_, Postgres>,
    stored: &StoredRequest,
    role: Role,
) -> Result<(), LeagueError> {
    let budget = league_budget(&mut **transaction, &stored.league_id).await?;
    sqlx::query!("INSERT INTO fantatt.memberships (membership_id, league_id, user_id, role, state, remaining_currency, remaining_minor) VALUES ($1, $2, $3, $4, 'ACTIVE', $5, $6) ON CONFLICT (league_id, user_id) DO UPDATE SET role = EXCLUDED.role, state = 'ACTIVE', updated_at = now()",
        deterministic_membership_id(&stored.league_id, &stored.user_id),
        stored.league_id,
        stored.user_id,
        role.as_db_str(),
        budget.currency(),
        budget.minor_units() as i64
    )
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// The refusal a repeated request answers: the pending index refuses it as a
/// conflict, everything else stays a database failure.
fn request_error(error: sqlx::Error) -> LeagueError {
    let pending = constraint_of(&error) == Some("join_requests_league_user_pending_key");
    if pending {
        LeagueError::JoinRequestPending
    } else {
        LeagueError::Database(error)
    }
}

/// The constraint a failed write violated, when it names one.
fn constraint_of(error: &sqlx::Error) -> Option<&str> {
    error
        .as_database_error()
        .and_then(|database| database.constraint())
}

async fn is_active_member(
    transaction: &mut Transaction<'_, Postgres>,
    league_id: &str,
    user_id: &str,
) -> Result<bool, LeagueError> {
    let count = sqlx::query_scalar!("SELECT count(*) FROM fantatt.memberships WHERE league_id = $1 AND user_id = $2 AND state = 'ACTIVE'", league_id, user_id)
        .fetch_one(&mut **transaction)
        .await?;
    Ok(count.unwrap_or(0) > 0)
}

async fn fetch(
    transaction: &mut Transaction<'_, Postgres>,
    request_id: &str,
) -> Result<Option<StoredRequest>, LeagueError> {
    let row = sqlx::query_as!(StoredRequest, "SELECT request_id, league_id, user_id, requested_role, state FROM fantatt.join_requests WHERE request_id = $1", request_id)
        .fetch_optional(&mut **transaction)
        .await?;
    Ok(row)
}
