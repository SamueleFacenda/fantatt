//! The wire shapes the league surface speaks: leagues, members, invitations,
//! join requests, and the audit log entries (docs/07-api-spec.md §5).

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use fantatt_core::league::{BenchSubstitution, LeagueSettingsSpec, LeagueState, RosterLockMode};
use fantatt_core::money::{Money, MoneyParseError};
use fantatt_jobs::leagues::{
    InvitationRow as StoredInvitation, JoinRequestRow as StoredRequest, LeagueRow as StoredLeague,
    LeagueSummary as StoredSummary, MemberRow as StoredMember,
};

/// One money amount on the wire: the units and the currency (docs/07 §1).
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MoneyRow {
    #[schema(example = 1000)]
    pub amount: u64,
    #[schema(example = "EUR")]
    pub unit: String,
}

impl From<&Money> for MoneyRow {
    fn from(money: &Money) -> Self {
        Self {
            amount: money.minor_units(),
            unit: money.currency().to_owned(),
        }
    }
}

impl MoneyRow {
    /// The value object the domain validates.
    pub fn money(&self) -> Result<Money, MoneyParseError> {
        Money::new(&self.unit, self.amount)
    }
}

/// What a caller states to create a league.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewLeague {
    #[schema(example = "Trentino Masters")]
    pub name: String,
    #[schema(example = 2027)]
    pub season_year: i32,
    #[schema(example = "exclusive")]
    pub ownership_mode: String,
    pub starting_budget: MoneyRow,
    pub competitions: Vec<String>,
    pub settings: LeagueSettingsRow,
}

/// The runtime configuration a league carries (docs/07-api-spec.md §5).
#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeagueSettingsRow {
    #[schema(example = 7)]
    pub resell_day_of_month: u8,
    #[schema(example = "submit-or-deadline")]
    pub roster_lock_mode: String,
    #[schema(example = 20)]
    pub lock_deadline_hour: u8,
    pub allow_week_one: bool,
    #[schema(example = "automatic")]
    pub bench_substitution: String,
}

impl LeagueSettingsRow {
    /// The value object the domain validates.
    pub fn spec(&self) -> Result<LeagueSettingsSpec, String> {
        let lock_mode = parse_lock_mode(&self.roster_lock_mode)?;
        let bench = parse_bench(&self.bench_substitution)?;
        Ok(LeagueSettingsSpec {
            resell_day_of_month: self.resell_day_of_month,
            roster_lock_mode: lock_mode,
            lock_deadline_hour: self.lock_deadline_hour,
            allow_week_one: self.allow_week_one,
            bench_substitution: bench,
        })
    }
}

/// The lock mode the wire spelling names.
fn parse_lock_mode(text: &str) -> Result<RosterLockMode, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "submit-or-deadline" => Ok(RosterLockMode::SubmitOrDeadline),
        "deadline-only" => Ok(RosterLockMode::DeadlineOnly),
        other => Err(other.to_owned()),
    }
}

/// The bench substitution the wire spelling names.
fn parse_bench(text: &str) -> Result<BenchSubstitution, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "automatic" => Ok(BenchSubstitution::Automatic),
        "manual" => Ok(BenchSubstitution::Manual),
        other => Err(other.to_owned()),
    }
}

/// The wire spelling one lock mode carries.
fn lock_mode_text(mode: RosterLockMode) -> String {
    match mode {
        RosterLockMode::SubmitOrDeadline => "submit-or-deadline".to_owned(),
        RosterLockMode::DeadlineOnly => "deadline-only".to_owned(),
    }
}

/// The wire spelling one bench substitution carries.
fn bench_text(bench: BenchSubstitution) -> String {
    match bench {
        BenchSubstitution::Automatic => "automatic".to_owned(),
        BenchSubstitution::Manual => "manual".to_owned(),
    }
}

impl From<&StoredLeague> for LeagueSettingsRow {
    fn from(league: &StoredLeague) -> Self {
        let settings = &league.settings;
        let lock_mode =
            serde_json::from_value::<RosterLockMode>(settings["rosterLockMode"].clone())
                .unwrap_or(RosterLockMode::SubmitOrDeadline);
        let bench =
            serde_json::from_value::<BenchSubstitution>(settings["benchSubstitution"].clone())
                .unwrap_or(BenchSubstitution::Automatic);
        Self {
            resell_day_of_month: league.resell_day_of_month(),
            roster_lock_mode: lock_mode_text(lock_mode),
            lock_deadline_hour: settings["lockDeadlineHour"].as_u64().unwrap_or(22) as u8,
            allow_week_one: settings["allowWeekOne"].as_bool().unwrap_or(false),
            bench_substitution: bench_text(bench),
        }
    }
}

/// One league as the reads return it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeagueRow {
    #[schema(example = "lg_01ARZ3XK7M0C4V6B8N2QWE9RTA")]
    pub league_id: String,
    pub name: String,
    pub slug: String,
    pub owner_id: String,
    pub season_year: i32,
    #[schema(example = "exclusive")]
    pub ownership_mode: String,
    #[schema(example = "DRAFT")]
    pub state: String,
    #[schema(example = json!({"amount": 1000, "unit": "EUR"}))]
    pub starting_budget: MoneyRow,
    pub competitions: Vec<String>,
    pub settings: LeagueSettingsRow,
}

impl From<StoredLeague> for LeagueRow {
    fn from(league: StoredLeague) -> Self {
        let state = league.state().to_string();
        let budget = Money::new(&league.budget_currency, league.budget_minor.max(0) as u64)
            .unwrap_or_else(|_| Money::new("EUR", 0).expect("a zero budget is valid money"));
        let starting_budget = MoneyRow::from(&budget);
        let settings = LeagueSettingsRow::from(&league);
        Self {
            league_id: league.league_id,
            name: league.name,
            slug: league.slug,
            owner_id: league.owner_id,
            season_year: league.season_year,
            ownership_mode: league.ownership_mode,
            state,
            starting_budget,
            competitions: league.competitions,
            settings,
        }
    }
}

/// One league in a list.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeagueSummary {
    pub league_id: String,
    pub name: String,
    pub slug: String,
    pub season_year: i32,
    pub state: String,
}

impl From<StoredSummary> for LeagueSummary {
    fn from(summary: StoredSummary) -> Self {
        Self {
            league_id: summary.league_id,
            name: summary.name,
            slug: summary.slug,
            season_year: summary.season_year,
            state: LeagueState::from_db_str(&summary.state)
                .unwrap_or(LeagueState::Draft)
                .to_string(),
        }
    }
}

/// One page of leagues.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeaguePage {
    pub items: Vec<LeagueSummary>,
    pub next_cursor: Option<String>,
}

/// What an organizer states to rename a league, replace its calendar, or
/// change its settings.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeagueUpdate {
    pub name: String,
    pub slug: String,
    pub season_year: i32,
    pub competitions: Vec<String>,
    pub settings: LeagueSettingsRow,
}

/// The lifecycle move one organizer asks for.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeagueTransition {
    #[schema(example = "AUCTION")]
    pub to: String,
}

/// One member as the reads return it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemberRow {
    pub user_id: String,
    pub display_name: String,
    pub email: String,
    #[schema(example = "MANAGER")]
    pub role: String,
    #[schema(example = "ACTIVE")]
    pub state: String,
    pub joined_at: String,
    pub remaining_budget: MoneyRow,
}

impl From<StoredMember> for MemberRow {
    fn from(member: StoredMember) -> Self {
        let zero = Money::new("EUR", 0).expect("a zero budget is valid money");
        let remaining = Money::new(
            &member.remaining_currency,
            member.remaining_minor.max(0) as u64,
        )
        .unwrap_or(zero);
        Self {
            user_id: member.user_id,
            display_name: member.display_name,
            email: member.email,
            role: member.role,
            state: member.state,
            joined_at: member.joined_at.to_string(),
            remaining_budget: MoneyRow::from(&remaining),
        }
    }
}

/// What an organizer states to move one member to another role.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MemberUpdate {
    #[schema(example = "COLLABORATOR")]
    pub role: String,
}

/// One invitation as the reads return it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InvitationRow {
    pub invitation_id: String,
    pub league_id: String,
    pub email: String,
    #[schema(example = "MANAGER")]
    pub role: String,
    #[schema(example = "PENDING")]
    pub state: String,
    pub invited_by: String,
    pub expires_at: String,
}

impl From<StoredInvitation> for InvitationRow {
    fn from(invitation: StoredInvitation) -> Self {
        Self {
            invitation_id: invitation.invitation_id,
            league_id: invitation.league_id,
            email: invitation.email,
            role: invitation.role,
            state: invitation.state,
            invited_by: invitation.invited_by,
            expires_at: invitation.expires_at.to_string(),
        }
    }
}

/// What an organizer states to invite one address.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InvitationSummary {
    pub email: String,
    #[schema(example = "MANAGER")]
    pub role: String,
}

/// The invitation the caller reads back, beside the token its link carries.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct InvitationGrantRow {
    pub invitation_id: String,
    pub email: String,
    #[schema(example = "MANAGER")]
    pub role: String,
    #[schema(example = "https://fantatt.org/join/0f1e...")]
    pub invite_link: String,
    pub expires_at: String,
}

/// One join request as the reads return it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequestRow {
    pub request_id: String,
    pub league_id: String,
    pub user_id: String,
    pub display_name: String,
    pub email: String,
    pub message: Option<String>,
    #[schema(example = "MANAGER")]
    pub requested_role: String,
    #[schema(example = "PENDING")]
    pub state: String,
    pub decided_by: Option<String>,
    pub created_at: String,
    pub responded_at: Option<String>,
}

impl From<StoredRequest> for JoinRequestRow {
    fn from(request: StoredRequest) -> Self {
        Self {
            request_id: request.request_id,
            league_id: request.league_id,
            user_id: request.user_id,
            display_name: request.display_name,
            email: request.email,
            message: request.message,
            requested_role: request.requested_role,
            state: request.state,
            decided_by: request.decided_by,
            created_at: request.created_at.to_string(),
            responded_at: request.responded_at.map(|at| at.to_string()),
        }
    }
}

/// What a manager states to ask to join a league.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MembershipRequest {
    #[schema(example = "MANAGER")]
    pub requested_role: String,
    pub message: Option<String>,
}

/// What an organizer states to answer one request with.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct JoinRequestDecision {
    pub approved: bool,
}

/// One audit entry as the reads return it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntryRow {
    pub entry_id: i64,
    pub actor_id: Option<String>,
    #[schema(example = "league.state_changed")]
    pub action: String,
    pub entity_type: Option<String>,
    pub entity_id: Option<String>,
    pub payload: serde_json::Value,
    pub prev_hash: String,
    pub entry_hash: String,
    pub created_at: String,
}

/// One page of audit entries, newest first.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuditPageRow {
    pub items: Vec<AuditEntryRow>,
    pub next_cursor: Option<i64>,
}

/// The page query values every list endpoint accepts.
#[derive(Debug, Deserialize, IntoParams)]
pub struct PaginationQuery {
    #[param(example = 50)]
    pub limit: Option<i64>,
    #[param(example = 12)]
    pub before: Option<i64>,
}
