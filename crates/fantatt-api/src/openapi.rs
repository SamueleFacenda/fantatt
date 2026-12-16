//! The OpenAPI 3.1 document, derived from the annotated handlers.

use axum::Json;
use utoipa::OpenApi;

use crate::error::Problem;
use crate::routes::auth::CsrfToken;
use crate::routes::csp_report::{CspReport, ViolationReport};
use crate::routes::discovery::{
    AppearancePage, AppearanceSummary, CompetitionDetail, CompetitionPage, CompetitionSummary,
    CompetitionsQuery, MatchdayDetail, MatchdayPage, MatchdaySummary, PageQuery, PlayerDetail,
    PlayerPage, PlayerRef, PlayerSummary, PlayersQuery, RatingSummary, RuleCitation, ScoringInputs,
    SetScore, TeamSummary, TieSummary,
};
use crate::routes::health::HealthStatus;
use crate::routes::leagues::{
    AuditEntryRow, AuditPageRow, InvitationGrantRow, InvitationRow, InvitationSummary,
    JoinRequestDecision, JoinRequestRow, LeaguePage, LeagueRow, LeagueSettingsRow, LeagueSummary,
    LeagueTransition, LeagueUpdate, MemberRoleUpdate, MemberRow, MembershipRequest, MoneyRow,
    NewLeague,
};
use crate::routes::reconciliation::{
    AmbiguityItem, AmbiguityQueue, CandidatePlayer, ResolutionConfirmation, ResolutionRequest,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Fantatt API",
        description = "Fantatt fantasy table tennis",
        version = "0.1.0"
    ),
    paths(
        crate::routes::health::healthz,
        crate::routes::auth::issue_csrf_token,
        crate::routes::auth::revoke_session,
        crate::routes::csp_report::report_violation,
        crate::routes::discovery::list_competitions,
        crate::routes::discovery::competition_detail,
        crate::routes::discovery::list_matchdays,
        crate::routes::discovery::matchday_detail,
        crate::routes::discovery::list_players,
        crate::routes::discovery::player_detail,
        crate::routes::discovery::list_appearances,
        crate::routes::reconciliation::list_ambiguities,
        crate::routes::reconciliation::resolve_ambiguity,
        crate::routes::leagues::list_leagues,
        crate::routes::leagues::create_league,
        crate::routes::leagues::read_league,
        crate::routes::leagues::update_league,
        crate::routes::leagues::delete_league,
        crate::routes::leagues::change_league_state,
        crate::routes::leagues::list_members,
        crate::routes::leagues::assign_member_role,
        crate::routes::leagues::remove_member,
        crate::routes::leagues::create_invitation,
        crate::routes::leagues::list_invitations,
        crate::routes::leagues::accept_invitation,
        crate::routes::leagues::revoke_invitation,
        crate::routes::leagues::list_join_requests,
        crate::routes::leagues::create_join_request,
        crate::routes::leagues::answer_join_request,
        crate::routes::leagues::read_audit_log,
        openapi_document,
    ),
    components(schemas(
        Problem,
        HealthStatus,
        CsrfToken,
        CspReport,
        ViolationReport,
        AmbiguityQueue,
        AmbiguityItem,
        CandidatePlayer,
        ResolutionRequest,
        ResolutionConfirmation,
        CompetitionPage,
        CompetitionSummary,
        CompetitionDetail,
        MatchdayPage,
        MatchdaySummary,
        MatchdayDetail,
        TieSummary,
        TeamSummary,
        SetScore,
        AppearancePage,
        AppearanceSummary,
        ScoringInputs,
        RuleCitation,
        PlayerRef,
        PlayerPage,
        PlayerSummary,
        PlayerDetail,
        RatingSummary,
        CompetitionsQuery,
        PlayersQuery,
        PageQuery,
        LeaguePage,
        LeagueRow,
        LeagueSettingsRow,
        LeagueSummary,
        LeagueTransition,
        LeagueUpdate,
        MoneyRow,
        NewLeague,
        MemberRow,
        MemberRoleUpdate,
        MembershipRequest,
        InvitationRow,
        InvitationSummary,
        InvitationGrantRow,
        JoinRequestRow,
        JoinRequestDecision,
        AuditEntryRow,
        AuditPageRow,
    ))
)]
pub struct ApiDoc;

/// The document itself, served as JSON.
#[utoipa::path(get, path = "/openapi.json", responses(
    (status = 200, description = "The OpenAPI 3.1 document"),
))]
pub async fn openapi_document() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
