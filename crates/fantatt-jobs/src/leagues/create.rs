//! League creation, reads, updates, the lifecycle, and deletion.

use fantatt_core::league::{
    LeagueSettings, LeagueSettingsSpec, LeagueState, OwnershipMode, transition_allowed,
};
use fantatt_core::money::Money;
use sqlx::{PgPool, Postgres, Transaction};

use crate::ids::{deterministic_id, prefixed_id};

use super::audit::{self, AuditWrite};
use super::{LEAGUE_CREATED, LEAGUE_DELETED, LEAGUE_STATE_CHANGED, LEAGUE_UPDATED, LeagueError};

/// What a caller submits to create a league.
#[derive(Debug)]
pub struct NewLeague<'a> {
    pub name: &'a str,
    pub slug: &'a str,
    pub owner_id: &'a str,
    pub season_year: i32,
    pub ownership_mode: &'a str,
    pub starting_budget: &'a Money,
    pub competitions: &'a [String],
    pub settings: &'a LeagueSettingsSpec,
}

/// The naming, calendar and settings a league update replaces.
#[derive(Debug)]
pub struct LeagueUpdate<'a> {
    pub actor_id: &'a str,
    pub name: &'a str,
    pub slug: &'a str,
    pub season_year: i32,
    pub competitions: &'a [String],
    pub settings: &'a LeagueSettingsSpec,
}

/// The lifecycle move one organizer asks for.
#[derive(Debug)]
pub struct LeagueTransition<'a> {
    pub league_id: &'a str,
    pub actor_id: &'a str,
    pub to: &'a str,
}

/// One page of leagues: how many, and where to continue from.
#[derive(Debug, Clone, Copy)]
pub struct LeagueQuery<'a> {
    pub limit: i64,
    pub after: Option<&'a str>,
}

/// One league as the reads return it.
#[derive(Debug, Clone)]
pub struct LeagueRow {
    pub league_id: String,
    pub name: String,
    pub slug: String,
    pub owner_id: String,
    pub season_year: i32,
    pub ownership_mode: String,
    pub state: String,
    pub budget_currency: String,
    pub budget_minor: i64,
    pub competitions: Vec<String>,
    pub settings: serde_json::Value,
    /// why: the column is nullable in the database, so a row that never
    /// carried one reads back as the documented default.
    pub resell_day_of_month: Option<i32>,
}

/// One league in a list.
#[derive(Debug, Clone)]
pub struct LeagueSummary {
    pub league_id: String,
    pub name: String,
    pub slug: String,
    pub season_year: i32,
    pub state: String,
}

/// The state a league is still deletable from.
const DELETABLE_STATE: LeagueState = LeagueState::Draft;

/// The state and ownership mode one lifecycle check reads.
struct LifecycleRow {
    state: String,
    ownership_mode: String,
}

impl LeagueRow {
    /// The lifecycle state the stored spelling names.
    pub fn state(&self) -> LeagueState {
        LeagueState::from_db_str(&self.state).unwrap_or(LeagueState::Draft)
    }

    /// The resell day the stored column carries.
    pub fn resell_day_of_month(&self) -> u8 {
        self.resell_day_of_month.unwrap_or(15).clamp(1, 28) as u8
    }
}

/// Creates one league with its owner membership, in one transaction.
pub async fn create(pool: &PgPool, league: NewLeague<'_>) -> Result<String, LeagueError> {
    let settings = LeagueSettings::new(league.settings.clone())?;
    check_competitions(pool, league.competitions).await?;
    let mut transaction = pool.begin().await?;
    let inserted = insert_league(&mut transaction, &league, settings.resell_day_of_month()).await;
    let league_id = inserted.map_err(|error| slug_error(error, league.slug))?;
    insert_owner(&mut transaction, &league, &league_id).await?;
    audit::record(&mut transaction, creation_entry(&league, &league_id)).await?;
    transaction.commit().await?;
    Ok(league_id)
}

/// Reads one league by id.
pub async fn read(pool: &PgPool, league_id: &str) -> Result<Option<LeagueRow>, LeagueError> {
    let row = sqlx::query_as!(LeagueRow, "SELECT league_id, name, slug, owner_id, season_year, ownership_mode, state, budget_currency::text AS \"budget_currency!\", budget_minor, competitions, settings, resell_day_of_month FROM fantatt.leagues WHERE league_id = $1", league_id)
        .fetch_optional(pool)
        .await?;
    Ok(row)
}

/// Lists the leagues one caller belongs to, newest id first.
pub async fn list_for_member(
    pool: &PgPool,
    caller_id: &str,
    query: LeagueQuery<'_>,
) -> Result<Vec<LeagueSummary>, LeagueError> {
    let rows = sqlx::query_as!(LeagueSummary, "SELECT l.league_id, l.name, l.slug, l.season_year, l.state FROM fantatt.leagues l JOIN fantatt.memberships m ON m.league_id = l.league_id WHERE m.user_id = $1 AND l.league_id < COALESCE($2, 'ZZZZZZZZZZZZZZZZZZZZZZZZZZ') ORDER BY l.league_id DESC LIMIT $3", caller_id, query.after, query.limit)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Lists every league, for a platform superadmin.
pub async fn list_all(
    pool: &PgPool,
    query: LeagueQuery<'_>,
) -> Result<Vec<LeagueSummary>, LeagueError> {
    let rows = sqlx::query_as!(LeagueSummary, "SELECT league_id, name, slug, season_year, state FROM fantatt.leagues WHERE league_id < COALESCE($1, 'ZZZZZZZZZZZZZZZZZZZZZZZZZZ') ORDER BY league_id DESC LIMIT $2", query.after, query.limit)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// Updates one league's naming, calendar and settings.
pub async fn update(
    pool: &PgPool,
    league_id: &str,
    update: &LeagueUpdate<'_>,
) -> Result<LeagueRow, LeagueError> {
    LeagueSettings::new(update.settings.clone())?;
    check_competitions(pool, update.competitions).await?;
    let mut transaction = pool.begin().await?;
    let updated = sqlx::query_as!(LeagueRow, "UPDATE fantatt.leagues SET name = $2, slug = $3, season_year = $4, competitions = $5, settings = $6, resell_day_of_month = $7, updated_at = now() WHERE league_id = $1 RETURNING league_id, name, slug, owner_id, season_year, ownership_mode, state, budget_currency::text AS \"budget_currency!\", budget_minor, competitions, settings, resell_day_of_month", league_id, update.name, update.slug, update.season_year, update.competitions, settings_document(&update.settings), update.settings.resell_day_of_month as i32)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|error| slug_error(error, update.slug))?
        .ok_or(LeagueError::LeagueNotFound)?;
    audit::record(&mut transaction, update_entry(league_id, update)).await?;
    transaction.commit().await?;
    Ok(updated)
}

/// Moves one league to another lifecycle state, refusing an illegal one.
pub async fn change_state(
    pool: &PgPool,
    transition: &LeagueTransition<'_>,
) -> Result<LeagueRow, LeagueError> {
    let (from, target) = requested_transition(pool, transition).await?;
    let mut transaction = pool.begin().await?;
    let updated = sqlx::query_as!(LeagueRow, "UPDATE fantatt.leagues SET state = $2, updated_at = now() WHERE league_id = $1 RETURNING league_id, name, slug, owner_id, season_year, ownership_mode, state, budget_currency::text AS \"budget_currency!\", budget_minor, competitions, settings, resell_day_of_month", transition.league_id, target.to_string())
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(LeagueError::LeagueNotFound)?;
    audit::record(&mut transaction, state_entry(transition, from)).await?;
    transaction.commit().await?;
    Ok(updated)
}

/// The transition one caller asked for, refusing one the table does not carry.
async fn requested_transition(
    pool: &PgPool,
    transition: &LeagueTransition<'_>,
) -> Result<(LeagueState, LeagueState), LeagueError> {
    let target =
        LeagueState::from_db_str(transition.to).ok_or_else(|| LeagueError::IllegalTransition {
            from: transition.to.to_owned(),
            to: transition.to.to_owned(),
        })?;
    let current = lifecycle(pool, transition.league_id)
        .await?
        .ok_or(LeagueError::LeagueNotFound)?;
    let (from, mode) = lifecycle_of(&current)?;
    if transition_allowed(mode, from, target) {
        Ok((from, target))
    } else {
        Err(LeagueError::IllegalTransition {
            from: from.to_string(),
            to: target.to_string(),
        })
    }
}

/// Deletes a league that never left draft, keeping its audit trail.
pub async fn delete(pool: &PgPool, league_id: &str, actor_id: &str) -> Result<(), LeagueError> {
    let current = lifecycle(pool, league_id)
        .await?
        .ok_or(LeagueError::LeagueNotFound)?;
    guard_deletable(&current)?;
    let mut transaction = pool.begin().await?;
    sqlx::query!(
        "DELETE FROM fantatt.leagues WHERE league_id = $1",
        league_id
    )
    .execute(&mut *transaction)
    .await?;
    audit::record(&mut transaction, deletion_entry(league_id, actor_id)).await?;
    transaction.commit().await?;
    Ok(())
}

/// The entry one league deletion appends.
fn deletion_entry<'a>(league_id: &'a str, actor_id: &'a str) -> AuditWrite<'a> {
    AuditWrite {
        actor_id,
        league_id,
        action: LEAGUE_DELETED,
        entity_type: "league",
        entity_id: league_id,
        payload: serde_json::json!({}),
    }
}

/// Refuses the deletion of a league that already runs.
fn guard_deletable(current: &LifecycleRow) -> Result<(), LeagueError> {
    let (state, _) = lifecycle_of(current)?;
    if state == DELETABLE_STATE {
        Ok(())
    } else {
        Err(LeagueError::NotDeletable {
            state: state.to_string(),
        })
    }
}

/// The entry one league creation appends.
fn creation_entry<'a>(league: &'a NewLeague<'_>, league_id: &'a str) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: league.owner_id,
        league_id,
        action: LEAGUE_CREATED,
        entity_type: "league",
        entity_id: league_id,
        payload: serde_json::json!({ "name": league.name, "slug": league.slug }),
    }
}

/// The entry one league update appends.
fn update_entry<'a>(league_id: &'a str, update: &'a LeagueUpdate<'_>) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: update.actor_id,
        league_id,
        action: LEAGUE_UPDATED,
        entity_type: "league",
        entity_id: league_id,
        payload: serde_json::json!({ "name": update.name, "slug": update.slug }),
    }
}

/// The entry one lifecycle move appends.
fn state_entry<'a>(transition: &'a LeagueTransition<'_>, from: LeagueState) -> AuditWrite<'a> {
    AuditWrite {
        actor_id: transition.actor_id,
        league_id: transition.league_id,
        action: LEAGUE_STATE_CHANGED,
        entity_type: "league",
        entity_id: transition.league_id,
        payload: serde_json::json!({ "from": from.to_string(), "to": transition.to }),
    }
}

/// The refusal a write answers: a taken slug is a conflict, everything else
/// stays a database failure.
fn slug_error(error: sqlx::Error, slug: &str) -> LeagueError {
    let taken = constraint_of(&error) == Some("leagues_slug_key");
    if taken {
        LeagueError::SlugTaken {
            slug: slug.to_owned(),
        }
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

/// Refuses a calendar naming a competition the database never ingested.
async fn check_competitions(pool: &PgPool, competitions: &[String]) -> Result<(), LeagueError> {
    let listed = sqlx::query_scalar!(
        "SELECT competition_id FROM fantatt.competitions WHERE competition_id = ANY($1)",
        competitions
    )
    .fetch_all(pool)
    .await?;
    let unknown = competitions
        .iter()
        .find(|competition| !listed.iter().any(|row| row == *competition));
    match unknown {
        Some(competition) => Err(LeagueError::UnknownCompetition {
            competition: competition.clone(),
        }),
        None => Ok(()),
    }
}

async fn insert_league(
    transaction: &mut Transaction<'_, Postgres>,
    league: &NewLeague<'_>,
    resell_day: u8,
) -> Result<String, sqlx::Error> {
    let league_id = prefixed_id("lg");
    sqlx::query!("INSERT INTO fantatt.leagues (league_id, name, slug, owner_id, season_year, ownership_mode, budget_currency, budget_minor, competitions, resell_day_of_month, settings) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)", league_id, league.name, league.slug, league.owner_id, league.season_year, league.ownership_mode, league.starting_budget.currency(), league.starting_budget.minor_units() as i64, league.competitions, resell_day as i32, settings_document(&league.settings))
        .execute(&mut **transaction)
        .await?;
    Ok(league_id)
}

/// why: the membership id derives from the league and its owner, so a retry
/// of the same creation upserts the owner's row instead of forking history.
async fn insert_owner(
    transaction: &mut Transaction<'_, Postgres>,
    league: &NewLeague<'_>,
    league_id: &str,
) -> Result<(), LeagueError> {
    let membership_id = deterministic_id("mbr", &[league_id, league.owner_id]);
    sqlx::query!("INSERT INTO fantatt.memberships (membership_id, league_id, user_id, role, state, remaining_currency, remaining_minor) VALUES ($1, $2, $3, 'LEAGUE_ADMIN', 'ACTIVE', $4, $5)", membership_id, league_id, league.owner_id, league.starting_budget.currency(), league.starting_budget.minor_units() as i64)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// The settings values that carry no column of their own.
fn settings_document(settings: &LeagueSettingsSpec) -> serde_json::Value {
    serde_json::json!({
        "rosterLockMode": settings.roster_lock_mode,
        "lockDeadlineHour": settings.lock_deadline_hour,
        "allowWeekOne": settings.allow_week_one,
        "benchSubstitution": settings.bench_substitution,
    })
}

/// Reads one league's stored lifecycle.
async fn lifecycle<'a, E>(executor: E, league_id: &str) -> Result<Option<LifecycleRow>, LeagueError>
where
    E: sqlx::Executor<'a, Database = sqlx::Postgres>,
{
    let row = sqlx::query_as!(
        LifecycleRow,
        "SELECT state, ownership_mode FROM fantatt.leagues WHERE league_id = $1",
        league_id
    )
    .fetch_optional(executor)
    .await?;
    Ok(row)
}

/// Reads the lifecycle the stored spellings name, inside a transaction.
pub(super) async fn lifecycle_in(
    transaction: &mut Transaction<'_, Postgres>,
    league_id: &str,
) -> Result<Option<(LeagueState, OwnershipMode)>, LeagueError> {
    let row = lifecycle(&mut **transaction, league_id).await?;
    match row {
        Some(row) => Ok(Some(lifecycle_of(&row)?)),
        None => Ok(None),
    }
}

/// The lifecycle the stored spellings name.
fn lifecycle_of(row: &LifecycleRow) -> Result<(LeagueState, OwnershipMode), LeagueError> {
    let corrupt = || LeagueError::CorruptLifecycle {
        state: row.state.clone(),
        mode: row.ownership_mode.clone(),
    };
    let state = LeagueState::from_db_str(&row.state).ok_or_else(corrupt)?;
    let mode = OwnershipMode::from_db_str(&row.ownership_mode).ok_or_else(corrupt)?;
    Ok((state, mode))
}

/// The starting budget one league grants its members.
pub(super) async fn league_budget<'a, E>(executor: E, league_id: &str) -> Result<Money, LeagueError>
where
    E: sqlx::Executor<'a, Database = sqlx::Postgres>,
{
    let row = sqlx::query!("SELECT budget_currency AS \"budget_currency!\", budget_minor FROM fantatt.leagues WHERE league_id = $1", league_id)
        .fetch_one(executor)
        .await?;
    let currency = row.budget_currency.trim().to_owned();
    Money::new(&currency, row.budget_minor.max(0) as u64)
        .map_err(|_| LeagueError::UnknownBudget { currency })
}
