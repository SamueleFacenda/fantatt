//! The facts a cost document states, read from the read model: the league and
//! its budget, the pool's players with their rating and active tier, the
//! window aggregates of the last five matchdays, and the rival ownership an
//! exclusive league carries (docs/24-cost-index.md §7).

use std::collections::{BTreeMap, HashMap, HashSet};

use sqlx::PgPool;

/// The provisional rating a player without an asserted rating plays on.
const PROVISIONAL_RATING: i32 = 2000;

/// The tier order of the entry tier (D2) a player without an appearance carries.
const ENTRY_TIER_ORDER: i64 = 5;

/// The neutral floors an empty window carries.
const NEUTRAL_OPPONENT_RATING: i64 = 1000;
const NEUTRAL_TIER_ORDER: f64 = 1.0;
const NEUTRAL_RATE: f64 = 0.0;

/// The share ceiling the counts normalize over: a count above it saturates.
const SHARE_CEILING: i64 = 10;

/// How many matchdays the window holds.
const WINDOW_MATCHDAYS: i64 = 5;

/// One player's cost inputs, as the document states them.
#[derive(Debug, PartialEq)]
pub struct CostInput {
    pub player_id: String,
    pub rating: i64,
    pub tier_order: i64,
    pub win_rate: f64,
    pub average_opponent_rating: i64,
    pub average_opponent_tier_order: f64,
    pub availability: f64,
    pub alternatives: i64,
    pub rivals: i64,
}

/// One league as the recompute reads it.
#[derive(Debug, PartialEq)]
pub struct League {
    pub budget_minor: i64,
    pub exclusive: bool,
}

/// One pool row: the player, its latest rating, and its active tier.
struct PoolRow {
    player_id: String,
    rating: Option<i32>,
    tier: Option<String>,
}

/// The window aggregates of one player's last five matchdays.
#[derive(Debug, PartialEq)]
struct WindowRow {
    win_rate: f64,
    average_opponent_rating: i64,
    average_opponent_tier_order: f64,
    availability: f64,
}

/// The neutral window a player without appearances carries.
const NEUTRAL_WINDOW: WindowRow = WindowRow {
    win_rate: NEUTRAL_RATE,
    average_opponent_rating: NEUTRAL_OPPONENT_RATING,
    average_opponent_tier_order: NEUTRAL_TIER_ORDER,
    availability: NEUTRAL_RATE,
};

/// The reads one pool assembles against.
struct Context<'a> {
    windows: &'a HashMap<String, WindowRow>,
    owned: &'a HashMap<String, HashSet<String>>,
    tiers: BTreeMap<i64, i64>,
    exclusive: bool,
}

/// The pool: every player, its latest rating, and its active tier.
async fn read_pool(pool: &PgPool) -> Result<Vec<PoolRow>, sqlx::Error> {
    let rows = sqlx::query!("SELECT p.player_id AS \"player_id!\", (SELECT r.value FROM fantatt.player_ratings r WHERE r.player_id = p.player_id ORDER BY r.as_of DESC, r.asserted_at DESC LIMIT 1) AS \"rating?\", (SELECT c.division_tier FROM fantatt.appearances a JOIN fantatt.matchdays md ON md.matchday_id = a.matchday_id JOIN fantatt.competitions c ON c.competition_id = md.competition_id WHERE a.player_id = p.player_id ORDER BY md.scheduled_date DESC NULLS LAST, md.matchday_id DESC LIMIT 1) AS \"tier?\" FROM fantatt.players p ORDER BY p.player_id")
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| PoolRow {
            player_id: row.player_id,
            rating: row.rating,
            tier: row.tier,
        })
        .collect())
}

/// The window aggregates of each player's last matchdays. why: the ratios are
/// exact rationals divided once and rounded, so the same rows state the same
/// document however the division orders.
async fn read_windows(pool: &PgPool) -> Result<HashMap<String, WindowRow>, sqlx::Error> {
    let rows = sqlx::query!("WITH ranked AS (SELECT a.player_id, a.played, a.outcome, a.opponent_rating, CASE c.division_tier WHEN 'B2' THEN 1 WHEN 'C1' THEN 2 WHEN 'C2' THEN 3 WHEN 'D1' THEN 4 ELSE 5 END AS tier_order, row_number() OVER (PARTITION BY a.player_id ORDER BY md.scheduled_date DESC NULLS LAST, a.appearance_id DESC) AS recency FROM fantatt.appearances a JOIN fantatt.matchdays md ON md.matchday_id = a.matchday_id JOIN fantatt.competitions c ON c.competition_id = md.competition_id) SELECT player_id AS \"player_id!\", round(sum(CASE WHEN played AND outcome = 'WIN' THEN 1 ELSE 0 END)::numeric / count(*)::numeric, 6)::float8 AS \"win_rate!\", round(coalesce(avg(opponent_rating) FILTER (WHERE opponent_rating IS NOT NULL), 1000))::bigint AS \"average_opponent_rating!\", round(avg(tier_order), 1)::float8 AS \"average_opponent_tier_order!\", round(sum(CASE WHEN played THEN 1 ELSE 0 END)::numeric / count(*)::numeric, 6)::float8 AS \"availability!\" FROM ranked WHERE recency <= $1 GROUP BY player_id", WINDOW_MATCHDAYS)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let window = WindowRow {
                win_rate: row.win_rate,
                average_opponent_rating: row.average_opponent_rating,
                average_opponent_tier_order: row.average_opponent_tier_order,
                availability: row.availability,
            };
            (row.player_id, window)
        })
        .collect())
}

/// The players an exclusive league's squads own, by tier. why: a shared league
/// carries no rival ownership — its managers may roster the same player — so
/// the ownership is read only where ownership is exclusive.
async fn read_owned(
    pool: &PgPool,
    league_id: &str,
    exclusive: bool,
) -> Result<HashMap<String, HashSet<String>>, sqlx::Error> {
    if !exclusive {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query!("SELECT sl.tier AS \"tier!\", sl.player_id AS \"player_id!\" FROM fantatt.slots sl JOIN fantatt.squads sq ON sq.squad_id = sl.squad_id WHERE sq.league_id = $1 AND sl.player_id IS NOT NULL", league_id)
        .fetch_all(pool)
        .await?;
    let mut owned: HashMap<String, HashSet<String>> = HashMap::new();
    for row in rows {
        owned.entry(row.tier).or_default().insert(row.player_id);
    }
    Ok(owned)
}

/// The tier order each division carries: B2 is the highest tier and order 1.
fn tier_order(tier: &str) -> i64 {
    match tier {
        "B2" => 1,
        "C1" => 2,
        "C2" => 3,
        "D1" => 4,
        _ => 5,
    }
}

/// The division name of a tier order.
fn tier_name(tier: i64) -> Option<&'static str> {
    match tier {
        1 => Some("B2"),
        2 => Some("C1"),
        3 => Some("C2"),
        4 => Some("D1"),
        5 => Some("D2"),
        _ => None,
    }
}

/// Reads one league; `None` when the league does not exist.
pub async fn read_league(pool: &PgPool, league_id: &str) -> Result<Option<League>, sqlx::Error> {
    let row = sqlx::query!(
        "SELECT budget_minor, ownership_mode
         FROM fantatt.leagues
         WHERE league_id = $1",
        league_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|row| League {
        budget_minor: row.budget_minor,
        exclusive: row.ownership_mode == "EXCLUSIVE",
    }))
}

/// Reads every player of the pool with the facts the model names: the latest
/// rating, the active tier, the window aggregates, the same-tier alternatives,
/// and the rival ownership of an exclusive league.
pub async fn read_players(
    pool: &PgPool,
    league_id: &str,
    league: &League,
) -> Result<Vec<CostInput>, sqlx::Error> {
    let rows = read_pool(pool).await?;
    let windows = read_windows(pool).await?;
    let owned = read_owned(pool, league_id, league.exclusive).await?;
    let tiers = count_tiers(&rows);
    let context = Context {
        windows: &windows,
        owned: &owned,
        tiers,
        exclusive: league.exclusive,
    };
    Ok(assemble(&rows, &context))
}

/// How many pool players carry each tier.
fn count_tiers(pool_rows: &[PoolRow]) -> BTreeMap<i64, i64> {
    let mut counts: BTreeMap<i64, i64> = BTreeMap::new();
    for row in pool_rows {
        let order = row.tier.as_deref().map_or(ENTRY_TIER_ORDER, tier_order);
        *counts.entry(order).or_insert(0) += 1;
    }
    counts
}

/// The inputs the pool rows and the reads state, in pool order.
fn assemble(rows: &[PoolRow], context: &Context<'_>) -> Vec<CostInput> {
    rows.iter().map(|row| input(row, context)).collect()
}

/// One player's inputs, each fact the row, the window, and the reads state.
fn input(row: &PoolRow, context: &Context<'_>) -> CostInput {
    let tier = row.tier.as_deref().map_or(ENTRY_TIER_ORDER, tier_order);
    let window = context
        .windows
        .get(&row.player_id)
        .unwrap_or(&NEUTRAL_WINDOW);
    CostInput {
        player_id: row.player_id.clone(),
        rating: row.rating.map_or(i64::from(PROVISIONAL_RATING), i64::from),
        tier_order: tier,
        win_rate: window.win_rate,
        average_opponent_rating: window.average_opponent_rating,
        average_opponent_tier_order: window.average_opponent_tier_order,
        availability: window.availability,
        alternatives: alternatives_at(&context.tiers, tier),
        rivals: rivals_at(context, tier, &row.player_id),
    }
}

/// The pool players at the tier, other than the priced player, saturated at the
/// ceiling.
fn alternatives_at(tiers: &BTreeMap<i64, i64>, tier: i64) -> i64 {
    tiers
        .get(&tier)
        .map_or(0, |count| count - 1)
        .min(SHARE_CEILING)
}

/// The players rival squads own at the tier, other than the priced player,
/// saturated at the ceiling.
fn rivals_at(context: &Context<'_>, tier: i64, player_id: &str) -> i64 {
    if !context.exclusive {
        return 0;
    }
    let Some(tier) = tier_name(tier) else {
        return 0;
    };
    context
        .owned
        .get(tier)
        .map(|players| players.iter().filter(|id| id.as_str() != player_id).count() as i64)
        .unwrap_or(0)
        .min(SHARE_CEILING)
}
