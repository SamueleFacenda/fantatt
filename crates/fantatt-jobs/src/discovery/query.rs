//! The discovery reads: competitions, matchdays, and players out of the read
//! tables, with opaque-cursor pagination (docs/07-api-spec.md §4).
//!
//! why: the filters make each statement's shape vary per request, so the
//! queries build their SQL through `QueryBuilder` — the binds stay bound
//! parameters, never interpolated text — while the seed writes keep the
//! compile-time checked macros for their fixed statements.

use serde::Deserialize;
use sqlx::{AssertSqlSafe, FromRow, PgPool, QueryBuilder};
use time::{Date, OffsetDateTime};

use crate::discovery::error::DiscoveryError;
use crate::discovery::pagination::Page;

/// One competition as a list entry states it.
#[derive(Debug, Clone, FromRow)]
pub struct CompetitionRow {
    pub competition_id: String,
    pub kind: String,
    pub region: String,
    pub season_year: i32,
    pub division_tier: String,
    pub name: String,
    pub gender_band: String,
}

/// One matchday as a list entry states it.
#[derive(Debug, Clone, FromRow)]
pub struct MatchdayRow {
    pub matchday_id: String,
    pub competition_id: String,
    pub number: i32,
    pub scheduled_date: Option<Date>,
    pub status: String,
}

/// One society as a tie names it.
#[derive(Debug, Clone)]
pub struct TeamRef {
    pub team_id: String,
    pub name: String,
}

/// One tie as the matchday read states it, with the appearances grouped under
/// it after the store joins the players.
#[derive(Debug, Clone)]
pub struct TieRow {
    pub tie_id: String,
    pub home_team: Option<TeamRef>,
    pub away_team: Option<TeamRef>,
    pub home_score: Option<i32>,
    pub away_score: Option<i32>,
    pub winner_team_id: Option<String>,
    pub format: String,
    pub appearances: Vec<AppearanceRow>,
}

/// One player as a list entry states it.
#[derive(Debug, Clone, FromRow)]
pub struct PlayerRow {
    pub player_id: String,
    pub full_name: String,
    pub fitet_person_id: Option<String>,
    pub gender: Option<String>,
    pub provisional: bool,
}

/// One rating value a classification snapshot stated.
#[derive(Debug, Clone, FromRow)]
pub struct RatingRow {
    pub value: i32,
    pub as_of: Date,
    pub source: String,
}

/// One appearance as the read surface states it: the inputs the scoring
/// engine consumes (docs/05-scoring-spec.md §8), each an asserted value or a
/// stated absence. The derived points arrive with the engine (G2.1).
#[derive(Debug, Clone, FromRow)]
pub struct AppearanceRow {
    pub appearance_id: String,
    pub matchday_id: String,
    pub tie_id: String,
    pub player_id: String,
    pub player_name: String,
    pub kind: String,
    pub partner_id: Option<String>,
    pub opponent_id: Option<String>,
    pub opponent_rating: Option<i32>,
    pub played: bool,
    pub outcome: Option<String>,
    pub sets_won: Option<i32>,
    pub sets_lost: Option<i32>,
    pub scoreline: serde_json::Value,
    pub is_decider: bool,
    pub is_comeback: bool,
    pub is_away: bool,
    pub is_team_win: bool,
    pub is_doublet: bool,
    pub created_at: OffsetDateTime,
}

/// One page of competitions, with the cursor the next page opens with.
#[derive(Debug, Clone)]
pub struct CompetitionPage {
    pub items: Vec<CompetitionRow>,
    pub next_cursor: Option<String>,
}

/// One page of matchdays.
#[derive(Debug, Clone)]
pub struct MatchdayPage {
    pub items: Vec<MatchdayRow>,
    pub next_cursor: Option<String>,
}

/// One page of players.
#[derive(Debug, Clone)]
pub struct PlayerPage {
    pub items: Vec<PlayerRow>,
    pub next_cursor: Option<String>,
}

/// One page of appearances.
#[derive(Debug, Clone)]
pub struct AppearancePage {
    pub items: Vec<AppearanceRow>,
    pub next_cursor: Option<String>,
}

/// One competition with its matchdays (docs/07-api-spec.md §4).
#[derive(Debug, Clone)]
pub struct CompetitionDetail {
    pub competition: CompetitionRow,
    pub matchdays: Vec<MatchdayRow>,
}

/// One matchday with the ties its referto kept.
#[derive(Debug, Clone)]
pub struct MatchdayDetail {
    pub matchday: MatchdayRow,
    pub ties: Vec<TieRow>,
}

/// One player with the rating a classification stated and the recent
/// appearances the read surface lists beside the profile.
#[derive(Debug, Clone)]
pub struct PlayerDetail {
    pub player: PlayerRow,
    pub rating: Option<RatingRow>,
    pub recent: Vec<AppearanceRow>,
}

/// The filters the competition list serves (docs/07-api-spec.md §4).
#[derive(Debug, Clone, Default)]
pub struct CompetitionFilter {
    pub region: Option<String>,
    pub division_tier: Option<String>,
    pub season_year: Option<i32>,
    pub gender_band: Option<String>,
    pub kind: Option<String>,
}

/// The filters the player search serves.
#[derive(Debug, Clone, Default)]
pub struct PlayerFilter {
    /// A case-insensitive substring of the player's full name.
    pub search: Option<String>,
}

/// The appearances one player detail lists beside the profile.
const RECENT_APPEARANCES: i64 = 10;

/// The sort keys the competition list's cursor carries.
#[derive(Debug, Deserialize)]
pub struct CompetitionKeyset {
    pub season_year: i32,
    pub name: String,
    pub competition_id: String,
}

/// The sort keys the matchday list's cursor carries.
#[derive(Debug, Deserialize)]
pub struct MatchdayKeyset {
    pub number: i32,
    pub matchday_id: String,
}

/// The sort keys the player list's cursor carries.
#[derive(Debug, Deserialize)]
pub struct PlayerKeyset {
    pub full_name: String,
    pub player_id: String,
}

/// The sort keys the appearance list's cursor carries.
#[derive(Debug, Deserialize)]
pub struct AppearanceKeyset {
    pub created_at: OffsetDateTime,
    pub appearance_id: String,
}

/// The read side of the discovery surface.
pub struct DiscoveryStore {
    pool: PgPool,
}

impl DiscoveryStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// The competitions the filters match, newest season first.
    pub async fn list_competitions(
        &self,
        filter: &CompetitionFilter,
        page: Page,
    ) -> Result<CompetitionPage, DiscoveryError> {
        validate_filter(filter)?;
        let keys = Page::keyset::<CompetitionKeyset>(&page.keys()?)?;
        let mut builder = QueryBuilder::new(
            "SELECT competition_id, kind, region, season_year, division_tier, name, gender_band FROM fantatt.competitions WHERE true",
        );
        push_competition_filters(&mut builder, filter);
        competition_keyset(&mut builder, keys.as_ref());
        builder.push(" ORDER BY season_year DESC, name ASC, competition_id ASC LIMIT ");
        builder.push_bind(page.limit() + 1);
        let mut items = builder
            .build_query_as::<CompetitionRow>()
            .fetch_all(&self.pool)
            .await?;
        let next_cursor = take_cursor(&mut items, page.limit(), competition_keys);
        Ok(CompetitionPage { items, next_cursor })
    }

    /// One competition and every matchday it holds; `None` when the id names
    /// no competition.
    pub async fn competition_detail(
        &self,
        competition_id: &str,
    ) -> Result<Option<CompetitionDetail>, DiscoveryError> {
        let competition = sqlx::query_as::<_, CompetitionRow>(
            "SELECT competition_id, kind, region, season_year, division_tier, name, gender_band
               FROM fantatt.competitions WHERE competition_id = $1",
        )
        .bind(competition_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(competition) = competition else {
            return Ok(None);
        };
        let matchdays = competition_matchdays(&self.pool, competition_id).await?;
        Ok(Some(CompetitionDetail {
            competition,
            matchdays,
        }))
    }

    /// The matchdays one competition holds, in calendar order.
    pub async fn list_matchdays(
        &self,
        competition_id: &str,
        page: Page,
    ) -> Result<MatchdayPage, DiscoveryError> {
        let keys = Page::keyset::<MatchdayKeyset>(&page.keys()?)?;
        let mut builder = QueryBuilder::new(
            "SELECT matchday_id, competition_id, number, scheduled_date, status
               FROM fantatt.matchdays WHERE competition_id = ",
        );
        builder.push_bind(competition_id);
        matchday_keyset(&mut builder, keys.as_ref());
        builder.push(" ORDER BY number ASC, matchday_id ASC LIMIT ");
        builder.push_bind(page.limit() + 1);
        let mut items = builder
            .build_query_as::<MatchdayRow>()
            .fetch_all(&self.pool)
            .await?;
        let next_cursor = take_cursor(&mut items, page.limit(), matchday_keys);
        Ok(MatchdayPage { items, next_cursor })
    }

    /// One matchday with its ties and the appearances each tie holds; `None`
    /// when the id names no matchday.
    pub async fn matchday_detail(
        &self,
        matchday_id: &str,
    ) -> Result<Option<MatchdayDetail>, DiscoveryError> {
        let matchday = sqlx::query_as::<_, MatchdayRow>(
            "SELECT matchday_id, competition_id, number, scheduled_date, status
               FROM fantatt.matchdays WHERE matchday_id = $1",
        )
        .bind(matchday_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(matchday) = matchday else {
            return Ok(None);
        };
        let appearances = appearances_of_matchday(&self.pool, matchday_id).await?;
        let mut ties = ties_of_matchday(&self.pool, matchday_id).await?;
        group_ties(&mut ties, &appearances);
        Ok(Some(MatchdayDetail { matchday, ties }))
    }

    /// The players the search matches, by full name.
    pub async fn list_players(
        &self,
        filter: &PlayerFilter,
        page: Page,
    ) -> Result<PlayerPage, DiscoveryError> {
        let keys = Page::keyset::<PlayerKeyset>(&page.keys()?)?;
        let mut builder = QueryBuilder::new(
            "SELECT player_id, full_name, fitet_person_id, gender, provisional
               FROM fantatt.players WHERE true",
        );
        push_name_search(&mut builder, &filter.search);
        player_keyset(&mut builder, keys.as_ref());
        builder.push(" ORDER BY full_name ASC, player_id ASC LIMIT ");
        builder.push_bind(page.limit() + 1);
        let mut items = builder
            .build_query_as::<PlayerRow>()
            .fetch_all(&self.pool)
            .await?;
        let next_cursor = take_cursor(&mut items, page.limit(), player_keys);
        Ok(PlayerPage { items, next_cursor })
    }

    /// One player with its latest rating and recent appearances; `None` when
    /// the id names no player.
    pub async fn player_detail(
        &self,
        player_id: &str,
    ) -> Result<Option<PlayerDetail>, DiscoveryError> {
        let player = sqlx::query_as::<_, PlayerRow>(
            "SELECT player_id, full_name, fitet_person_id, gender, provisional
               FROM fantatt.players WHERE player_id = $1",
        )
        .bind(player_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(player) = player else {
            return Ok(None);
        };
        let rating = latest_rating(&self.pool, player_id).await?;
        let recent = appearances_of_player(&self.pool, player_id, RECENT_APPEARANCES).await?;
        Ok(Some(PlayerDetail {
            player,
            rating,
            recent,
        }))
    }

    /// Every appearance one player holds, most recent first.
    pub async fn list_appearances(
        &self,
        player_id: &str,
        page: Page,
    ) -> Result<AppearancePage, DiscoveryError> {
        let keys = Page::keyset::<AppearanceKeyset>(&page.keys()?)?;
        let mut builder = QueryBuilder::new(appearance_select("a.player_id = "));
        builder.push_bind(player_id);
        appearance_keyset(&mut builder, keys.as_ref());
        builder.push(" ORDER BY a.created_at DESC, a.appearance_id DESC LIMIT ");
        builder.push_bind(page.limit() + 1);
        let mut items = builder
            .build_query_as::<AppearanceRow>()
            .fetch_all(&self.pool)
            .await?;
        let next_cursor = take_cursor(&mut items, page.limit(), appearance_keys);
        Ok(AppearancePage { items, next_cursor })
    }
}

/// The appearance projection every read joins on, with the player names the
/// response states beside the ids.
fn appearance_select(condition: &str) -> String {
    format!(
        "SELECT a.appearance_id, a.matchday_id, a.tie_id, a.player_id,
                p.full_name AS player_name, a.kind, a.partner_id, a.opponent_id,
                a.opponent_rating, a.played, a.outcome, a.sets_won, a.sets_lost,
                a.scoreline, a.is_decider, a.is_comeback, a.is_away, a.is_team_win,
                a.is_doublet, a.created_at
           FROM fantatt.appearances a
           JOIN fantatt.players p ON p.player_id = a.player_id
          WHERE {condition}"
    )
}

/// The matchdays one competition holds, in calendar order.
async fn competition_matchdays(
    pool: &PgPool,
    competition_id: &str,
) -> Result<Vec<MatchdayRow>, DiscoveryError> {
    let rows = sqlx::query_as::<_, MatchdayRow>(
        "SELECT matchday_id, competition_id, number, scheduled_date, status
           FROM fantatt.matchdays WHERE competition_id = $1
          ORDER BY number ASC, matchday_id ASC",
    )
    .bind(competition_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// why: the appearance projection is one fixed statement whose WHERE clause
/// is chosen from an internal set of conditions, never from caller input; the
/// audit is this note and the conditions are literal at every call site.
async fn appearances_of_matchday(
    pool: &PgPool,
    matchday_id: &str,
) -> Result<Vec<AppearanceRow>, DiscoveryError> {
    let select = appearance_select("a.matchday_id = $1");
    let rows = sqlx::query_as::<_, AppearanceRow>(AssertSqlSafe(select))
        .bind(matchday_id)
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// The appearances of each tie, grouped in place after the store reads them.
fn group_ties(ties: &mut [TieRow], appearances: &[AppearanceRow]) {
    for tie in ties.iter_mut() {
        tie.appearances = group_appearances(appearances, &tie.tie_id);
    }
}

/// The ties one matchday holds, as flat rows the store groups.
async fn ties_of_matchday(pool: &PgPool, matchday_id: &str) -> Result<Vec<TieRow>, DiscoveryError> {
    let rows = sqlx::query_as::<_, FlatTie>(
        "SELECT t.tie_id, hs.team_id AS home_team_id, hs.name AS home_team,
                as_.team_id AS away_team_id, as_.name AS away_team,
                t.home_score, t.away_score, t.winner_team_id, t.format
           FROM fantatt.ties t
           LEFT JOIN fantatt.teams hs ON hs.team_id = t.home_team_id
           LEFT JOIN fantatt.teams as_ ON as_.team_id = t.away_team_id
          WHERE t.matchday_id = $1
          ORDER BY t.tie_id ASC",
    )
    .bind(matchday_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(TieRow::from_flat).collect())
}

/// One tie row before the team references are shaped.
#[derive(FromRow)]
struct FlatTie {
    tie_id: String,
    home_team_id: Option<String>,
    home_team: Option<String>,
    away_team_id: Option<String>,
    away_team: Option<String>,
    home_score: Option<i32>,
    away_score: Option<i32>,
    winner_team_id: Option<String>,
    format: String,
}

impl TieRow {
    fn from_flat(flat: FlatTie) -> Self {
        Self {
            tie_id: flat.tie_id,
            home_team: team_ref(flat.home_team_id, flat.home_team),
            away_team: team_ref(flat.away_team_id, flat.away_team),
            home_score: flat.home_score,
            away_score: flat.away_score,
            winner_team_id: flat.winner_team_id,
            format: flat.format,
            appearances: Vec::new(),
        }
    }
}

fn team_ref(team_id: Option<String>, name: Option<String>) -> Option<TeamRef> {
    Some(TeamRef {
        team_id: team_id?,
        name: name?,
    })
}

/// The appearances of one tie, in the order the read states them.
fn group_appearances(appearances: &[AppearanceRow], tie_id: &str) -> Vec<AppearanceRow> {
    appearances
        .iter()
        .filter(|appearance| appearance.tie_id == tie_id)
        .cloned()
        .collect()
}

/// The latest rating one classification snapshot stated for a player.
async fn latest_rating(
    pool: &PgPool,
    player_id: &str,
) -> Result<Option<RatingRow>, DiscoveryError> {
    let row = sqlx::query_as::<_, RatingRow>(
        "SELECT value, as_of, source FROM fantatt.player_ratings
          WHERE player_id = $1 ORDER BY valid_from DESC, as_of DESC LIMIT 1",
    )
    .bind(player_id)
    .fetch_optional(pool)
    .await?;
    Ok(row)
}

async fn appearances_of_player(
    pool: &PgPool,
    player_id: &str,
    limit: i64,
) -> Result<Vec<AppearanceRow>, DiscoveryError> {
    let mut builder = QueryBuilder::new(appearance_select("a.player_id = "));
    builder.push_bind(player_id);
    builder.push(" ORDER BY a.created_at DESC, a.appearance_id DESC LIMIT ");
    builder.push_bind(limit);
    let rows = builder
        .build_query_as::<AppearanceRow>()
        .fetch_all(pool)
        .await?;
    Ok(rows)
}

/// The competition keys a page's last row encodes.
fn competition_keys(row: &CompetitionRow) -> Option<String> {
    Page::encode(&[
        ("season_year", serde_json::json!(row.season_year)),
        ("name", serde_json::json!(row.name)),
        ("competition_id", serde_json::json!(row.competition_id)),
    ])
}

fn matchday_keys(row: &MatchdayRow) -> Option<String> {
    Page::encode(&[
        ("number", serde_json::json!(row.number)),
        ("matchday_id", serde_json::json!(row.matchday_id)),
    ])
}

fn player_keys(row: &PlayerRow) -> Option<String> {
    Page::encode(&[
        ("full_name", serde_json::json!(row.full_name)),
        ("player_id", serde_json::json!(row.player_id)),
    ])
}

fn appearance_keys(row: &AppearanceRow) -> Option<String> {
    Page::encode(&[
        ("created_at", serde_json::json!(row.created_at)),
        ("appearance_id", serde_json::json!(row.appearance_id)),
    ])
}

/// The `?limit=&cursor=` grammar: one page of `limit` rows beside the cursor
/// the next page opens with, so no row is served twice or lost.
fn take_cursor<T>(
    rows: &mut Vec<T>,
    limit: i64,
    keys: impl Fn(&T) -> Option<String>,
) -> Option<String> {
    if (rows.len() as i64) <= limit {
        return None;
    }
    rows.truncate(limit as usize);
    keys(rows.last()?)
}

/// The filter values a stated one may carry; a value outside the set matches
/// nothing in the read tables, so the API refuses it instead of answering an
/// empty page a caller cannot tell from a real absence.
fn validate_filter(filter: &CompetitionFilter) -> Result<(), DiscoveryError> {
    for (column, value) in [
        ("division_tier", filter.division_tier.as_deref()),
        ("gender_band", filter.gender_band.as_deref()),
        ("kind", filter.kind.as_deref()),
    ] {
        if let Some(value) = value {
            let allowed = matches!(
                (column, value),
                ("division_tier", "B2" | "C1" | "C2" | "D1" | "D2")
                    | ("gender_band", "MALE" | "FEMALE" | "MIXED")
                    | ("kind", "CHAMPIONSHIP" | "TOURNAMENT")
            );
            if !allowed {
                return Err(DiscoveryError::InvalidFilter {
                    column: column.to_owned(),
                });
            }
        }
    }
    Ok(())
}

/// A case-insensitive LIKE pattern escapes its own wildcards.
fn escape_like(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn push_text(builder: &mut QueryBuilder<sqlx::Postgres>, column: &str, value: &Option<String>) {
    if let Some(value) = value {
        builder
            .push(" AND ")
            .push(column)
            .push(" = ")
            .push_bind(value.clone());
    }
}

fn push_int(builder: &mut QueryBuilder<sqlx::Postgres>, column: &str, value: Option<i32>) {
    if let Some(value) = value {
        builder
            .push(" AND ")
            .push(column)
            .push(" = ")
            .push_bind(value);
    }
}

/// The filters one competition list states, each bound where it is declared.
fn push_competition_filters(
    builder: &mut QueryBuilder<sqlx::Postgres>,
    filter: &CompetitionFilter,
) {
    push_text(builder, "region", &filter.region);
    push_text(builder, "division_tier", &filter.division_tier);
    push_int(builder, "season_year", filter.season_year);
    push_text(builder, "gender_band", &filter.gender_band);
    push_text(builder, "kind", &filter.kind);
}

/// The case-insensitive name substring one search states.
fn push_name_search(builder: &mut QueryBuilder<sqlx::Postgres>, search: &Option<String>) {
    if let Some(search) = search {
        builder
            .push(" AND full_name ILIKE ")
            .push_bind(format!("%{}%", escape_like(search)));
    }
}

/// The clause a competition page resumes after: the same ordering read as a
/// three-way comparison.
fn competition_keyset(
    builder: &mut QueryBuilder<sqlx::Postgres>,
    keyset: Option<&CompetitionKeyset>,
) {
    let Some(keyset) = keyset else {
        return;
    };
    builder
        .push(" AND (season_year < ")
        .push_bind(keyset.season_year)
        .push(" OR (season_year = ")
        .push_bind(keyset.season_year)
        .push(" AND name > ")
        .push_bind(keyset.name.clone())
        .push(") OR (season_year = ")
        .push_bind(keyset.season_year)
        .push(" AND name = ")
        .push_bind(keyset.name.clone())
        .push(" AND competition_id > ")
        .push_bind(keyset.competition_id.clone())
        .push("))");
}

fn matchday_keyset(builder: &mut QueryBuilder<sqlx::Postgres>, keyset: Option<&MatchdayKeyset>) {
    let Some(keyset) = keyset else {
        return;
    };
    builder
        .push(" AND (number > ")
        .push_bind(keyset.number)
        .push(" OR (number = ")
        .push_bind(keyset.number)
        .push(" AND matchday_id > ")
        .push_bind(keyset.matchday_id.clone())
        .push("))");
}

fn player_keyset(builder: &mut QueryBuilder<sqlx::Postgres>, keyset: Option<&PlayerKeyset>) {
    let Some(keyset) = keyset else {
        return;
    };
    builder
        .push(" AND (full_name > ")
        .push_bind(keyset.full_name.clone())
        .push(" OR (full_name = ")
        .push_bind(keyset.full_name.clone())
        .push(" AND player_id > ")
        .push_bind(keyset.player_id.clone())
        .push("))");
}

fn appearance_keyset(
    builder: &mut QueryBuilder<sqlx::Postgres>,
    keyset: Option<&AppearanceKeyset>,
) {
    let Some(keyset) = keyset else {
        return;
    };
    builder
        .push(" AND (a.created_at < ")
        .push_bind(keyset.created_at)
        .push(" OR (a.created_at = ")
        .push_bind(keyset.created_at)
        .push(" AND a.appearance_id < ")
        .push_bind(keyset.appearance_id.clone())
        .push("))");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The columns the appearance projection names, in the order it names them.
    const APPEARANCE_COLUMNS: [&str; 20] = [
        "a.appearance_id",
        "a.matchday_id",
        "a.tie_id",
        "a.player_id",
        "p.full_name AS player_name",
        "a.kind",
        "a.partner_id",
        "a.opponent_id",
        "a.opponent_rating",
        "a.played",
        "a.outcome",
        "a.sets_won",
        "a.sets_lost",
        "a.scoreline",
        "a.is_decider",
        "a.is_comeback",
        "a.is_away",
        "a.is_team_win",
        "a.is_doublet",
        "a.created_at",
    ];

    #[test]
    fn the_appearance_select_names_every_appearance_column() {
        let select = appearance_select("a.matchday_id = $1");
        for column in APPEARANCE_COLUMNS {
            assert!(select.contains(column), "{column}");
        }
    }

    #[test]
    fn a_like_pattern_escapes_its_wildcards() {
        assert_eq!(escape_like("100%_chance"), "100\\%\\_chance");
    }

    #[test]
    fn a_filter_outside_the_declared_values_is_refused() {
        let filter = CompetitionFilter {
            division_tier: Some("Z1".to_owned()),
            ..CompetitionFilter::default()
        };
        assert!(matches!(
            validate_filter(&filter),
            Err(DiscoveryError::InvalidFilter { .. })
        ));
    }

    #[test]
    fn a_declared_filter_value_passes() {
        let filter = CompetitionFilter {
            kind: Some("TOURNAMENT".to_owned()),
            gender_band: Some("MALE".to_owned()),
            ..CompetitionFilter::default()
        };
        validate_filter(&filter).expect("the declared values pass");
    }

    #[test]
    fn the_filter_builder_binds_its_values() {
        let mut builder = QueryBuilder::<sqlx::Postgres>::new("SELECT 1 WHERE true");
        push_text(&mut builder, "region", &Some("FITET".to_owned()));
        push_int(&mut builder, "season_year", Some(41));
        builder.push(" RETURNING 1");
        let statement = builder.into_sql();
        let text = statement.as_ref();
        assert!(text.contains("region = $1"), "{text}");
        assert!(text.contains("season_year = $2"), "{text}");
    }
}
