//! The league lifecycle surface: creation, settings, membership, invitations,
//! join requests, and the append-only audit log (docs/07-api-spec.md §5).
//!
//! Every mutation appends one audit entry through the store, so a league's
//! whole history is tamper-evident; every route declares the capability it
//! serves under (docs/21-authorization-matrix.md §2).

pub mod models;

pub use models::{
    AuditEntryRow, AuditPageRow, InvitationGrantRow, InvitationRow, InvitationSummary,
    JoinRequestDecision, JoinRequestRow, LeaguePage, LeagueRow, LeagueSettingsRow, LeagueSummary,
    LeagueTransition, LeagueUpdate, MemberRow, MemberUpdate as MemberRoleUpdate, MembershipRequest,
    MoneyRow, NewLeague, PaginationQuery,
};

use axum::Json;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use fantatt_core::league::LeagueSettingsSpec;
use fantatt_core::money::Money;
use fantatt_jobs::leagues::{
    AuditQuery, InvitationAcceptance, InvitationGrant, InvitationRevocation, JoinRequestGrant,
    LeagueError, LeagueQuery, LeagueStore, LeagueSummary as StoreSummary,
    LeagueTransition as StoredTransition, LeagueUpdate as StoredUpdate, MemberUpdate,
    NewLeague as StoredLeague, OrganizerAnswer, RemovedMember,
};

use crate::authz::PRINCIPAL_ID_KEY;
use crate::error::{Problem, ProblemType};
use crate::state::AppState;

/// How many audit entries one page returns.
const AUDIT_PAGE_LIMIT: i64 = 50;

/// How many leagues one page lists.
const LEAGUE_PAGE_LIMIT: i64 = 50;

/// The decay a caller echoes to build the invitation link.
const INVITATION_LINK_BASE: &str = "https://fantatt.org/join/";

/// The route the league list answers on.
pub const LEAGUES_PATH: &str = "/api/v1/leagues";

/// The route one league answers on.
pub const LEAGUE_PATH: &str = "/api/v1/leagues/{league_id}";

/// The route one league's lifecycle answers on.
pub const STATE_PATH: &str = "/api/v1/leagues/{league_id}/state";

/// The route one league's settings answer on.
pub const SETTINGS_PATH: &str = "/api/v1/leagues/{league_id}/settings";

/// The route one league's members answer on.
pub const MEMBERS_PATH: &str = "/api/v1/leagues/{league_id}/members";

/// The route one member's role answers on.
pub const MEMBER_ROLE_PATH: &str = "/api/v1/leagues/{league_id}/members/{user_id}";

/// The route one league's invitations answer on.
pub const INVITATIONS_PATH: &str = "/api/v1/leagues/{league_id}/invitations";

/// The route one invitation acceptance answers on.
pub const INVITATION_ACCEPT_PATH: &str = "/api/v1/leagues/{league_id}/invitations/{token}/accept";

/// The route one invitation revocation answers on.
pub const INVITATION_REVOKE_PATH: &str =
    "/api/v1/leagues/{league_id}/invitations/{invitation_id}/revoke";

/// The route one league's join requests answer on.
pub const JOIN_REQUESTS_PATH: &str = "/api/v1/leagues/{league_id}/join-requests";

/// The route one join request decision answers on.
pub const JOIN_REQUEST_PATH: &str = "/api/v1/leagues/{league_id}/join-requests/{request_id}";

/// The route one league's audit log answers on.
pub const AUDIT_PATH: &str = "/api/v1/leagues/{league_id}/audit-log";

/// The session principal every mutation attributes its audit entry to.
pub struct LeagueActor(String);

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for LeagueActor {
    type Rejection = Problem;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let session = tower_sessions::Session::from_request_parts(parts, state)
            .await
            .map_err(|_| Problem::from_type(ProblemType::SessionExpired))?;
        let principal: Option<String> = session.get(PRINCIPAL_ID_KEY).await.unwrap_or(None);
        principal
            .map(LeagueActor)
            .ok_or_else(|| Problem::from_type(ProblemType::SessionExpired))
    }
}

fn store_of(state: &AppState) -> LeagueStore {
    LeagueStore::new(state.pool().clone())
}

fn refused(error: LeagueError) -> Problem {
    match error {
        LeagueError::Domain(domain) => domain_refused(domain),
        LeagueError::Database(database) => {
            tracing::error!(error = ?database, "the league store refused the query");
            Problem::from_type(ProblemType::Internal)
        }
        LeagueError::CorruptLifecycle { .. } | LeagueError::UnknownBudget { .. } => {
            tracing::error!(error = ?error, "the league carries unreadable stored values");
            Problem::from_type(ProblemType::Internal)
        }
        refused => conflict_refused(refused),
    }
}

/// The refusals a caller can answer to, grouped by the status they carry.
fn conflict_refused(error: LeagueError) -> Problem {
    let code = match error {
        LeagueError::SlugTaken { .. } => "E_SlugTaken",
        LeagueError::IllegalTransition { .. } => "E_IllegalTransition",
        LeagueError::NotDeletable { .. } => "E_NotDeletable",
        LeagueError::NotOpen { .. } => "E_NotOpen",
        LeagueError::JoinRequestPending => "E_JoinRequestPending",
        LeagueError::InvitationClosed { .. } => "E_InvitationClosed",
        LeagueError::JoinRequestClosed { .. } => "E_JoinRequestClosed",
        _ => return missing_refused(error),
    };
    conflict(code)
}

/// The refusals that name one row the caller cannot reach.
fn missing_refused(error: LeagueError) -> Problem {
    let code = match error {
        LeagueError::LeagueNotFound => "E_LeagueNotFound",
        LeagueError::InvitationNotFound => "E_InvitationNotFound",
        LeagueError::JoinRequestNotFound => "E_JoinRequestNotFound",
        _ => return request_refused(error),
    };
    Problem::from_type(ProblemType::ResourceNotFound).with_code(code)
}

/// The refusals that name a value the caller stated.
fn request_refused(error: LeagueError) -> Problem {
    let code = match error {
        LeagueError::NotAMember => "E_NotAMember",
        LeagueError::AlreadyMember => "E_AlreadyMember",
        LeagueError::UnknownCompetition { .. } => "E_UnknownCompetition",
        LeagueError::RoleNotGrantable { .. } => "E_RoleNotGrantable",
        LeagueError::OwnerProtected => "E_OwnerProtected",
        LeagueError::InvitationAddressedElsewhere => "E_InvitationAddressedElsewhere",
        LeagueError::UnknownIdentifier { .. } => "E_IdentifierInvalid",
        _ => return Problem::from_type(ProblemType::Internal),
    };
    unprocessable(code)
}

fn domain_refused(error: fantatt_core::error::DomainError) -> Problem {
    Problem::from_type(ProblemType::InvalidRequest)
        .with_code(error.code())
        .with_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY)
        .with_details(serde_json::json!({ "reason": error.to_string() }))
}

fn unprocessable(code: &str) -> Problem {
    Problem::from_type(ProblemType::InvalidRequest)
        .with_code(code)
        .with_status(axum::http::StatusCode::UNPROCESSABLE_ENTITY)
}

fn conflict(code: &str) -> Problem {
    Problem::from_type(ProblemType::Conflict)
        .with_code(code)
        .with_status(axum::http::StatusCode::CONFLICT)
}

/// The location one page opens from, or none when the page closed the list.
fn next_page(cursor: &Option<String>, location: &str) -> Option<String> {
    cursor
        .as_ref()
        .map(|cursor| format!("{location}?cursor={cursor}"))
}

fn linked(response: Response, next: Option<String>) -> Response {
    let Some(next) = next else {
        return response;
    };
    let Ok(value) = header::HeaderValue::from_str(&format!("<{next}>; rel=\"next\"")) else {
        return response;
    };
    let mut response = response;
    response.headers_mut().insert(header::LINK, value);
    response
}

fn money_of(budget: &MoneyRow) -> Result<Money, Problem> {
    budget.money().map_err(|_| unprocessable("E_BudgetInvalid"))
}

/// The slug a league name derives, or the name itself when it carries no
/// letter.
fn slug_of(name: &str) -> String {
    let derived = fantatt_core::league::LeagueNaming::slug_from(name);
    let derived = derived.trim_matches('-').to_owned();
    if derived.is_empty() {
        "league".to_owned()
    } else {
        derived
    }
}
/// The leagues the caller plays in, or every league for a superadmin.
#[utoipa::path(get, path = "/api/v1/leagues",
    params(PaginationQuery),
    responses(
    (status = 200, description = "The leagues the caller plays in, newest first", body = LeaguePage),
    (status = 401, description = "The session expired", body = Problem),
    (status = 500, description = "The leagues are unreadable", body = Problem),
))]
pub async fn list_leagues(
    actor: LeagueActor,
    State(state): State<AppState>,
    Query(query): Query<models::PaginationQuery>,
) -> Result<Response, Problem> {
    let store = store_of(&state);
    let page = LeagueQuery {
        limit: query.limit.unwrap_or(LEAGUE_PAGE_LIMIT).clamp(1, 200),
        after: None,
    };
    let listed = match state.settings().authz.is_superadmin(&actor.0) {
        true => store.all_leagues(page).await,
        false => store.leagues_of(&actor.0, page).await,
    }
    .map_err(refused)?;
    let cursor = listed.last().map(|league| league.league_id.clone());
    let body = league_page(listed, &cursor);
    Ok(linked(
        Json(body).into_response(),
        next_page(&cursor, LEAGUES_PATH),
    ))
}

/// One page of league summaries, beside the cursor its last row names.
fn league_page(listed: Vec<StoreSummary>, cursor: &Option<String>) -> models::LeaguePage {
    models::LeaguePage {
        items: listed
            .into_iter()
            .map(models::LeagueSummary::from)
            .collect(),
        next_cursor: cursor.clone(),
    }
}

/// Creates one league and its owner membership.
#[utoipa::path(post, path = "/api/v1/leagues",
    request_body = NewLeague,
    responses(
    (status = 201, description = "The league the organizer created", body = LeagueRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not organize a league", body = Problem),
    (status = 409, description = "Another league already carries that slug", body = Problem),
    (status = 422, description = "A stated value is outside the grammar", body = Problem),
    (status = 500, description = "The league could not be written", body = Problem),
))]
pub async fn create_league(
    actor: LeagueActor,
    State(state): State<AppState>,
    Json(request): Json<NewLeague>,
) -> Result<(StatusCode, Json<LeagueRow>), Problem> {
    let created = create_league_row(&state, &actor.0, request).await?;
    Ok((StatusCode::CREATED, Json(LeagueRow::from(created))))
}

/// Writes one league and reads it back, so the handler names one call.
async fn create_league_row(
    state: &AppState,
    owner_id: &str,
    request: NewLeague,
) -> Result<fantatt_jobs::leagues::LeagueRow, Problem> {
    let budget = money_of(&request.starting_budget)?;
    let spec = settings_spec(&request.settings)?;
    let league = StoredLeague {
        name: &request.name,
        slug: &slug_of(&request.name),
        owner_id,
        season_year: request.season_year,
        ownership_mode: stored_mode(&request.ownership_mode)?,
        starting_budget: &budget,
        competitions: &request.competitions,
        settings: &spec,
    };
    let created = store_of(state)
        .create_league(league)
        .await
        .map_err(refused)?;
    read_league_row(state, &created).await
}

/// Reads one stored league back, refusing a row the store lost.
async fn read_league_row(
    state: &AppState,
    league_id: &str,
) -> Result<fantatt_jobs::leagues::LeagueRow, Problem> {
    store_of(state)
        .league(league_id)
        .await
        .map_err(refused)?
        .ok_or_else(|| Problem::from_type(ProblemType::Internal))
}

fn stored_mode(mode: &str) -> Result<&str, Problem> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "exclusive" => Ok("EXCLUSIVE"),
        "shared" => Ok("SHARED"),
        _ => Err(unprocessable("E_OwnershipModeInvalid")),
    }
}

/// The value object the settings row states, refusing an unknown spelling.
fn settings_spec(settings: &LeagueSettingsRow) -> Result<LeagueSettingsSpec, Problem> {
    settings
        .spec()
        .map_err(|_| unprocessable("E_SettingInvalid"))
}

/// Reads one league with its settings.
#[utoipa::path(get, path = "/api/v1/leagues/{league_id}",
    params(("league_id" = String, Path, description = "The league to read")),
    responses(
    (status = 200, description = "The league and its settings", body = LeagueRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 500, description = "The league is unreadable", body = Problem),
))]
pub async fn read_league(
    State(state): State<AppState>,
    Path(league_id): Path<String>,
) -> Result<Json<LeagueRow>, Problem> {
    let row = store_of(&state)
        .league(&league_id)
        .await
        .map_err(refused)?
        .ok_or_else(|| {
            Problem::from_type(ProblemType::ResourceNotFound).with_code("E_LeagueNotFound")
        })?;
    Ok(Json(LeagueRow::from(row)))
}

/// Rewrites one league's naming, calendar and settings.
#[utoipa::path(patch, path = "/api/v1/leagues/{league_id}",
    params(("league_id" = String, Path, description = "The league to rewrite")),
    request_body = LeagueUpdate,
    responses(
    (status = 200, description = "The league as it now stands", body = LeagueRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not rewrite this league", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 409, description = "Another league already carries that slug", body = Problem),
    (status = 422, description = "A stated value is outside the grammar", body = Problem),
))]
pub async fn update_league(
    actor: LeagueActor,
    State(state): State<AppState>,
    request: LeagueRequest<LeagueUpdate>,
) -> Result<Json<LeagueRow>, Problem> {
    let body = request.body;
    let spec = settings_spec(&body.settings)?;
    let update = StoredUpdate {
        actor_id: &actor.0,
        name: &body.name,
        slug: &body.slug,
        season_year: body.season_year,
        competitions: &body.competitions,
        settings: &spec,
    };
    let row = store_of(&state)
        .update_league(&request.league_id, &update)
        .await
        .map_err(refused)?;
    Ok(Json(LeagueRow::from(row)))
}

/// Deletes one league that never left draft.
#[utoipa::path(delete, path = "/api/v1/leagues/{league_id}",
    params(("league_id" = String, Path, description = "The league to delete")),
    responses(
    (status = 204, description = "The league is gone, its audit trail stays"),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not delete this league", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 409, description = "The league already runs and is archived instead", body = Problem),
))]
pub async fn delete_league(
    actor: LeagueActor,
    State(state): State<AppState>,
    Path(league_id): Path<String>,
) -> Result<StatusCode, Problem> {
    store_of(&state)
        .delete_league(&league_id, &actor.0)
        .await
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moves one league through its lifecycle.
#[utoipa::path(post, path = "/api/v1/leagues/{league_id}/state",
    params(("league_id" = String, Path, description = "The league to move")),
    request_body = LeagueTransition,
    responses(
    (status = 200, description = "The league as it now stands", body = LeagueRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not move this league", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 409, description = "The league cannot make that move", body = Problem),
))]
pub async fn change_league_state(
    actor: LeagueActor,
    State(state): State<AppState>,
    request: LeagueRequest<LeagueTransition>,
) -> Result<Json<LeagueRow>, Problem> {
    let transition = StoredTransition {
        league_id: &request.league_id,
        actor_id: &actor.0,
        to: &request.body.to,
    };
    let row = store_of(&state)
        .change_league_state(&transition)
        .await
        .map_err(refused)?;
    Ok(Json(LeagueRow::from(row)))
}

/// Lists one league's members and their roles.
#[utoipa::path(get, path = "/api/v1/leagues/{league_id}/members",
    params(("league_id" = String, Path, description = "The league to read")),
    responses(
    (status = 200, description = "The members, oldest membership first", body = [MemberRow]),
    (status = 401, description = "The session expired", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 500, description = "The members are unreadable", body = Problem),
))]
pub async fn list_members(
    State(state): State<AppState>,
    Path(league_id): Path<String>,
) -> Result<Json<Vec<MemberRow>>, Problem> {
    let listed = store_of(&state)
        .members(&league_id)
        .await
        .map_err(refused)?;
    let items = listed.into_iter().map(MemberRow::from).collect();
    Ok(Json(items))
}

/// Assigns one member a new role.
#[utoipa::path(put, path = "/api/v1/leagues/{league_id}/members/{user_id}",
    params(
        ("league_id" = String, Path, description = "The league to write"),
        ("user_id" = String, Path, description = "The member to move"),
    ),
    request_body = MemberRoleUpdate,
    responses(
    (status = 200, description = "The member as it now stands", body = MemberRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not assign roles", body = Problem),
    (status = 404, description = "The league or the member does not exist", body = Problem),
    (status = 422, description = "The role cannot be granted in a league", body = Problem),
))]
pub async fn assign_member_role(
    actor: LeagueActor,
    State(state): State<AppState>,
    request: NamedRequest<MemberRoleUpdate>,
) -> Result<Json<MemberRow>, Problem> {
    let update = MemberUpdate {
        league_id: &request.league_id,
        user_id: &request.named_id,
        role: &request.body.role,
        actor_id: &actor.0,
    };
    let row = store_of(&state)
        .assign_role(&update)
        .await
        .map_err(refused)?;
    Ok(Json(MemberRow::from(row)))
}

/// Takes one member out of the league.
#[utoipa::path(delete, path = "/api/v1/leagues/{league_id}/members/{user_id}",
    params(
        ("league_id" = String, Path, description = "The league to write"),
        ("user_id" = String, Path, description = "The member to remove"),
    ),
    responses(
    (status = 204, description = "The member leaves, the audit log says who"),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not remove members", body = Problem),
    (status = 404, description = "The member does not exist", body = Problem),
    (status = 422, description = "The league keeps its owner", body = Problem),
))]
pub async fn remove_member(
    actor: LeagueActor,
    State(state): State<AppState>,
    Path((league_id, user_id)): Path<(String, String)>,
) -> Result<StatusCode, Problem> {
    store_of(&state)
        .remove_member(&RemovedMember {
            league_id: &league_id,
            user_id: &user_id,
            actor_id: &actor.0,
        })
        .await
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Offers one address a role in the league, and returns the invitation link.
#[utoipa::path(post, path = "/api/v1/leagues/{league_id}/invitations",
    params(("league_id" = String, Path, description = "The league to invite into")),
    request_body = InvitationSummary,
    responses(
    (status = 201, description = "The invitation and the link its token carries", body = InvitationGrantRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not invite", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 422, description = "The address or the role is outside the grammar", body = Problem),
))]
pub async fn create_invitation(
    actor: LeagueActor,
    State(state): State<AppState>,
    request: LeagueRequest<InvitationSummary>,
) -> Result<(StatusCode, Json<InvitationGrantRow>), Problem> {
    let offer = request.body;
    let granted = store_of(&state)
        .invite(&InvitationGrant {
            league_id: &request.league_id,
            email: &offer.email,
            role: &offer.role,
            invited_by: &actor.0,
        })
        .await
        .map_err(refused)?;
    let body = InvitationGrantRow {
        invitation_id: granted.invitation_id,
        email: granted.email,
        role: granted.role,
        invite_link: format!("{INVITATION_LINK_BASE}{}", granted.token),
        expires_at: granted.expires_at.to_string(),
    };
    Ok((StatusCode::CREATED, Json(body)))
}

/// Lists one league's invitations.
#[utoipa::path(get, path = "/api/v1/leagues/{league_id}/invitations",
    params(("league_id" = String, Path, description = "The league to read")),
    responses(
    (status = 200, description = "The invitations, newest first", body = [InvitationRow]),
    (status = 401, description = "The session expired", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 500, description = "The invitations are unreadable", body = Problem),
))]
pub async fn list_invitations(
    State(state): State<AppState>,
    Path(league_id): Path<String>,
) -> Result<Json<Vec<InvitationRow>>, Problem> {
    let listed = store_of(&state)
        .invitations(&league_id)
        .await
        .map_err(refused)?;
    let items = listed.into_iter().map(InvitationRow::from).collect();
    Ok(Json(items))
}

/// Accepts one invitation link, joining the league it opens.
#[utoipa::path(post, path = "/api/v1/leagues/{league_id}/invitations/{token}/accept",
    params(
        ("league_id" = String, Path, description = "The league the link opens"),
        ("token" = String, Path, description = "The token the link carries"),
    ),
    responses(
    (status = 200, description = "The league the caller joined", body = LeagueRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 404, description = "No invitation carries that token", body = Problem),
    (status = 409, description = "The link already answered, expired, or was revoked", body = Problem),
    (status = 422, description = "The link carries another address", body = Problem),
))]
pub async fn accept_invitation(
    actor: LeagueActor,
    State(state): State<AppState>,
    Path((league_id, token)): Path<(String, String)>,
) -> Result<Json<LeagueRow>, Problem> {
    let joined = store_of(&state)
        .accept_invitation(&InvitationAcceptance {
            token: &token,
            user_id: &actor.0,
            accepted_at: time::OffsetDateTime::now_utc(),
        })
        .await
        .map_err(refused)?;
    let row = store_of(&state)
        .league(&joined)
        .await
        .map_err(refused)?
        .ok_or_else(|| Problem::from_type(ProblemType::Internal))?;
    let _ = league_id;
    Ok(Json(LeagueRow::from(row)))
}

/// Closes one invitation the league no longer offers.
#[utoipa::path(post, path = "/api/v1/leagues/{league_id}/invitations/{invitation_id}/revoke",
    params(
        ("league_id" = String, Path, description = "The league to write"),
        ("invitation_id" = String, Path, description = "The invitation to close"),
    ),
    responses(
    (status = 204, description = "The invitation is closed"),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not invite", body = Problem),
    (status = 409, description = "The invitation already answered", body = Problem),
))]
pub async fn revoke_invitation(
    actor: LeagueActor,
    State(state): State<AppState>,
    Path((league_id, invitation_id)): Path<(String, String)>,
) -> Result<StatusCode, Problem> {
    store_of(&state)
        .revoke_invitation(&InvitationRevocation {
            league_id: &league_id,
            invitation_id: &invitation_id,
            actor_id: &actor.0,
        })
        .await
        .map_err(refused)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lists one league's join requests.
#[utoipa::path(get, path = "/api/v1/leagues/{league_id}/join-requests",
    params(("league_id" = String, Path, description = "The league to read")),
    responses(
    (status = 200, description = "The requests, newest first", body = [JoinRequestRow]),
    (status = 401, description = "The session expired", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 500, description = "The requests are unreadable", body = Problem),
))]
pub async fn list_join_requests(
    State(state): State<AppState>,
    Path(league_id): Path<String>,
) -> Result<Json<Vec<JoinRequestRow>>, Problem> {
    let listed = store_of(&state)
        .join_requests(&league_id)
        .await
        .map_err(refused)?;
    let items = listed.into_iter().map(JoinRequestRow::from).collect();
    Ok(Json(items))
}

/// Records one request to join a league.
#[utoipa::path(post, path = "/api/v1/leagues/{league_id}/join-requests",
    params(("league_id" = String, Path, description = "The league to join")),
    request_body = MembershipRequest,
    responses(
    (status = 201, description = "The request the manager recorded", body = JoinRequestRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 409, description = "The league takes no requests, or one is already pending", body = Problem),
    (status = 422, description = "The requested role cannot be granted", body = Problem),
))]
pub async fn create_join_request(
    actor: LeagueActor,
    State(state): State<AppState>,
    request: LeagueRequest<MembershipRequest>,
) -> Result<(StatusCode, Json<JoinRequestRow>), Problem> {
    let asked = request.body;
    let created = store_of(&state)
        .request_to_join(&JoinRequestGrant {
            league_id: &request.league_id,
            user_id: &actor.0,
            requested_role: &asked.requested_role,
            message: asked.message.as_deref(),
        })
        .await
        .map_err(refused)?;
    let stored = join_request_row(&state, &request.league_id, &created).await?;
    Ok((StatusCode::CREATED, Json(JoinRequestRow::from(stored))))
}

/// Reads one join request back by id, refusing a row the store lost.
async fn join_request_row(
    state: &AppState,
    league_id: &str,
    request_id: &str,
) -> Result<fantatt_jobs::leagues::JoinRequestRow, Problem> {
    let listed = store_of(state)
        .join_requests(league_id)
        .await
        .map_err(refused)?;
    listed
        .into_iter()
        .find(|row| row.request_id == request_id)
        .ok_or_else(|| Problem::from_type(ProblemType::Internal))
}

/// Answers one join request, granting the role it asked for on an approval.
#[utoipa::path(post, path = "/api/v1/leagues/{league_id}/join-requests/{request_id}",
    params(
        ("league_id" = String, Path, description = "The league to write"),
        ("request_id" = String, Path, description = "The request to answer"),
    ),
    request_body = JoinRequestDecision,
    responses(
    (status = 200, description = "The request as it now stands", body = JoinRequestRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 403, description = "The caller may not answer requests", body = Problem),
    (status = 404, description = "No request carries that id", body = Problem),
    (status = 409, description = "The request already answered", body = Problem),
))]
pub async fn answer_join_request(
    actor: LeagueActor,
    State(state): State<AppState>,
    request: NamedRequest<JoinRequestDecision>,
) -> Result<Json<JoinRequestRow>, Problem> {
    let answer = OrganizerAnswer {
        request_id: &request.named_id,
        approved: request.body.approved,
        organizer_id: &actor.0,
        answered_at: time::OffsetDateTime::now_utc(),
    };
    let row = store_of(&state)
        .answer_join_request(&answer)
        .await
        .map_err(refused)?;
    Ok(Json(JoinRequestRow::from(row)))
}

/// Reads one league's audit entries, newest first.
#[utoipa::path(get, path = "/api/v1/leagues/{league_id}/audit-log",
    params(
        ("league_id" = String, Path, description = "The league to read"),
        PaginationQuery,
    ),
    responses(
    (status = 200, description = "The audit entries, newest first", body = AuditPageRow),
    (status = 401, description = "The session expired", body = Problem),
    (status = 404, description = "No league carries that id", body = Problem),
    (status = 500, description = "The audit log is unreadable", body = Problem),
))]
pub async fn read_audit_log(
    State(state): State<AppState>,
    Path(league_id): Path<String>,
    Query(query): Query<models::PaginationQuery>,
) -> Result<Response, Problem> {
    let limit = query.limit.unwrap_or(AUDIT_PAGE_LIMIT).clamp(1, 200);
    let page = store_of(&state)
        .audit_entries(
            &league_id,
            AuditQuery {
                limit,
                before: query.before,
            },
        )
        .await
        .map_err(refused)?;
    let next = audit_next(&league_id, page.next_cursor);
    let body = AuditPageRow {
        items: page.items.iter().map(AuditEntryRow::from).collect(),
        next_cursor: page.next_cursor,
    };
    Ok(linked(Json(body).into_response(), next))
}

/// The location the next audit page opens from.
fn audit_next(league_id: &str, cursor: Option<i64>) -> Option<String> {
    cursor.map(|cursor| format!("/api/v1/leagues/{league_id}/audit-log?before={cursor}"))
}

/// The league one route names, beside the body it carries.
///
/// why: a route handler names at most three extractors, so the path and the
/// body of one request travel together.
pub struct LeagueRequest<T> {
    pub league_id: String,
    pub body: T,
}

impl<S, T> axum::extract::FromRequest<S> for LeagueRequest<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned,
{
    type Rejection = Problem;

    async fn from_request(
        request: axum::extract::Request,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let (mut parts, body) = request.into_parts();
        let Path(league_id) = Path::from_request_parts(&mut parts, state)
            .await
            .map_err(|_| unprocessable("E_RequestInvalid"))?;
        let bytes = axum::body::to_bytes(body, BODY_LIMIT)
            .await
            .map_err(|_| unprocessable("E_RequestInvalid"))?;
        let body = serde_json::from_slice(&bytes).map_err(|_| unprocessable("E_RequestInvalid"))?;
        Ok(Self { league_id, body })
    }
}

/// How many bytes one request body may carry.
const BODY_LIMIT: usize = 64 * 1024;

/// The league, one second id, and the body the route carries.
pub struct NamedRequest<T> {
    pub league_id: String,
    pub named_id: String,
    pub body: T,
}

impl<S, T> axum::extract::FromRequest<S> for NamedRequest<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned,
{
    type Rejection = Problem;

    async fn from_request(
        request: axum::extract::Request,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let (mut parts, body) = request.into_parts();
        let Path((league_id, named_id)) =
            Path::<(String, String)>::from_request_parts(&mut parts, state)
                .await
                .map_err(|_| unprocessable("E_RequestInvalid"))?;
        let bytes = axum::body::to_bytes(body, BODY_LIMIT)
            .await
            .map_err(|_| unprocessable("E_RequestInvalid"))?;
        let body = serde_json::from_slice(&bytes).map_err(|_| unprocessable("E_RequestInvalid"))?;
        Ok(Self {
            league_id,
            named_id,
            body,
        })
    }
}

impl From<&fantatt_jobs::leagues::AuditEntry> for AuditEntryRow {
    fn from(entry: &fantatt_jobs::leagues::AuditEntry) -> Self {
        Self {
            entry_id: entry.entry_id,
            actor_id: entry.actor_id.clone(),
            action: entry.action.clone(),
            entity_type: entry.entity_type.clone(),
            entity_id: entry.entity_id.clone(),
            payload: serde_json::from_str(&entry.payload).unwrap_or(serde_json::json!({})),
            prev_hash: entry.prev_hash.clone(),
            entry_hash: entry.entry_hash.clone(),
            created_at: entry.created_at.to_string(),
        }
    }
}
