//! League membership: who belongs to a league, which role they hold, and the
//! removal that takes them out again.

use fantatt_core::authz::Role;
use sqlx::{PgPool, Postgres, Transaction};

use super::audit::{self, AuditWrite};
use super::{LeagueError, MEMBER_REMOVED, MEMBER_ROLE_ASSIGNED};
use crate::ids::deterministic_id;

/// The role a member holds, their identity, and what is left to spend.
#[derive(Debug, Clone)]
pub struct MemberRow {
    pub user_id: String,
    pub display_name: String,
    pub email: String,
    pub role: String,
    pub state: String,
    pub joined_at: time::Date,
    pub remaining_currency: String,
    pub remaining_minor: i64,
}

/// The role change one organizer asks for.
#[derive(Debug)]
pub struct MemberUpdate<'a> {
    pub league_id: &'a str,
    pub user_id: &'a str,
    pub role: &'a str,
    pub actor_id: &'a str,
}

/// The member one organizer takes out of the league.
#[derive(Debug)]
pub struct RemovedMember<'a> {
    pub league_id: &'a str,
    pub user_id: &'a str,
    pub actor_id: &'a str,
}

/// The member and league one membership belongs to.
struct MembershipRow {
    role: String,
}

/// The owner of the league a membership belongs to.
struct OwnerRow {
    owner_id: String,
}

/// Reads one league's members, oldest membership first.
pub async fn list(pool: &PgPool, league_id: &str) -> Result<Vec<MemberRow>, LeagueError> {
    let rows = sqlx::query_as!(MemberRow, "SELECT m.user_id, u.display_name, u.email, m.role, m.state, m.joined_at, m.remaining_currency::text AS \"remaining_currency!\", m.remaining_minor FROM fantatt.memberships m JOIN fantatt.users u ON u.user_id = m.user_id WHERE m.league_id = $1 ORDER BY m.joined_at, m.user_id", league_id)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Moves one member to another role inside the league.
pub async fn set_role(pool: &PgPool, update: &MemberUpdate<'_>) -> Result<MemberRow, LeagueError> {
    let role = grantable(update.role)?;
    let mut transaction = pool.begin().await?;
    let membership = membership_of(&mut transaction, update.league_id, update.user_id)
        .await?
        .ok_or(LeagueError::NotAMember)?;
    protect_owner(&mut transaction, update.league_id, update.user_id).await?;
    let updated = sqlx::query_as!(MemberRow, "UPDATE fantatt.memberships SET role = $3, updated_at = now() WHERE league_id = $1 AND user_id = $2 RETURNING user_id, (SELECT display_name FROM fantatt.users WHERE user_id = $2) AS \"display_name!\", (SELECT email FROM fantatt.users WHERE user_id = $2) AS \"email!\", role, state, joined_at, remaining_currency::text AS \"remaining_currency!\", remaining_minor", update.league_id, update.user_id, role.as_db_str())
        .fetch_one(&mut *transaction)
        .await?;
    audit::record(
        &mut transaction,
        assignment_entry(update, &membership.role, role),
    )
    .await?;
    transaction.commit().await?;
    Ok(updated)
}

/// The entry one role assignment appends.
fn assignment_entry<'a>(update: &MemberUpdate<'a>, from: &str, to: Role) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: update.actor_id,
        league_id: update.league_id,
        action: MEMBER_ROLE_ASSIGNED,
        entity_type: "membership",
        entity_id: update.user_id,
        payload: serde_json::json!({ "from": from, "to": to.as_db_str() }),
    }
}

/// Takes one member out of the league, keeping their history in the log.
pub async fn remove(pool: &PgPool, removal: &RemovedMember<'_>) -> Result<(), LeagueError> {
    let mut transaction = pool.begin().await?;
    protect_owner(&mut transaction, removal.league_id, removal.user_id).await?;
    let updated = sqlx::query!("UPDATE fantatt.memberships SET state = 'REMOVED', updated_at = now() WHERE league_id = $1 AND user_id = $2", removal.league_id, removal.user_id)
        .execute(&mut *transaction)
        .await?;
    if updated.rows_affected() == 0 {
        return Err(LeagueError::NotAMember);
    }
    audit::record(&mut transaction, removal_entry(removal)).await?;
    transaction.commit().await?;
    Ok(())
}

/// The entry one removal appends.
fn removal_entry<'a>(removal: &RemovedMember<'a>) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: removal.actor_id,
        league_id: removal.league_id,
        action: MEMBER_REMOVED,
        entity_type: "membership",
        entity_id: removal.user_id,
        payload: serde_json::json!({}),
    }
}

/// The membership id one league-member pair addresses.
pub(super) fn deterministic_membership_id(league_id: &str, user_id: &str) -> String {
    deterministic_id("mbr", &[league_id, user_id])
}

/// Refuses a role the capability model never grants inside a league.
pub(super) fn grantable(role: &str) -> Result<Role, LeagueError> {
    let parsed = Role::from_db_str(role).filter(|role| *role != Role::Superadmin);
    parsed.ok_or_else(|| LeagueError::RoleNotGrantable {
        role: role.to_owned(),
    })
}

async fn membership_of(
    transaction: &mut Transaction<'_, Postgres>,
    league_id: &str,
    user_id: &str,
) -> Result<Option<MembershipRow>, LeagueError> {
    let row = sqlx::query_as!(
        MembershipRow,
        "SELECT role FROM fantatt.memberships WHERE league_id = $1 AND user_id = $2",
        league_id,
        user_id
    )
    .fetch_optional(&mut **transaction)
    .await?;
    Ok(row.map(|row| MembershipRow { role: row.role }))
}

/// why: the league owner keeps their admin role, so a league is never left
/// without the account that created it.
async fn protect_owner(
    transaction: &mut Transaction<'_, Postgres>,
    league_id: &str,
    user_id: &str,
) -> Result<(), LeagueError> {
    let owner = sqlx::query_as!(
        OwnerRow,
        "SELECT owner_id FROM fantatt.leagues WHERE league_id = $1",
        league_id
    )
    .fetch_optional(&mut **transaction)
    .await?
    .ok_or(LeagueError::LeagueNotFound)?;
    if owner.owner_id == user_id {
        return Err(LeagueError::OwnerProtected);
    }
    Ok(())
}
