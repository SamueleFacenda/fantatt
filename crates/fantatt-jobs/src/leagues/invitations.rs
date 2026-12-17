//! League invitations: how a league offers a role to an address, and how that
//! address accepts it to enter the league.

use fantatt_core::authz::Role;
use fantatt_core::error::DomainError;
use fantatt_core::invitation::{
    Invitation, InvitationAcceptance as Acceptance, InvitationGrant as Grant, InvitationState,
};
use rand::RngCore;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};
use time::OffsetDateTime;

use super::audit::{self, AuditWrite};
use super::create::league_budget;
use super::members::{deterministic_membership_id, grantable};
use super::{INVITATION_ACCEPTED, INVITATION_CREATED, INVITATION_REVOKED, LeagueError};
use crate::ids::ulid;

// why: the short spellings keep every signature and call on one line.
use self::InvitationAcceptance as Answer;
use self::InvitationGrant as Offer;
use self::InvitationRevocation as Revocation;

/// How many random bytes one invitation token carries.
const TOKEN_BYTES: usize = 32;

/// How many days an invitation link stays open.
pub const TOKEN_DAYS: i64 = 14;

/// What a league offers one address.
#[derive(Debug)]
pub struct InvitationGrant<'a> {
    pub league_id: &'a str,
    pub email: &'a str,
    pub role: &'a str,
    pub invited_by: &'a str,
}

/// What one revocation closes.
#[derive(Debug)]
pub struct InvitationRevocation<'a> {
    pub league_id: &'a str,
    pub invitation_id: &'a str,
    pub actor_id: &'a str,
}

/// The invitation the caller reads back: its rows and the token its link
/// carries.
#[derive(Debug, Clone)]
pub struct InvitationToken {
    pub invitation_id: String,
    pub token: String,
    pub email: String,
    pub role: String,
    pub expires_at: OffsetDateTime,
}

/// One invitation as the reads return it.
#[derive(Debug, Clone)]
pub struct InvitationRow {
    pub invitation_id: String,
    pub league_id: String,
    pub email: String,
    pub role: String,
    pub state: String,
    pub invited_by: String,
    pub expires_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

/// What one acceptance answers through.
#[derive(Debug)]
pub struct InvitationAcceptance<'a> {
    pub token: &'a str,
    pub user_id: &'a str,
    pub accepted_at: OffsetDateTime,
}

/// The stored invitation one acceptance answers.
struct StoredInvitation {
    invitation_id: String,
    league_id: String,
    email: String,
    role: String,
    state: String,
    expires_at: OffsetDateTime,
}

/// One offer validated, beside the token its link carries.
struct Offered {
    invitation: Invitation,
    role: Role,
    token: String,
}

/// Offers one address a role in the league, and returns the token its link
/// carries.
pub async fn create(pool: &PgPool, offer: &Offer<'_>) -> Result<InvitationToken, LeagueError> {
    let offered = offered(offer)?;
    let mut transaction = pool.begin().await?;
    let email = offered.invitation.email();
    refuse_taken_address(&mut transaction, offer.league_id, email).await?;
    let invitation_id = insert_offer(&mut transaction, offer, &offered).await?;
    let entry = offer_entry(offer, &invitation_id, &offered);
    audit::record(&mut transaction, entry).await?;
    transaction.commit().await?;
    Ok(granted_token(invitation_id, &offered))
}

/// The invitation the caller reads back, beside the token its link carries.
fn granted_token(invitation_id: String, offered: &Offered) -> InvitationToken {
    InvitationToken {
        invitation_id,
        token: offered.token.clone(),
        email: offered.invitation.email().to_owned(),
        role: offered.role.as_db_str().to_owned(),
        expires_at: offered.invitation.expires_at(),
    }
}

/// Lists one league's invitations, newest first.
pub async fn list(pool: &PgPool, league_id: &str) -> Result<Vec<InvitationRow>, LeagueError> {
    let rows = sqlx::query_as!(InvitationRow, "SELECT invitation_id, league_id, email, role, state, invited_by, expires_at, created_at FROM fantatt.invitations WHERE league_id = $1 ORDER BY created_at DESC, invitation_id DESC", league_id)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Closes an invitation the league no longer offers.
pub async fn revoke(pool: &PgPool, revocation: &Revocation<'_>) -> Result<(), LeagueError> {
    let mut transaction = pool.begin().await?;
    let closed = sqlx::query!("UPDATE fantatt.invitations SET state = 'REVOKED', responded_at = now() WHERE invitation_id = $1 AND league_id = $2 AND state = 'PENDING'", revocation.invitation_id, revocation.league_id)
        .execute(&mut *transaction)
        .await?;
    if closed.rows_affected() == 0 {
        return Err(LeagueError::InvitationClosed {
            state: stored_state(pool, revocation.invitation_id).await?,
        });
    }
    let entry = revoke_entry(revocation);
    audit::record(&mut transaction, entry).await?;
    transaction.commit().await?;
    Ok(())
}

/// Answers one invitation link: the address it names joins the league with
/// the role the league granted.
pub async fn accept(pool: &PgPool, answer: &Answer<'_>) -> Result<String, LeagueError> {
    let mut transaction = pool.begin().await?;
    let (stored, email) = read_acceptance(&mut transaction, answer).await?;
    if let Err(refusal) = answers(answer, &stored, email) {
        close_refused(&mut transaction, &stored).await?;
        transaction.commit().await?;
        return Err(refusal);
    }
    join(&mut transaction, &stored, answer.user_id).await?;
    mark_accepted(&mut transaction, &stored).await?;
    let entry = acceptance_entry(answer, &stored);
    audit::record(&mut transaction, entry).await?;
    transaction.commit().await?;
    Ok(stored.league_id)
}

/// Answers one stored invitation for the address it names, and reports the
/// refusal when the link answers nothing.
fn answers(
    answer: &Answer<'_>,
    stored: &StoredInvitation,
    email: String,
) -> Result<(), LeagueError> {
    let mut invitation = rebuild(stored)?;
    if has_expired(&mut invitation, answer.accepted_at) {
        return Err(LeagueError::InvitationClosed {
            state: "EXPIRED".to_owned(),
        });
    }
    invitation
        .accept(&Acceptance {
            acceptor: super::user_identifier(answer.user_id)?,
            acceptor_email: email,
            accepted_at: answer.accepted_at,
        })
        .map_err(closed)
}

/// Reads what one acceptance answers through: the stored invitation and the
/// address the accepting account carries.
async fn read_acceptance(
    transaction: &mut Transaction<'_, Postgres>,
    answer: &Answer<'_>,
) -> Result<(StoredInvitation, String), LeagueError> {
    let stored = fetch_by_token(transaction, answer.token)
        .await?
        .ok_or(LeagueError::InvitationNotFound)?;
    let email = user_email(transaction, answer.user_id)
        .await?
        .ok_or(LeagueError::NotAMember)?;
    Ok((stored, email))
}

/// Validates one offer and mints the token its link carries.
fn offered(offer: &Offer<'_>) -> Result<Offered, LeagueError> {
    let role = grantable(offer.role)?;
    let expires_at = OffsetDateTime::now_utc() + time::Duration::days(TOKEN_DAYS);
    let invitation = Invitation::new(Grant {
        league_id: super::league_identifier(offer.league_id)?,
        email: offer.email.to_owned(),
        role,
        expires_at,
    })?;
    Ok(Offered {
        invitation,
        role,
        token: fresh_token(),
    })
}

/// The entry one offer appends.
fn offer_entry<'a>(
    offer: &InvitationGrant<'a>,
    invitation_id: &'a str,
    offered: &Offered,
) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: offer.invited_by,
        league_id: offer.league_id,
        action: INVITATION_CREATED,
        entity_type: "invitation",
        entity_id: invitation_id,
        payload: serde_json::json!({
            "email": offered.invitation.email(),
            "role": offered.role.as_db_str(),
        }),
    }
}

/// The entry one revocation appends.
fn revoke_entry<'a>(revocation: &InvitationRevocation<'a>) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: revocation.actor_id,
        league_id: revocation.league_id,
        action: INVITATION_REVOKED,
        entity_type: "invitation",
        entity_id: revocation.invitation_id,
        payload: serde_json::json!({}),
    }
}

/// The entry one acceptance appends.
fn acceptance_entry<'a>(answer: &Answer<'a>, stored: &'a StoredInvitation) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: answer.user_id,
        league_id: &stored.league_id,
        action: INVITATION_ACCEPTED,
        entity_type: "invitation",
        entity_id: &stored.invitation_id,
        payload: serde_json::json!({ "email": stored.email, "role": stored.role }),
    }
}

/// The refusal one closed invitation answers.
fn closed(error: DomainError) -> LeagueError {
    match error {
        DomainError::InvitationClosed { state } => LeagueError::InvitationClosed {
            state: state.to_owned(),
        },
        other => LeagueError::Domain(other),
    }
}

/// why: an expired link stops answering the moment anyone reads it, so a
/// stale pending row never grants a membership after its deadline.
fn has_expired(invitation: &mut Invitation, now: OffsetDateTime) -> bool {
    invitation.expire_if_due(now);
    invitation.state() != InvitationState::Pending
}

/// Reads a stored invitation back with the state it already carries.
fn rebuild(stored: &StoredInvitation) -> Result<Invitation, LeagueError> {
    let role = grantable(&stored.role)?;
    let state = InvitationState::from_db_str(&stored.state).unwrap_or(InvitationState::Pending);
    Ok(Invitation::new(Grant {
        league_id: super::league_identifier(&stored.league_id)?,
        email: stored.email.clone(),
        role,
        expires_at: stored.expires_at,
    })?
    .with_state(state))
}

/// Stores one offer, hashing the token its link carries.
async fn insert_offer(
    transaction: &mut Transaction<'_, Postgres>,
    offer: &Offer<'_>,
    offered: &Offered,
) -> Result<String, sqlx::Error> {
    let invitation_id = ulid();
    sqlx::query!("INSERT INTO fantatt.invitations (invitation_id, league_id, email, role, token_hash, invited_by, state, expires_at) VALUES ($1, $2, $3, $4, $5, $6, 'PENDING', $7)",
        invitation_id,
        offer.league_id,
        offered.invitation.email(),
        offered.role.as_db_str(),
        hash_token(&offered.token),
        offer.invited_by,
        offered.invitation.expires_at()
    )
    .execute(&mut **transaction)
    .await?;
    Ok(invitation_id)
}

/// Refuses an invitation to an address that already holds a membership.
async fn refuse_taken_address(
    transaction: &mut Transaction<'_, Postgres>,
    league_id: &str,
    email: &str,
) -> Result<(), LeagueError> {
    let taken = sqlx::query_scalar!("SELECT count(*) FROM fantatt.memberships m JOIN fantatt.users u ON u.user_id = m.user_id WHERE m.league_id = $1 AND lower(u.email) = $2 AND m.state = 'ACTIVE'", league_id, email)
        .fetch_one(&mut **transaction)
        .await?;
    if taken.unwrap_or(0) > 0 {
        return Err(LeagueError::AlreadyMember);
    }
    Ok(())
}

/// Closes one invitation the store refused, so a stale link stops answering.
async fn close_refused(
    transaction: &mut Transaction<'_, Postgres>,
    stored: &StoredInvitation,
) -> Result<(), LeagueError> {
    sqlx::query!("UPDATE fantatt.invitations SET state = 'EXPIRED', responded_at = now() WHERE invitation_id = $1 AND state = 'PENDING'", stored.invitation_id)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// Marks one invitation answered by the address it named.
async fn mark_accepted(
    transaction: &mut Transaction<'_, Postgres>,
    stored: &StoredInvitation,
) -> Result<(), LeagueError> {
    sqlx::query!("UPDATE fantatt.invitations SET state = 'ACCEPTED', responded_at = now() WHERE invitation_id = $1", stored.invitation_id)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

async fn fetch_by_token(
    transaction: &mut Transaction<'_, Postgres>,
    token: &str,
) -> Result<Option<StoredInvitation>, LeagueError> {
    let row = sqlx::query_as!(StoredInvitation, "SELECT invitation_id, league_id, email, role, state, expires_at FROM fantatt.invitations WHERE token_hash = $1", hash_token(token))
        .fetch_optional(&mut **transaction)
        .await?;
    Ok(row.map(|row| StoredInvitation {
        invitation_id: row.invitation_id,
        league_id: row.league_id,
        email: row.email,
        role: row.role,
        state: row.state,
        expires_at: row.expires_at,
    }))
}

async fn stored_state(pool: &PgPool, invitation_id: &str) -> Result<String, LeagueError> {
    let state = sqlx::query_scalar!(
        "SELECT state FROM fantatt.invitations WHERE invitation_id = $1",
        invitation_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(state.unwrap_or_else(|| "UNKNOWN".to_owned()))
}

/// Grants the membership the invitation carries, refreshing one the user
/// already held rather than inserting a second row.
async fn join(
    transaction: &mut Transaction<'_, Postgres>,
    stored: &StoredInvitation,
    user_id: &str,
) -> Result<(), LeagueError> {
    let budget = league_budget(&mut **transaction, &stored.league_id).await?;
    sqlx::query!("INSERT INTO fantatt.memberships (membership_id, league_id, user_id, role, state, remaining_currency, remaining_minor) VALUES ($1, $2, $3, $4, 'ACTIVE', $5, $6) ON CONFLICT (league_id, user_id) DO UPDATE SET role = EXCLUDED.role, state = 'ACTIVE', updated_at = now()",
        deterministic_membership_id(&stored.league_id, user_id),
        stored.league_id,
        user_id,
        stored.role,
        budget.currency(),
        budget.minor_units() as i64
    )
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// The address one account carries, the form invitations compare.
async fn user_email(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: &str,
) -> Result<Option<String>, LeagueError> {
    let row = sqlx::query_scalar!(
        "SELECT email FROM fantatt.users WHERE user_id = $1",
        user_id
    )
    .fetch_optional(&mut **transaction)
    .await?;
    Ok(row)
}

/// The token one link carries, and the digest the database stores.
fn fresh_token() -> String {
    let mut bytes = [0u8; TOKEN_BYTES];
    rand::rng().fill_bytes(&mut bytes);
    hexadecimal(&bytes)
}

fn hash_token(token: &str) -> String {
    hexadecimal(&Sha256::digest(token.as_bytes()))
}

fn hexadecimal(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        write!(text, "{byte:02x}").expect("write to a string");
    }
    text
}
