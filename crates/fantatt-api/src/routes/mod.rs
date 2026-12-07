//! The router: declared routes first, route-level middleware inside the
//! session layer, then the global layers outward.

use std::sync::Arc;

use axum::Extension;
use axum::Router;
use axum::http::Method;
use axum::middleware::{from_fn, from_fn_with_state};
use axum::routing::{MethodRouter, delete, post};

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
    admin_declarations(discovery_declarations(shell), state)
}

/// why: the discovery reads serve anonymous visitors, so every one of them
/// declares the public capability beside the admin surface.
fn discovery_declarations(shell: DeclaredRouter<AppState>) -> DeclaredRouter<AppState> {
    let guard = discovery::discovery_guard();
    shell
        .route(
            "/api/v1/competitions",
            authz::get(discovery::list_competitions, guard.clone()),
        )
        .route(
            "/api/v1/competitions/{competition_id}",
            authz::get(discovery::competition_detail, guard.clone()),
        )
        .route(
            "/api/v1/competitions/{competition_id}/matchdays",
            authz::get(discovery::list_matchdays, guard.clone()),
        )
        .route(
            "/api/v1/matchdays/{matchday_id}",
            authz::get(discovery::matchday_detail, guard.clone()),
        )
        .route(
            "/api/v1/players",
            authz::get(discovery::list_players, guard.clone()),
        )
        .route(
            "/api/v1/players/{player_id}",
            authz::get(discovery::player_detail, guard.clone()),
        )
        .route(
            "/api/v1/players/{player_id}/appearances",
            authz::get(discovery::list_appearances, guard),
        )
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
