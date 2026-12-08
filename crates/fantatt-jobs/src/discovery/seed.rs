//! The seed writes: one derived matchday into the read tables, idempotently.
//!
//! Every id derives from the content it addresses, so seeding the same
//! recorded matchday twice upserts one row set instead of forking its
//! history: the competitions, teams, matchdays, ties, and appearances of a
//! re-recorded page refresh in place. The player identities follow
//! fantatt-core's name normalisation and the FITET person id where a surface
//! names one; a player no recorded surface states a gender for carries the
//! absence (docs/06-data-pipeline.md §2), which migration
//! 202612070001_player_gender_nullable allows.

use std::collections::HashMap;

use sqlx::{PgPool, Postgres, Transaction};
use time::Date;

use crate::discovery::error::DiscoveryError;
use crate::ids::{deterministic_id, deterministic_ulid};

/// One competition row the seed writes.
#[derive(Debug, Clone)]
pub struct CompetitionSeed {
    pub kind: String,
    pub region: String,
    pub season_year: i32,
    pub division_tier: String,
    pub name: String,
    pub gender_band: String,
    pub source_uri: Option<String>,
}

/// One player row the seed writes.
#[derive(Debug, Clone)]
pub struct PlayerSeed {
    /// The normalised full name (fantatt-core::identity::normalise_name).
    pub name: String,
    /// The FITET person id a classification or detail surface names.
    pub fitet_person_id: Option<String>,
    /// The gender a ranking section or athlete sheet states.
    pub gender: Option<String>,
}

/// One matchday row the seed writes.
#[derive(Debug, Clone)]
pub struct MatchdaySeed {
    pub number: i32,
    pub scheduled_date: Option<Date>,
    pub status: String,
    pub source_uri: Option<String>,
}

/// One tie row the seed writes, with the calendar's team scores when the
/// recorded calendar states them.
#[derive(Debug, Clone)]
pub struct TieSeed {
    pub ordinal: u32,
    pub home_team: String,
    pub away_team: String,
    pub home_score: Option<i32>,
    pub away_score: Option<i32>,
    pub format: String,
}

/// The scoring inputs one appearance carries beside its result: the flags
/// docs/05-scoring-spec.md §8 multiplies and adds, each derived where the
/// derive module states.
#[derive(Debug, Clone)]
pub struct ScoringInputs {
    pub is_decider: bool,
    pub is_comeback: bool,
    pub is_away: bool,
    pub is_team_win: bool,
    pub is_doublet: bool,
}

/// One appearance row the seed writes: the inputs the scoring engine consumes
/// (docs/05-scoring-spec.md §8), each derived where the derive module states.
#[derive(Debug, Clone)]
pub struct AppearanceSeed {
    pub side: Side,
    pub kind: String,
    pub player: String,
    pub partner: Option<String>,
    pub opponent: Option<String>,
    pub played: bool,
    pub outcome: Option<String>,
    pub sets_won: i32,
    pub sets_lost: i32,
    pub scoreline: serde_json::Value,
    pub inputs: ScoringInputs,
}

/// One rating row the seed writes for a player a classification page states.
#[derive(Debug, Clone)]
pub struct RatingSeed {
    pub player: String,
    pub value: i32,
    pub as_of: Date,
    pub source: String,
    pub confidence: String,
}

/// One matchday derived into the rows the read model stores.
#[derive(Debug, Clone)]
pub struct DerivedMatchday {
    pub competition: CompetitionSeed,
    pub teams: Vec<String>,
    pub matchday: MatchdaySeed,
    pub ties: Vec<DerivedTie>,
    pub players: Vec<PlayerSeed>,
}

/// One tie of a derived matchday, with the appearances each side plays.
#[derive(Debug, Clone)]
pub struct DerivedTie {
    pub tie: TieSeed,
    pub appearances: Vec<AppearanceSeed>,
}

/// Which society of the referto a tie side belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Home,
    Away,
}

impl Side {
    /// The label the deterministic appearance ids carry.
    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Away => "away",
        }
    }

    /// The society this side plays against.
    pub fn opponent(self) -> Self {
        match self {
            Self::Home => Self::Away,
            Self::Away => Self::Home,
        }
    }

    /// True when this side plays at the visiting society of the referto.
    pub fn is_away(self) -> bool {
        matches!(self, Self::Away)
    }
}

/// What one seeded matchday wrote, counted for the caller's report.
#[derive(Debug, Clone)]
pub struct SeededMatchday {
    pub competition_id: String,
    pub matchday_id: String,
    pub ties: usize,
    pub appearances: usize,
}

/// The idempotent write side of the read model.
pub struct SeedStore {
    pool: PgPool,
}

impl SeedStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Writes one matchday and everything it names, in one transaction.
    pub async fn seed_matchday(
        &self,
        derived: &DerivedMatchday,
    ) -> Result<SeededMatchday, DiscoveryError> {
        let mut transaction = self.pool.begin().await?;
        let seeded = seed_rows(&mut transaction, derived).await?;
        transaction.commit().await?;
        Ok(seeded)
    }

    /// Writes the ratings one classification snapshot states, upserting each
    /// player so a re-recorded page refreshes instead of duplicating.
    pub async fn record_ratings(&self, rows: &[RatingSeed]) -> Result<(), DiscoveryError> {
        let mut transaction = self.pool.begin().await?;
        for row in rows {
            let player = PlayerSeed {
                name: row.player.clone(),
                fitet_person_id: None,
                gender: None,
            };
            let player_id = ensure_player(&mut transaction, &player).await?;
            write_rating(&mut transaction, &player_id, row).await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}

/// The rows one matchday seeds, in the order their foreign keys resolve:
/// competition, teams, players, matchday, then the ties and appearances.
async fn seed_rows(
    transaction: &mut Transaction<'_, Postgres>,
    derived: &DerivedMatchday,
) -> Result<SeededMatchday, DiscoveryError> {
    let competition = write_competition(transaction, &derived.competition).await?;
    let teams = write_teams(transaction, &competition, derived).await?;
    let players = write_players(transaction, &derived.players).await?;
    let matchday = write_matchday(transaction, &competition, &derived.matchday).await?;
    let write = WriteTies {
        matchday_id: &matchday,
        teams: &teams,
        players: &players,
        ties: &derived.ties,
    };
    let counts = write_ties(transaction, &write).await?;
    Ok(SeededMatchday {
        competition_id: competition,
        matchday_id: matchday,
        ties: counts.ties,
        appearances: counts.appearances,
    })
}

/// The ties one seeded matchday writes: the ids every appearance joins on and
/// the rows themselves.
struct WriteTies<'a> {
    matchday_id: &'a str,
    teams: &'a HashMap<String, String>,
    players: &'a HashMap<String, String>,
    ties: &'a [DerivedTie],
}

/// The counts one write_ties call reports.
struct WriteCounts {
    ties: usize,
    appearances: usize,
}

async fn write_competition(
    transaction: &mut Transaction<'_, Postgres>,
    seed: &CompetitionSeed,
) -> Result<String, DiscoveryError> {
    let competition_id = competition_id(seed);
    sqlx::query!("INSERT INTO fantatt.competitions (competition_id, kind, region, season_year, division_tier, name, gender_band, source_uri) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (region, season_year, division_tier, name) DO UPDATE SET kind = EXCLUDED.kind, gender_band = EXCLUDED.gender_band, source_uri = EXCLUDED.source_uri, updated_at = now()",
        competition_id,
        seed.kind,
        seed.region,
        seed.season_year,
        seed.division_tier,
        seed.name,
        seed.gender_band,
        seed.source_uri
    )
    .execute(&mut **transaction)
    .await?;
    Ok(competition_id)
}

/// The competition id the content addresses: the region, season, tier, and
/// name the natural key states.
fn competition_id(seed: &CompetitionSeed) -> String {
    deterministic_id(
        "cmp",
        &[
            &seed.region,
            &seed.season_year.to_string(),
            &seed.division_tier,
            &seed.name,
        ],
    )
}

/// The team rows one competition names, mapped by society name.
async fn write_teams(
    transaction: &mut Transaction<'_, Postgres>,
    competition_id: &str,
    derived: &DerivedMatchday,
) -> Result<HashMap<String, String>, DiscoveryError> {
    let mut team_ids = HashMap::new();
    for team in &derived.teams {
        let write = TeamWrite {
            competition_id,
            season_year: derived.competition.season_year,
            name: team,
        };
        team_ids.insert(team.clone(), write_team(transaction, write).await?);
    }
    Ok(team_ids)
}

/// One team row as the seed writes it.
struct TeamWrite<'a> {
    competition_id: &'a str,
    season_year: i32,
    name: &'a str,
}

async fn write_team(
    transaction: &mut Transaction<'_, Postgres>,
    write: TeamWrite<'_>,
) -> Result<String, DiscoveryError> {
    let team_id = deterministic_id(
        "team",
        &[
            write.competition_id,
            &write.season_year.to_string(),
            write.name,
        ],
    );
    sqlx::query!("INSERT INTO fantatt.teams (team_id, competition_id, name, season_year) VALUES ($1, $2, $3, $4) ON CONFLICT (competition_id, season_year, name) DO UPDATE SET name = EXCLUDED.name RETURNING team_id",
        team_id,
        write.competition_id,
        write.name,
        write.season_year
    )
    .fetch_one(&mut **transaction)
    .await?;
    Ok(team_id)
}

/// The player rows one matchday names, mapped by normalised name.
async fn write_players(
    transaction: &mut Transaction<'_, Postgres>,
    players: &[PlayerSeed],
) -> Result<HashMap<String, String>, DiscoveryError> {
    let mut player_ids = HashMap::new();
    for player in players {
        let player_id = ensure_player(transaction, player).await?;
        player_ids.insert(player.name.clone(), player_id);
    }
    Ok(player_ids)
}

async fn ensure_player(
    transaction: &mut Transaction<'_, Postgres>,
    player: &PlayerSeed,
) -> Result<String, DiscoveryError> {
    let player_id = player_id(player);
    sqlx::query!("INSERT INTO fantatt.players (player_id, fitet_person_id, full_name, gender, provisional) VALUES ($1, $2, $3, $4, false) ON CONFLICT (player_id) DO UPDATE SET full_name = EXCLUDED.full_name, fitet_person_id = COALESCE(EXCLUDED.fitet_person_id, fantatt.players.fitet_person_id), gender = COALESCE(EXCLUDED.gender, fantatt.players.gender), updated_at = now()",
        player_id,
        player.fitet_person_id,
        player.name,
        player.gender
    )
    .execute(&mut **transaction)
    .await?;
    Ok(player_id)
}

/// why: the FITET person id names one athlete across surfaces, so it
/// addresses the row when a surface states it; a player only a referto names
/// falls back to the normalised name, where homonyms merge into one identity.
fn player_id(player: &PlayerSeed) -> String {
    match player.fitet_person_id.as_deref() {
        Some(person) => deterministic_id("plr", &["fitet", person]),
        None => deterministic_id("plr", &["name", &player.name]),
    }
}

async fn write_matchday(
    transaction: &mut Transaction<'_, Postgres>,
    competition_id: &str,
    seed: &MatchdaySeed,
) -> Result<String, DiscoveryError> {
    let matchday_id = deterministic_id("md", &[competition_id, &seed.number.to_string()]);
    sqlx::query!("INSERT INTO fantatt.matchdays (matchday_id, competition_id, number, scheduled_date, status, source_uri) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (competition_id, number) DO UPDATE SET scheduled_date = EXCLUDED.scheduled_date, status = EXCLUDED.status, source_uri = EXCLUDED.source_uri, updated_at = now()",
        matchday_id,
        competition_id,
        seed.number,
        seed.scheduled_date,
        seed.status,
        seed.source_uri
    )
    .execute(&mut **transaction)
    .await?;
    Ok(matchday_id)
}

/// Every tie of the matchday beside its appearances.
async fn write_ties(
    transaction: &mut Transaction<'_, Postgres>,
    write: &WriteTies<'_>,
) -> Result<WriteCounts, DiscoveryError> {
    let mut appearances = 0;
    for tie in write.ties {
        let tie_id = write_tie(transaction, write, &tie.tie).await?;
        let rows = AppearanceRows {
            write,
            tie_id: &tie_id,
            tie,
        };
        appearances += write_appearances(transaction, &rows).await?;
    }
    Ok(WriteCounts {
        ties: write.ties.len(),
        appearances,
    })
}

/// The tie one match of the matchday writes, beside the ids its appearances
/// join on.
struct AppearanceRows<'a> {
    write: &'a WriteTies<'a>,
    tie_id: &'a str,
    tie: &'a DerivedTie,
}

async fn write_tie(
    transaction: &mut Transaction<'_, Postgres>,
    write: &WriteTies<'_>,
    tie: &TieSeed,
) -> Result<String, DiscoveryError> {
    let tie_id = deterministic_id("tie", &[write.matchday_id, &tie.ordinal.to_string()]);
    sqlx::query!("INSERT INTO fantatt.ties (tie_id, matchday_id, home_team_id, away_team_id, home_score, away_score, winner_team_id, format) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (tie_id) DO UPDATE SET home_score = EXCLUDED.home_score, away_score = EXCLUDED.away_score, winner_team_id = EXCLUDED.winner_team_id, format = EXCLUDED.format, updated_at = now()",
        tie_id,
        write.matchday_id,
        write.teams.get(&tie.home_team),
        write.teams.get(&tie.away_team),
        tie.home_score,
        tie.away_score,
        tie_winner(tie, write.teams),
        tie.format
    )
    .execute(&mut **transaction)
    .await?;
    Ok(tie_id)
}

/// The society the calendar's team score gives the match to.
fn tie_winner(tie: &TieSeed, teams: &HashMap<String, String>) -> Option<String> {
    let (home, away) = (tie.home_score?, tie.away_score?);
    if home == away {
        return None;
    }
    let team = if home > away {
        &tie.home_team
    } else {
        &tie.away_team
    };
    teams.get(team).cloned()
}

/// Every appearance of one tie.
async fn write_appearances(
    transaction: &mut Transaction<'_, Postgres>,
    rows: &AppearanceRows<'_>,
) -> Result<usize, DiscoveryError> {
    for appearance in &rows.tie.appearances {
        write_appearance(transaction, rows, appearance).await?;
    }
    Ok(rows.tie.appearances.len())
}

/// why: one insert maps one schema row, so the column list and the value list
/// stay one correspondence the reader checks by eye.
#[allow(clippy::too_many_lines)]
async fn write_appearance(
    transaction: &mut Transaction<'_, Postgres>,
    rows: &AppearanceRows<'_>,
    appearance: &AppearanceSeed,
) -> Result<(), DiscoveryError> {
    let write = rows.write;
    let player = write
        .players
        .get(&appearance.player)
        .cloned()
        .ok_or_else(|| missing_player(&appearance.player))?;
    let partner = appearance
        .partner
        .as_deref()
        .and_then(|name| lookup(write, name));
    let opponent = appearance
        .opponent
        .as_deref()
        .and_then(|name| lookup(write, name));
    sqlx::query!("INSERT INTO fantatt.appearances (appearance_id, tie_id, matchday_id, player_id, kind, partner_id, opponent_id, opponent_rating, played, outcome, sets_won, sets_lost, scoreline, is_decider, is_comeback, is_away, is_team_win, is_doublet) VALUES ($1, $2, $3, $4, $5, $6, $7, NULL, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17) ON CONFLICT (appearance_id) DO UPDATE SET kind = EXCLUDED.kind, partner_id = EXCLUDED.partner_id, opponent_id = EXCLUDED.opponent_id, outcome = EXCLUDED.outcome, sets_won = EXCLUDED.sets_won, sets_lost = EXCLUDED.sets_lost, scoreline = EXCLUDED.scoreline, is_decider = EXCLUDED.is_decider, is_comeback = EXCLUDED.is_comeback, is_away = EXCLUDED.is_away, is_team_win = EXCLUDED.is_team_win, is_doublet = EXCLUDED.is_doublet",
        appearance_id(rows.tie_id, appearance),
        rows.tie_id,
        write.matchday_id,
        player,
        appearance.kind,
        partner,
        opponent,
        appearance.played,
        appearance.outcome,
        appearance.sets_won,
        appearance.sets_lost,
        appearance.scoreline,
        appearance.inputs.is_decider,
        appearance.inputs.is_comeback,
        appearance.inputs.is_away,
        appearance.inputs.is_team_win,
        appearance.inputs.is_doublet
    )
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// The appearance id the content addresses: the tie, the side, and the
/// player, so a re-run replaces the same row.
fn appearance_id(tie_id: &str, appearance: &AppearanceSeed) -> String {
    deterministic_id(
        "app",
        &[
            tie_id,
            appearance.side.label(),
            &appearance.player,
            &appearance.kind,
        ],
    )
}

/// why: an appearance names a player the matchday's player list must carry;
/// a name outside it means the derivation dropped a row, which is a bug
/// rather than a caller-facing state.
fn missing_player(name: &str) -> DiscoveryError {
    DiscoveryError::Database(sqlx::Error::Configuration(
        format!("the matchday names no player row for {name}").into(),
    ))
}

fn lookup(write: &WriteTies<'_>, name: &str) -> Option<String> {
    write.players.get(name).cloned()
}

async fn write_rating(
    transaction: &mut Transaction<'_, Postgres>,
    player_id: &str,
    row: &RatingSeed,
) -> Result<(), DiscoveryError> {
    sqlx::query!("INSERT INTO fantatt.player_ratings (rating_id, player_id, value, as_of, source, confidence, valid_from) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (player_id, source, as_of) DO UPDATE SET value = EXCLUDED.value, valid_from = EXCLUDED.valid_from",
        deterministic_ulid(&[player_id, &row.source, &row.as_of.to_string()]),
        player_id,
        row.value,
        row.as_of,
        row.source,
        row.confidence,
        row.as_of
    )
    .execute(&mut **transaction)
    .await?;
    Ok(())
}
