//! The router: declared routes first, route-level middleware inside the
//! session layer, then the global layers outward.

use std::sync::Arc;

use axum::Extension;
use axum::Router;
use axum::http::Method;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::{MethodRouter, delete, patch, post, put};

use fantatt_core::authz::Capability;

use crate::authz::{self, DeclaredRouter, Guard, guard};
use crate::error::{Problem, ProblemType};
use crate::middleware;
use crate::sessions;
use crate::state::AppState;

pub mod auth;
pub mod csp_report;
pub mod discovery;
pub mod health;
pub mod leagues;
pub mod reconciliation;

pub fn build_router(state: AppState) -> Router {
    let (routes, table) = shell_declarations(state.clone()).build();
    protected(routes, &table, state)
}

/// Applies the route-level middleware stack, authorization first among them,
/// then the global layers.
pub fn protected(router: Router<AppState>, table: &authz::RouteTable, state: AppState) -> Router {
    let routes = with_authorization(router, table, state.clone());
    harden(routes, state)
}

/// why: axum wraps each route as the layers are applied, so the declaration
/// table rides the last (outermost) layer and every inner middleware sees it.
fn with_authorization(
    router: Router<AppState>,
    table: &authz::RouteTable,
    state: AppState,
) -> Router<AppState> {
    router
        .route_layer(from_fn_with_state(
            state.clone(),
            middleware::session_lifetime::enforce_absolute_lifetime,
        ))
        .route_layer(from_fn_with_state(
            state.clone(),
            authz::enforce_authorization,
        ))
        .route_layer(from_fn_with_state(
            state.clone(),
            crate::rate_limit::enforce_rate_limits,
        ))
        .route_layer(from_fn_with_state(
            state.clone(),
            middleware::body_limit::reject_oversized_bodies,
        ))
        .route_layer(from_fn(middleware::idempotency::normalize_idempotency_key))
        .route_layer(middleware::body_limit::body_limit_layer(&state))
        .layer(Extension(Arc::new(table.clone())))
}

fn shell_declarations(state: AppState) -> DeclaredRouter<AppState> {
    let revoke = with_csrf(state.clone(), delete(auth::revoke_session));
    let shell = shell_routes(revoke);
    let discovered = discovery_declarations(shell);
    let admin = admin_declarations(discovered, state.clone());
    league_declarations(admin, &state)
}

/// The league reads, each with the capability it serves under.
#[allow(clippy::too_many_lines)]
fn league_reads(
    shell: DeclaredRouter<AppState>,
    guarded: impl Fn(Capability) -> Guard,
) -> DeclaredRouter<AppState> {
    shell
        .route(
            leagues::LEAGUE_PATH,
            authz::get(leagues::read_league, guarded(Capability::LeagueRead)),
        )
        .route(
            leagues::MEMBERS_PATH,
            authz::get(leagues::list_members, guarded(Capability::LeagueRead)),
        )
        .route(
            leagues::INVITATIONS_PATH,
            authz::get(leagues::list_invitations, guarded(Capability::LeagueRead)),
        )
        .route(
            leagues::JOIN_REQUESTS_PATH,
            authz::get(leagues::list_join_requests, guarded(Capability::LeagueRead)),
        )
        .route(
            leagues::AUDIT_PATH,
            authz::get(leagues::read_audit_log, guarded(Capability::LeagueRead)),
        )
}

/// why: the league surface declares one capability per route, so the
/// declaration table names what each of them serves under.
#[allow(clippy::too_many_lines)]
fn league_declarations(
    shell: DeclaredRouter<AppState>,
    state: &AppState,
) -> DeclaredRouter<AppState> {
    let league = authz::league("league_id");
    let guarded = |capability| authz::guard(capability, league);
    let reads = league_reads(shell, guarded);
    let listing = reads.route(
        leagues::LEAGUES_PATH,
        authz::get(
            leagues::list_leagues,
            authz::guard(Capability::Session, authz::platform()),
        ),
    );
    listing
        .route(
            leagues::LEAGUES_PATH,
            authz::DeclaredRoute::new(
                Method::POST,
                with_csrf(state.clone(), post(leagues::create_league)),
                authz::guard(Capability::Session, authz::platform()),
            ),
        )
        .route(
            leagues::LEAGUE_PATH,
            authz::DeclaredRoute::new(
                Method::PATCH,
                with_csrf(state.clone(), patch(leagues::update_league)),
                guarded(Capability::LeagueWrite),
            ),
        )
        .route(
            leagues::LEAGUE_PATH,
            authz::DeclaredRoute::new(
                Method::DELETE,
                with_csrf(state.clone(), delete(leagues::delete_league)),
                guarded(Capability::LeagueWrite),
            ),
        )
        .route(
            leagues::STATE_PATH,
            authz::DeclaredRoute::new(
                Method::POST,
                with_csrf(state.clone(), post(leagues::change_league_state)),
                guarded(Capability::LeagueWrite),
            ),
        )
        .route(
            leagues::MEMBER_ROLE_PATH,
            authz::DeclaredRoute::new(
                Method::PUT,
                with_csrf(state.clone(), put(leagues::assign_member_role)),
                guarded(Capability::LeagueWrite),
            ),
        )
        .route(
            leagues::MEMBER_ROLE_PATH,
            authz::DeclaredRoute::new(
                Method::DELETE,
                with_csrf(state.clone(), delete(leagues::remove_member)),
                guarded(Capability::LeagueWrite),
            ),
        )
        .route(
            leagues::INVITATIONS_PATH,
            authz::DeclaredRoute::new(
                Method::POST,
                with_csrf(state.clone(), post(leagues::create_invitation)),
                guarded(Capability::RostersWrite),
            ),
        )
        .route(
            leagues::INVITATION_ACCEPT_PATH,
            authz::DeclaredRoute::new(
                Method::POST,
                with_csrf(state.clone(), post(leagues::accept_invitation)),
                authz::guard(Capability::Session, authz::platform()),
            ),
        )
        .route(
            leagues::INVITATION_REVOKE_PATH,
            authz::DeclaredRoute::new(
                Method::POST,
                with_csrf(state.clone(), post(leagues::revoke_invitation)),
                guarded(Capability::RostersWrite),
            ),
        )
        .route(
            leagues::JOIN_REQUESTS_PATH,
            authz::DeclaredRoute::new(
                Method::POST,
                with_csrf(state.clone(), post(leagues::create_join_request)),
                authz::guard(Capability::Session, authz::platform()),
            ),
        )
        .route(
            leagues::JOIN_REQUEST_PATH,
            authz::DeclaredRoute::new(
                Method::POST,
                with_csrf(state.clone(), post(leagues::answer_join_request)),
                guarded(Capability::LeagueWrite),
            ),
        )
}

/// why: the discovery reads serve anonymous visitors, so every one of them
/// declares the public capability beside the admin surface.
fn discovery_declarations(shell: DeclaredRouter<AppState>) -> DeclaredRouter<AppState> {
    let guard = discovery::discovery_guard();
    let competition_list = authz::get(discovery::list_competitions, guard);
    let competition_detail = authz::get(discovery::competition_detail, guard);
    let competition_matchdays = authz::get(discovery::list_matchdays, guard);
    let matchday_detail = authz::get(discovery::matchday_detail, guard);
    let player_list = authz::get(discovery::list_players, guard);
    let player_detail = authz::get(discovery::player_detail, guard);
    let player_appearances = authz::get(discovery::list_appearances, guard);
    shell
        .route("/api/v1/competitions", competition_list)
        .route("/api/v1/competitions/{competition_id}", competition_detail)
        .route(discovery::MATCHDAYS_ROUTE, competition_matchdays)
        .route("/api/v1/matchdays/{matchday_id}", matchday_detail)
        .route("/api/v1/players", player_list)
        .route("/api/v1/players/{player_id}", player_detail)
        .route(discovery::APPEARANCES_ROUTE, player_appearances)
}
fn shell_routes(revoke: MethodRouter<AppState>) -> DeclaredRouter<AppState> {
    DeclaredRouter::new()
        .route("/healthz", authz::get(health::healthz, public_guard()))
        .route(
            "/auth/csrf",
            authz::get(auth::issue_csrf_token, public_guard()),
        )
        .route(
            "/auth/session",
            authz::DeclaredRoute::new(Method::DELETE, revoke, public_guard()),
        )
        .route(
            "/api/v1/csp-report",
            authz::post(csp_report::report_violation, public_guard()),
        )
        .route(
            "/openapi.json",
            authz::get(crate::openapi::openapi_document, public_guard()),
        )
}

/// why: the admin surface serves platform operators only, so every route under
/// it declares the capability a superadmin alone holds, with CSRF enforcement
/// on the mutating one.
fn admin_declarations(
    shell: DeclaredRouter<AppState>,
    state: AppState,
) -> DeclaredRouter<AppState> {
    let settle = with_csrf(state, post(reconciliation::resolve_ambiguity));
    shell
        .route(
            "/api/v1/admin/players/reconciliation",
            authz::get(reconciliation::list_ambiguities, admin_guard()),
        )
        .route(
            "/api/v1/admin/players/reconciliation/{queue_id}/resolve",
            authz::DeclaredRoute::new(Method::POST, settle, admin_guard()),
        )
}

/// A mutating route wrapped in the double-submit CSRF guard.
fn with_csrf<S>(state: AppState, route: MethodRouter<S>) -> MethodRouter<S>
where
    S: Clone + Send + Sync + 'static,
{
    route.layer(from_fn_with_state(state, middleware::csrf::enforce_csrf))
}

/// why: the shell routes serve anonymous visitors, so every one of them
/// declares the `public` capability until the first gated route lands.
fn public_guard() -> Guard {
    guard(Capability::Public, authz::platform())
}

/// The platform capability only a superadmin holds.
fn admin_guard() -> Guard {
    guard(Capability::PlatformAdmin, authz::platform())
}

fn harden(router: Router<AppState>, state: AppState) -> Router {
    router
        .layer(sessions::session_layer(&state))
        .fallback(route_not_found)
        .method_not_allowed_fallback(method_not_allowed)
        .layer(from_fn(
            middleware::problem_envelope::enforce_problem_envelope,
        ))
        .layer(from_fn(
            middleware::security_headers::attach_security_headers,
        ))
        .layer(from_fn(middleware::request_id::attach_request_id))
        .with_state(state)
}

async fn route_not_found() -> Problem {
    Problem::from_type(ProblemType::RouteNotFound)
}

async fn method_not_allowed() -> Problem {
    Problem::from_type(ProblemType::MethodNotAllowed)
}
