//! The discovery read surface: competitions, matchdays, and players as the
//! `/api/v1` clients browse them (docs/07-api-spec.md §4).
//!
//! Every appearance carries the inputs the scoring engine consumes plus the
//! rule citation that decides them; the derived points arrive with the engine

pub mod models;

pub use models::{
    AppearancePage, AppearanceSummary, CompetitionDetail, CompetitionPage, CompetitionSummary,
    CompetitionsQuery, MatchdayDetail, MatchdayPage, MatchdaySummary, PageQuery, PlayerDetail,
    PlayerPage, PlayerRef, PlayerSummary, PlayersQuery, RatingSummary, RuleCitation, ScoringInputs,
    SetScore, TeamSummary, TieSummary, appearance_summaries, competition_detail_public,
    competition_summaries, matchday_detail_public, matchday_summaries, player_detail_public,
    player_summaries,
};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};

/// The route the competition list answers on.
const COMPETITIONS_PATH: &str = "/api/v1/competitions";

/// The route the player search answers on.
const PLAYERS_PATH: &str = "/api/v1/players";

/// The route one competition's matchdays answer on.
pub const MATCHDAYS_ROUTE: &str = "/api/v1/competitions/{competition_id}/matchdays";

/// The route one player's appearances answer on.
pub const APPEARANCES_ROUTE: &str = "/api/v1/players/{player_id}/appearances";

use fantatt_core::authz::Capability;
use fantatt_jobs::discovery::{
    CompetitionFilter, DiscoveryStore, Page, PaginationError, PlayerFilter,
};

use crate::authz::{self, Guard, guard};
use crate::error::{Problem, ProblemType};
use crate::state::AppState;

/// The competitions the filters state, newest season first.
#[utoipa::path(get, path = "/api/v1/competitions",
    params(CompetitionsQuery),
    responses(
    (status = 200, description = "The competitions the filters match, newest season first", body = CompetitionPage),
    (status = 400, description = "A stated filter, limit, or cursor is outside the grammar", body = Problem),
    (status = 500, description = "The read model is unreadable", body = Problem),
))]
pub async fn list_competitions(
    State(state): State<AppState>,
    Query(query): Query<CompetitionsQuery>,
) -> Result<Response, Problem> {
    let page = page_of(query.limit.as_deref(), query.cursor.as_deref())?;
    let store = DiscoveryStore::new(state.pool().clone());
    let listed = store
        .list_competitions(&competition_filter(&query), page)
        .await
        .map_err(refused)?;
    let body = CompetitionPage {
        items: competition_summaries(&listed.items),
        next_cursor: listed.next_cursor.clone(),
    };
    let next = next_page(
        &listed.next_cursor,
        COMPETITIONS_PATH,
        &filter_pairs(&query),
    );
    Ok(list_response(next, Json(body).into_response()))
}

/// The location the next page opens from, or none when the page closed the
/// list.
fn next_page(
    cursor: &Option<String>,
    location: &str,
    pairs: &[(String, String)],
) -> Option<String> {
    cursor
        .as_ref()
        .map(|cursor| next_location(location, pairs, cursor))
}

/// The filters the query values state.
fn competition_filter(query: &CompetitionsQuery) -> CompetitionFilter {
    CompetitionFilter {
        region: query.region.clone(),
        division_tier: query.division_tier.clone(),
        season_year: query.season_year,
        gender_band: query.gender_band.clone(),
        kind: query.kind.clone(),
    }
}

/// One competition and every matchday it holds.
#[utoipa::path(get, path = "/api/v1/competitions/{competition_id}",
    params(("competition_id" = String, Path, description = "The competition to read")),
    responses(
    (status = 200, description = "The competition and its matchdays", body = CompetitionDetail),
    (status = 404, description = "No competition carries that id", body = Problem),
    (status = 500, description = "The read model is unreadable", body = Problem),
))]
pub async fn competition_detail(
    State(state): State<AppState>,
    Path(competition_id): Path<String>,
) -> Result<Json<CompetitionDetail>, Problem> {
    let store = DiscoveryStore::new(state.pool().clone());
    let detail = store
        .competition_detail(&competition_id)
        .await
        .map_err(refused)?
        .ok_or_else(missing)?;
    Ok(Json(competition_detail_public(detail)))
}

/// The matchdays one competition holds, in calendar order.
#[utoipa::path(get, path = "/api/v1/competitions/{competition_id}/matchdays",
    params(PageQuery, ("competition_id" = String, Path, description = "The competition to read")),
    responses(
    (status = 200, description = "The matchdays the competition holds", body = MatchdayPage),
    (status = 400, description = "A stated limit or cursor is outside the grammar", body = Problem),
    (status = 500, description = "The read model is unreadable", body = Problem),
))]
pub async fn list_matchdays(
    State(state): State<AppState>,
    Path(competition_id): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Response, Problem> {
    let page = page_of(query.limit.as_deref(), query.cursor.as_deref())?;
    let store = DiscoveryStore::new(state.pool().clone());
    let listed = store
        .list_matchdays(&competition_id, page)
        .await
        .map_err(refused)?;
    let body = MatchdayPage {
        items: matchday_summaries(&listed.items),
        next_cursor: listed.next_cursor.clone(),
    };
    let location = format!("/api/v1/competitions/{competition_id}/matchdays");
    Ok(list_response(
        next_page(&listed.next_cursor, &location, &[]),
        Json(body).into_response(),
    ))
}

/// One matchday with the ties its referto kept.
#[utoipa::path(get, path = "/api/v1/matchdays/{matchday_id}",
    params(("matchday_id" = String, Path, description = "The matchday to read")),
    responses(
    (status = 200, description = "The matchday, its ties, and the appearances each tie holds", body = MatchdayDetail),
    (status = 404, description = "No matchday carries that id", body = Problem),
    (status = 500, description = "The read model is unreadable", body = Problem),
))]
pub async fn matchday_detail(
    State(state): State<AppState>,
    Path(matchday_id): Path<String>,
) -> Result<Json<MatchdayDetail>, Problem> {
    let store = DiscoveryStore::new(state.pool().clone());
    let detail = store
        .matchday_detail(&matchday_id)
        .await
        .map_err(refused)?
        .ok_or_else(missing)?;
    Ok(Json(matchday_detail_public(detail)))
}

/// The players the search matches, by full name.
#[utoipa::path(get, path = "/api/v1/players",
    params(PlayersQuery),
    responses(
    (status = 200, description = "The players the search matches", body = PlayerPage),
    (status = 400, description = "A stated limit or cursor is outside the grammar", body = Problem),
    (status = 500, description = "The read model is unreadable", body = Problem),
))]
pub async fn list_players(
    State(state): State<AppState>,
    Query(query): Query<PlayersQuery>,
) -> Result<Response, Problem> {
    let page = page_of(query.limit.as_deref(), query.cursor.as_deref())?;
    let store = DiscoveryStore::new(state.pool().clone());
    let listed = store
        .list_players(&player_filter(&query), page)
        .await
        .map_err(refused)?;
    let body = PlayerPage {
        items: player_summaries(&listed.items),
        next_cursor: listed.next_cursor.clone(),
    };
    let next = next_page(&listed.next_cursor, PLAYERS_PATH, &search_pairs(&query));
    Ok(list_response(next, Json(body).into_response()))
}

/// The search filter the query values state.
fn player_filter(query: &PlayersQuery) -> PlayerFilter {
    PlayerFilter {
        search: query.search.clone(),
    }
}

/// One player with the rating a classification stated and its recent
/// appearances.
#[utoipa::path(get, path = "/api/v1/players/{player_id}",
    params(("player_id" = String, Path, description = "The player to read")),
    responses(
    (status = 200, description = "The player, its rating, and its recent appearances", body = PlayerDetail),
    (status = 404, description = "No player carries that id", body = Problem),
    (status = 500, description = "The read model is unreadable", body = Problem),
))]
pub async fn player_detail(
    State(state): State<AppState>,
    Path(player_id): Path<String>,
) -> Result<Json<PlayerDetail>, Problem> {
    let store = DiscoveryStore::new(state.pool().clone());
    let detail = store
        .player_detail(&player_id)
        .await
        .map_err(refused)?
        .ok_or_else(missing)?;
    Ok(Json(player_detail_public(detail)))
}

/// Every appearance one player holds, most recent first.
#[utoipa::path(get, path = "/api/v1/players/{player_id}/appearances",
    params(PageQuery, ("player_id" = String, Path, description = "The player to read")),
    responses(
    (status = 200, description = "The appearances the player holds", body = AppearancePage),
    (status = 400, description = "A stated limit or cursor is outside the grammar", body = Problem),
    (status = 500, description = "The read model is unreadable", body = Problem),
))]
pub async fn list_appearances(
    State(state): State<AppState>,
    Path(player_id): Path<String>,
    Query(query): Query<PageQuery>,
) -> Result<Response, Problem> {
    let page = page_of(query.limit.as_deref(), query.cursor.as_deref())?;
    let store = DiscoveryStore::new(state.pool().clone());
    let listed = store
        .list_appearances(&player_id, page)
        .await
        .map_err(refused)?;
    let body = AppearancePage {
        items: appearance_summaries(&listed.items),
        next_cursor: listed.next_cursor.clone(),
    };
    let location = format!("/api/v1/players/{player_id}/appearances");
    Ok(list_response(
        next_page(&listed.next_cursor, &location, &[]),
        Json(body).into_response(),
    ))
}

/// The response a list answers with: the `Link` header the next page opens
/// with, beside the filters that asked for it.
fn list_response(next: Option<String>, response: Response) -> Response {
    let Some(next) = next else {
        return response;
    };
    let value = format!("<{next}>; rel=\"next\"");
    let Ok(header_value) = header::HeaderValue::from_str(&value) else {
        return response;
    };
    let mut response = response;
    response.headers_mut().insert(header::LINK, header_value);
    response
}

/// The location the next page opens: the same path and filters with the
/// page's own cursor.
fn next_location(location: &str, pairs: &[(String, String)], cursor: &str) -> String {
    let mut location = location.to_owned();
    for (name, value) in pairs {
        location = replace_param(&location, name, value);
    }
    replace_param(&location, "cursor", cursor)
}

/// The page request the query values state.
fn page_of(limit: Option<&str>, cursor: Option<&str>) -> Result<Page, Problem> {
    Page::parse(limit, cursor).map_err(page_refused)
}

/// The refusal the store answers, kept in the problem+json envelope.
fn refused(error: fantatt_jobs::discovery::DiscoveryError) -> Problem {
    match error {
        fantatt_jobs::discovery::DiscoveryError::Pagination(pagination) => page_refused(pagination),
        fantatt_jobs::discovery::DiscoveryError::InvalidFilter { column } => {
            Problem::from_type(ProblemType::InvalidRequest)
                .with_code("E_FilterInvalid")
                .with_details(serde_json::json!({ "column": column }))
        }
        other => {
            tracing::error!(error = ?other, "the discovery store refused the query");
            Problem::from_type(ProblemType::Internal)
        }
    }
}

/// why: a page request is the caller's own doing, so its refusal is
/// unprocessable input rather than a server failure.
fn page_refused(error: PaginationError) -> Problem {
    match error {
        PaginationError::InvalidLimit { max } => Problem::from_type(ProblemType::InvalidRequest)
            .with_code("E_LimitInvalid")
            .with_details(serde_json::json!({ "max": max })),
        PaginationError::InvalidCursor => {
            Problem::from_type(ProblemType::InvalidRequest).with_code("E_CursorInvalid")
        }
    }
}

fn missing() -> Problem {
    Problem::from_type(ProblemType::ResourceNotFound)
}

/// The filter pairs a list's next-page link carries, so a followed link keeps
/// the caller's own filters.
fn filter_pairs(query: &CompetitionsQuery) -> Vec<(String, String)> {
    [
        ("region", query.region.clone()),
        ("division_tier", query.division_tier.clone()),
        (
            "season_year",
            query.season_year.map(|year| year.to_string()),
        ),
        ("gender_band", query.gender_band.clone()),
        ("kind", query.kind.clone()),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.map(|value| (name.to_owned(), value)))
    .collect()
}

/// The filter pairs the player search's next-page link carries.
fn search_pairs(query: &PlayersQuery) -> Vec<(String, String)> {
    query
        .search
        .clone()
        .map(|search| vec![("search".to_owned(), search)])
        .unwrap_or_default()
}

/// One query parameter replaced in place, or appended when the path carries
/// none yet.
fn replace_param(location: &str, name: &str, value: &str) -> String {
    let needle = format!("{name}=");
    let anchor = ["?", "&"]
        .iter()
        .find_map(|separator| location.find(&format!("{separator}{needle}")))
        .map(|at| at + 1);
    match anchor {
        Some(start) => {
            let end = location[start..]
                .find('&')
                .map(|at| start + at)
                .unwrap_or(location.len());
            format!("{}{needle}{value}{}", &location[..start], &location[end..])
        }
        None if location.contains('?') => format!("{location}&{needle}{value}"),
        None => format!("{location}?{needle}{value}"),
    }
}

/// The guard the discovery reads declare: the public capability, because
/// browsing competitions and players is everyone's first read.
pub fn discovery_guard() -> Guard {
    guard(Capability::Public, authz::platform())
}
