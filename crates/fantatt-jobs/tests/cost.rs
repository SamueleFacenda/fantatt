//! Database-backed cost index tests (goal G2.3): the recompute prices the
//! seeded pool from the read model, a second recompute republishes the same
//! rows with the same stored values, every published row names the ruleset
//! version that produced it, an exclusive league counts the rivals at a tier,
//! and the worker drains a queued recompute.

use fantatt_ingest::conditional::CacheValidators;
use fantatt_ingest::discover::{PageReply, PageSource};
use fantatt_ingest::uri::Uri;
use fantatt_jobs::cost;
use fantatt_jobs::discovery::{MatchRow, MatchdayRecord, RatingSeed, SeedStore, derive_matchday};
use fantatt_jobs::ids::deterministic_ulid;
use fantatt_jobs::store::{NewJob, Store};
use fantatt_jobs::worker;
use fantatt_test_support::TestDatabase;
use serde_json::json;
use sqlx::PgPool;
use time::Date;

const REGION: &str = "FITET";
const TIER: &str = "C1";
const SEASON: i32 = 41;

/// The priced player of the worked example, rated 4070 in C1.
const PRICED: &str = "Puppo Andrea";

/// The stored cost the model derives for `PRICED` in a shared league with a
/// 1000 budget: the composite 0.666875 prices 666.875 (docs/24-cost-index.md).
const PRICED_COST: i64 = 6668750;

/// The stored cost the exclusive rival adds: the composite 0.681875 prices
/// 681.875.
const SCARCE_COST: i64 = 6818750;

/// The lost singles player, rated 4847 in C1: the composite 0.6154375 prices
/// 615.4375.
const UNGUARDED_COST: i64 = 6154375;

fn competition(name: &str) -> fantatt_jobs::discovery::CompetitionSeed {
    fantatt_jobs::discovery::CompetitionSeed {
        kind: "CHAMPIONSHIP".to_owned(),
        region: REGION.to_owned(),
        season_year: SEASON,
        division_tier: TIER.to_owned(),
        name: name.to_owned(),
        gender_band: "MIXED".to_owned(),
        source_uri: None,
    }
}

fn rows() -> Vec<MatchRow> {
    vec![
        MatchRow {
            ordinal: 1,
            home_players: vec!["Puppo Andrea".to_owned()],
            away_players: vec!["Kozul Deni".to_owned()],
            sets: vec![(5, 11), (11, 9), (11, 7), (9, 11), (11, 8)],
        },
        MatchRow {
            ordinal: 2,
            home_players: vec!["Motta Lodovica".to_owned()],
            away_players: vec!["Rizzo Alessandro".to_owned()],
            sets: vec![(11, 6), (11, 8)],
        },
        MatchRow {
            ordinal: 3,
            home_players: vec!["Gacina Andrej".to_owned()],
            away_players: vec!["Abusev Artur".to_owned()],
            sets: vec![(11, 6), (5, 11), (9, 11)],
        },
    ]
}

fn record() -> MatchdayRecord {
    MatchdayRecord {
        competition: competition("Serie A/1 Gir.U"),
        home_team: "TENNISTAVOLO SASSARI".to_owned(),
        away_team: "ASD MURAVERA TT".to_owned(),
        matchday: fantatt_jobs::discovery::MatchdaySeed {
            number: 1,
            scheduled_date: Date::from_calendar_date(2026, time::Month::September, 26).ok(),
            status: "COMPLETE".to_owned(),
            source_uri: None,
        },
        team_score: Some((2, 1)),
        rows: rows(),
        players: players(),
    }
}

/// The players the referto names, as the seed reads them.
fn players() -> Vec<fantatt_jobs::discovery::PlayerSeed> {
    [
        ("Puppo Andrea", "MALE"),
        ("Kozul Deni", "MALE"),
        ("Motta Lodovica", "FEMALE"),
        ("Rizzo Alessandro", "MALE"),
        ("Gacina Andrej", "MALE"),
        ("Abusev Artur", "MALE"),
    ]
    .iter()
    .map(|(name, gender)| fantatt_jobs::discovery::PlayerSeed {
        name: (*name).to_owned(),
        fitet_person_id: None,
        gender: Some((*gender).to_owned()),
    })
    .collect()
}

/// The rating every pool player carries, one day before the matchday.
fn ratings() -> Vec<RatingSeed> {
    [
        ("Puppo Andrea", 4070),
        ("Kozul Deni", 4847),
        ("Motta Lodovica", 4100),
        ("Rizzo Alessandro", 3900),
        ("Gacina Andrej", 4050),
        ("Abusev Artur", 4200),
    ]
    .iter()
    .map(|(name, value)| RatingSeed {
        player: (*name).to_owned(),
        value: *value,
        as_of: Date::from_calendar_date(2026, time::Month::September, 1)
            .expect("a valid rating day"),
        source: "classifica".to_owned(),
        confidence: "HIGH".to_owned(),
    })
    .collect()
}

/// One league with its owner and a 1000 budget in minor units.
async fn seed_league(pool: &PgPool, tag: &str, exclusive: bool) -> String {
    let owner = insert_user(pool, tag, "owner").await;
    let league = format!("lg_{}", deterministic_ulid(&[tag, "league"]));
    sqlx::query!("INSERT INTO fantatt.leagues (league_id, name, slug, owner_id, season_year, ownership_mode, budget_minor) VALUES ($1, $2, $3, $4, $5, $6, $7)",
        league,
        format!("League {tag}"),
        format!("league-{tag}"),
        owner,
        SEASON,
        if exclusive { "EXCLUSIVE" } else { "SHARED" },
        100_000_i64
    )
    .execute(pool)
    .await
    .expect("the league exists");
    league
}

/// One user the foreign keys name.
async fn insert_user(pool: &PgPool, tag: &str, role: &str) -> String {
    let user = format!("usr_{}", deterministic_ulid(&[tag, role]));
    sqlx::query!(
        "INSERT INTO fantatt.users (user_id, email, display_name) VALUES ($1, $2, $3)",
        user,
        format!("{tag}-{role}@fantatt.example"),
        format!("The {role}")
    )
    .execute(pool)
    .await
    .expect("the user exists");
    user
}

/// One squad of one league, held by a manager of its own.
async fn insert_squad(pool: &PgPool, tag: &str, league_id: &str) -> String {
    let manager = insert_user(pool, tag, "manager").await;
    let squad = format!("sq_{}", deterministic_ulid(&[tag, "squad"]));
    sqlx::query!("INSERT INTO fantatt.squads (squad_id, league_id, manager_id, month_year) VALUES ($1, $2, $3, $4)",
        squad,
        league_id,
        manager,
        Date::from_calendar_date(2026, time::Month::December, 1).expect("a valid month")
    )
    .execute(pool)
    .await
    .expect("the squad exists");
    squad
}

/// One player held by one squad, at the tier.
async fn hold_player(pool: &PgPool, squad: &str, player: &str) {
    sqlx::query!("INSERT INTO fantatt.slots (slot_id, squad_id, tier, position, is_bench, player_id) VALUES ($1, $2, $3, 0, false, (SELECT player_id FROM fantatt.players WHERE full_name = $4))",
        deterministic_ulid(&[squad, player]),
        squad,
        TIER,
        player
    )
    .execute(pool)
    .await
    .expect("the slot holds the player");
}

/// The seeded instance: the league, the read model, and the ratings.
async fn seed(tag: &str, exclusive: bool) -> (TestDatabase, String) {
    let database = TestDatabase::new().await.expect("an ephemeral database");
    let league = seed_league(database.pool(), tag, exclusive).await;
    let store = SeedStore::new(database.pool().clone());
    store
        .seed_matchday(&derive_matchday(&record()))
        .await
        .expect("the matchday seeds");
    store
        .record_ratings(&ratings())
        .await
        .expect("the ratings record");
    (database, league)
}

/// One published row, by the player name it prices.
async fn published(pool: &PgPool, league_id: &str, name: &str) -> Option<(i64, String, String)> {
    let row = sqlx::query!(
        "SELECT c.cost_stored, c.ruleset_version, c.derivation_commit
         FROM fantatt.cost_index c
         JOIN fantatt.players p ON p.player_id = c.player_id
         WHERE p.full_name = $1 AND c.league_id = $2",
        name,
        league_id
    )
    .fetch_optional(pool)
    .await
    .expect("the row reads");
    row.map(|row| (row.cost_stored, row.ruleset_version, row.derivation_commit))
}

/// Every published row, ordered by player.
async fn every_row(pool: &PgPool, league_id: &str) -> Vec<(String, i64, String, String)> {
    sqlx::query!("SELECT p.full_name, c.cost_stored, c.ruleset_version, c.derivation_commit FROM fantatt.cost_index c JOIN fantatt.players p ON p.player_id = c.player_id WHERE c.league_id = $1 ORDER BY p.full_name", league_id)
        .fetch_all(pool)
        .await
        .expect("the rows read")
        .into_iter()
        .map(|row| (row.full_name, row.cost_stored, row.ruleset_version, row.derivation_commit))
        .collect()
}

/// A source no worker reaches: the queue carries a recompute, which fetches no
/// page.
struct NoPages;

#[async_trait::async_trait]
impl PageSource for NoPages {
    async fn page(
        &self,
        _url: &Uri,
        _validators: &CacheValidators,
    ) -> Result<PageReply, fantatt_ingest::FetchError> {
        Ok(PageReply::Missing)
    }
}

#[tokio::test]
async fn a_recompute_prices_the_seeded_pool() {
    let (database, league) = seed("priced", false).await;
    let report = cost::recompute(database.pool(), &league)
        .await
        .expect("the recompute publishes");
    assert_eq!(report.published, 6, "one priced row per pool player");
    let (cost_stored, version, _commit) = published(database.pool(), &league, PRICED)
        .await
        .expect("the priced player is published");
    assert_eq!(cost_stored, PRICED_COST);
    let (unguarded, _, _) = published(database.pool(), &league, "Kozul Deni")
        .await
        .expect("the lost singles player is published");
    assert_eq!(unguarded, UNGUARDED_COST);
    assert_eq!(
        version.len(),
        64,
        "the ruleset version is a digest: {version}"
    );
}

#[tokio::test]
async fn a_second_recompute_republishes_the_same_rows() {
    let (database, league) = seed("idempotent", false).await;
    let first = cost::recompute(database.pool(), &league)
        .await
        .expect("the first recompute publishes");
    let published_first = every_row(database.pool(), &league).await;
    let second = cost::recompute(database.pool(), &league)
        .await
        .expect("the second recompute publishes");
    let published_second = every_row(database.pool(), &league).await;
    assert_eq!(published_first, published_second, "the republish is stable");
    assert_eq!(first.published, second.published);
    assert_eq!(
        first.ruleset_version, second.ruleset_version,
        "the same rules decide the same prices"
    );
}

#[tokio::test]
async fn every_published_row_names_the_ruleset_version() {
    let (database, league) = seed("versioned", false).await;
    let report = cost::recompute(database.pool(), &league)
        .await
        .expect("the recompute publishes");
    let rows = every_row(database.pool(), &league).await;
    assert_eq!(rows.len(), 6);
    for (_name, _cost, version, commit) in rows {
        assert_eq!(version, report.ruleset_version);
        assert_eq!(
            commit.len(),
            64,
            "the derivation commit is a digest: {commit}"
        );
    }
}

#[tokio::test]
async fn an_exclusive_league_prices_the_rivals_at_the_tier() {
    let (database, league) = seed("exclusive", true).await;
    let squad = insert_squad(database.pool(), "exclusive", &league).await;
    hold_player(database.pool(), &squad, "Kozul Deni").await;
    cost::recompute(database.pool(), &league)
        .await
        .expect("the recompute publishes");
    let (priced, _, _) = published(database.pool(), &league, PRICED)
        .await
        .expect("priced");
    assert_eq!(priced, SCARCE_COST, "one rival at the tier lifts the price");
    let (owned, _, _) = published(database.pool(), &league, "Kozul Deni")
        .await
        .expect("owned");
    assert_eq!(owned, UNGUARDED_COST, "the owned player prices as before");
}

#[tokio::test]
async fn the_worker_drains_a_queued_recompute() {
    let (database, league) = seed("queued", false).await;
    let store = Store::new(database.pool().clone());
    let job = NewJob {
        job_type: cost::JOB_TYPE.to_owned(),
        source_id: league.clone(),
        payload: json!({ "league_id": league }),
    };
    let queued = store.enqueue(&job).await.expect("the job queues");
    assert!(queued, "the recompute queues");
    let drained = worker::drain_once(&store, &NoPages)
        .await
        .expect("the worker drains");
    assert!(drained, "the worker claims the job");
    assert_eq!(
        every_row(database.pool(), &league).await.len(),
        6,
        "the drained job publishes"
    );
}
