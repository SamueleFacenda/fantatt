//! The response shapes the discovery reads serve (docs/07-api-spec.md §4).

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::{IntoParams, ToSchema};

/// The spec step the scoring inputs answer to.
const SCORING_SPEC: &str = "docs/05-scoring-spec.md";
const SCORING_SECTION: &str = "§8";

use fantatt_jobs::discovery::{
    AppearanceRow, CompetitionDetail as StoredCompetitionDetail, CompetitionRow,
    MatchdayDetail as StoredMatchdayDetail, MatchdayRow, PlayerDetail as StoredPlayerDetail,
    PlayerRow, RatingRow, TeamRef, TieRow,
};

#[derive(Debug, Serialize, ToSchema)]
pub struct CompetitionSummary {
    pub competition_id: String,
    pub kind: String,
    pub region: String,
    pub season_year: i32,
    pub division_tier: String,
    pub name: String,
    pub gender_band: String,
}

/// One page of competitions, with the cursor the next page opens with.
#[derive(Debug, Serialize, ToSchema)]
pub struct CompetitionPage {
    pub items: Vec<CompetitionSummary>,
    pub next_cursor: Option<String>,
}

/// One matchday as a list entry states it.
#[derive(Debug, Serialize, ToSchema)]
pub struct MatchdaySummary {
    pub matchday_id: String,
    pub competition_id: String,
    pub number: i32,
    pub scheduled_date: Option<String>,
    pub status: String,
}

/// One competition with every matchday it holds.
#[derive(Debug, Serialize, ToSchema)]
pub struct CompetitionDetail {
    pub competition: CompetitionSummary,
    pub matchdays: Vec<MatchdaySummary>,
}

/// One page of matchdays.
#[derive(Debug, Serialize, ToSchema)]
pub struct MatchdayPage {
    pub items: Vec<MatchdaySummary>,
    pub next_cursor: Option<String>,
}

/// One society as a tie names it.
#[derive(Debug, Serialize, ToSchema)]
pub struct TeamSummary {
    pub team_id: String,
    pub name: String,
}

/// One set as its scoreline states it.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct SetScore {
    pub home: u8,
    pub away: u8,
}

/// The scoring inputs one appearance carries: the flags
/// docs/05-scoring-spec.md §8 multiplies and adds beside the sets.
#[derive(Debug, Serialize, ToSchema)]
pub struct ScoringInputs {
    pub is_decider: bool,
    pub is_comeback: bool,
    pub is_away: bool,
    pub is_team_win: bool,
    pub is_doublet: bool,
}

/// The rule citation one appearance carries: the spec step and the content
/// address of the bundle that decides it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RuleCitation {
    pub spec: String,
    pub section: String,
    pub bundle: String,
    pub bundle_version: String,
    pub ruleset_version: String,
}

/// One player as an appearance names it.
#[derive(Debug, Serialize, ToSchema)]
pub struct PlayerRef {
    pub player_id: String,
    pub full_name: String,
}

/// One appearance as the read surface states it: the inputs the engine
/// consumes and the rule citation, with the derived points null until the
/// engine runs (G2.1).
#[derive(Debug, Serialize, ToSchema)]
pub struct AppearanceSummary {
    pub appearance_id: String,
    pub player: PlayerRef,
    pub kind: String,
    pub played: bool,
    pub outcome: Option<String>,
    pub sets: Vec<SetScore>,
    pub sets_won: Option<i32>,
    pub sets_lost: Option<i32>,
    pub opponent_rating: Option<i32>,
    pub is_away: bool,
    pub score: Option<f64>,
    pub inputs: ScoringInputs,
    pub rule: RuleCitation,
}

/// One tie of a matchday, with the appearances each side plays.
#[derive(Debug, Serialize, ToSchema)]
pub struct TieSummary {
    pub tie_id: String,
    pub home_team: Option<TeamSummary>,
    pub away_team: Option<TeamSummary>,
    pub home_score: Option<i32>,
    pub away_score: Option<i32>,
    pub winner_team_id: Option<String>,
    pub format: String,
    pub appearances: Vec<AppearanceSummary>,
}

/// One matchday with the ties its referto kept.
#[derive(Debug, Serialize, ToSchema)]
pub struct MatchdayDetail {
    pub matchday: MatchdaySummary,
    pub ties: Vec<TieSummary>,
}

/// One page of appearances.
#[derive(Debug, Serialize, ToSchema)]
pub struct AppearancePage {
    pub items: Vec<AppearanceSummary>,
    pub next_cursor: Option<String>,
}

/// One player as a list entry states it.
#[derive(Debug, Serialize, ToSchema)]
pub struct PlayerSummary {
    pub player_id: String,
    pub full_name: String,
    pub fitet_person_id: Option<String>,
    pub gender: Option<String>,
    pub provisional: bool,
}

/// One page of players.
#[derive(Debug, Serialize, ToSchema)]
pub struct PlayerPage {
    pub items: Vec<PlayerSummary>,
    pub next_cursor: Option<String>,
}

/// One rating value a classification snapshot stated.
#[derive(Debug, Serialize, ToSchema)]
pub struct RatingSummary {
    pub value: i32,
    pub as_of: String,
    pub source: String,
}

/// One player with the rating a classification stated and the recent
/// appearances the read surface lists beside the profile.
#[derive(Debug, Serialize, ToSchema)]
pub struct PlayerDetail {
    pub player: PlayerSummary,
    pub rating: Option<RatingSummary>,
    pub recent: Vec<AppearanceSummary>,
}

/// The competition list reads the discovery surface (docs/07 §4).
#[derive(Debug, Deserialize, IntoParams, ToSchema)]
pub struct CompetitionsQuery {
    #[param(example = "FITET")]
    pub region: Option<String>,
    #[param(example = "C1")]
    pub division_tier: Option<String>,
    #[param(example = 2026)]
    pub season_year: Option<i32>,
    #[param(example = "MALE")]
    pub gender_band: Option<String>,
    #[param(example = "CHAMPIONSHIP")]
    pub kind: Option<String>,
    pub limit: Option<String>,
    pub cursor: Option<String>,
}

/// The player search reads the discovery surface (docs/07 §4).
#[derive(Debug, Deserialize, IntoParams, ToSchema)]
pub struct PlayersQuery {
    #[param(example = "puppo")]
    pub search: Option<String>,
    pub limit: Option<String>,
    pub cursor: Option<String>,
}

/// The list reads the discovery surface, with its page cursor.
#[derive(Debug, Deserialize, IntoParams, ToSchema)]
pub struct PageQuery {
    pub limit: Option<String>,
    pub cursor: Option<String>,
}

impl CompetitionSummary {
    pub fn from_row(row: &CompetitionRow) -> Self {
        Self {
            competition_id: row.competition_id.clone(),
            kind: row.kind.clone(),
            region: row.region.clone(),
            season_year: row.season_year,
            division_tier: row.division_tier.clone(),
            name: row.name.clone(),
            gender_band: row.gender_band.clone(),
        }
    }
}

impl MatchdaySummary {
    pub fn from_row(row: &MatchdayRow) -> Self {
        Self {
            matchday_id: row.matchday_id.clone(),
            competition_id: row.competition_id.clone(),
            number: row.number,
            scheduled_date: row.scheduled_date.map(|date| date.to_string()),
            status: row.status.clone(),
        }
    }
}

impl PlayerSummary {
    pub fn from_row(row: &PlayerRow) -> Self {
        Self {
            player_id: row.player_id.clone(),
            full_name: row.full_name.clone(),
            fitet_person_id: row.fitet_person_id.clone(),
            gender: row.gender.clone(),
            provisional: row.provisional,
        }
    }
}

impl RatingSummary {
    fn from_row(row: &RatingRow) -> Self {
        Self {
            value: row.value,
            as_of: row.as_of.to_string(),
            source: row.source.clone(),
        }
    }
}

impl AppearanceSummary {
    pub fn from_row(row: &AppearanceRow) -> Self {
        Self {
            appearance_id: row.appearance_id.clone(),
            player: PlayerRef {
                player_id: row.player_id.clone(),
                full_name: row.player_name.clone(),
            },
            kind: row.kind.clone(),
            played: row.played,
            outcome: row.outcome.clone(),
            sets: sets_of(&row.scoreline),
            sets_won: row.sets_won,
            sets_lost: row.sets_lost,
            opponent_rating: row.opponent_rating,
            is_away: row.is_away,
            score: None,
            inputs: scoring_inputs(row),
            rule: rule_citation(),
        }
    }
}

/// The flags one stored appearance carries, as the read surface states them.
fn scoring_inputs(row: &AppearanceRow) -> ScoringInputs {
    ScoringInputs {
        is_decider: row.is_decider,
        is_comeback: row.is_comeback,
        is_away: row.is_away,
        is_team_win: row.is_team_win,
        is_doublet: row.is_doublet,
    }
}

/// The sets one stored scoreline states.
fn sets_of(scoreline: &Value) -> Vec<SetScore> {
    serde_json::from_value(scoreline.clone()).unwrap_or_default()
}

/// The rule citation every appearance carries: the spec step and the content
/// address of the committed bundle. why: the version is read once per process
/// from the rules directory, so every response names the same ruleset while
/// the process lives (docs/04-reasoning-rules.md §3).
pub fn rule_citation() -> RuleCitation {
    static CITATION: OnceLock<RuleCitation> = OnceLock::new();
    CITATION.get_or_init(load_citation).clone()
}

/// The citation the read surface carries when no committed bundle addresses
/// it: the spec step beside empty identities, so the shape stays whole.
fn empty_citation() -> RuleCitation {
    RuleCitation {
        spec: SCORING_SPEC.to_owned(),
        section: SCORING_SECTION.to_owned(),
        bundle: String::new(),
        bundle_version: String::new(),
        ruleset_version: String::new(),
    }
}

fn load_citation() -> RuleCitation {
    let bundle = fantatt_rules::BundleSet::discover()
        .ok()
        .and_then(|set| set.bundles().ok())
        .and_then(|bundles| bundles.into_iter().next());
    let Some(bundle) = bundle else {
        tracing::warn!("no committed rule bundle addresses the citation");
        return empty_citation();
    };
    RuleCitation {
        spec: SCORING_SPEC.to_owned(),
        section: SCORING_SECTION.to_owned(),
        bundle: bundle.name().to_owned(),
        bundle_version: bundle.version().to_owned(),
        ruleset_version: bundle.ruleset_version().as_str().to_owned(),
    }
}

/// One stored competition detail as the read surface states it.
pub fn competition_detail_public(detail: StoredCompetitionDetail) -> CompetitionDetail {
    CompetitionDetail {
        competition: CompetitionSummary::from_row(&detail.competition),
        matchdays: detail
            .matchdays
            .iter()
            .map(MatchdaySummary::from_row)
            .collect(),
    }
}

/// One stored matchday detail as the read surface states it.
pub fn matchday_detail_public(detail: StoredMatchdayDetail) -> MatchdayDetail {
    MatchdayDetail {
        matchday: MatchdaySummary::from_row(&detail.matchday),
        ties: detail.ties.iter().map(TieSummary::from_row).collect(),
    }
}

/// One stored player detail as the read surface states it.
pub fn player_detail_public(detail: StoredPlayerDetail) -> PlayerDetail {
    PlayerDetail {
        player: PlayerSummary::from_row(&detail.player),
        rating: detail.rating.as_ref().map(RatingSummary::from_row),
        recent: detail
            .recent
            .iter()
            .map(AppearanceSummary::from_row)
            .collect(),
    }
}

impl TieSummary {
    fn from_row(row: &TieRow) -> Self {
        Self {
            tie_id: row.tie_id.clone(),
            home_team: row.home_team.as_ref().map(TeamSummary::from_ref),
            away_team: row.away_team.as_ref().map(TeamSummary::from_ref),
            home_score: row.home_score,
            away_score: row.away_score,
            winner_team_id: row.winner_team_id.clone(),
            format: row.format.clone(),
            appearances: row
                .appearances
                .iter()
                .map(AppearanceSummary::from_row)
                .collect(),
        }
    }
}

impl TeamSummary {
    fn from_ref(team: &TeamRef) -> Self {
        Self {
            team_id: team.team_id.clone(),
            name: team.name.clone(),
        }
    }
}

/// The competition summaries one stored page carries.
pub fn competition_summaries(rows: &[CompetitionRow]) -> Vec<CompetitionSummary> {
    rows.iter().map(CompetitionSummary::from_row).collect()
}

/// The matchday summaries one stored page carries.
pub fn matchday_summaries(rows: &[MatchdayRow]) -> Vec<MatchdaySummary> {
    rows.iter().map(MatchdaySummary::from_row).collect()
}

/// The appearance summaries one stored page carries.
pub fn appearance_summaries(rows: &[AppearanceRow]) -> Vec<AppearanceSummary> {
    rows.iter().map(AppearanceSummary::from_row).collect()
}

/// The player summaries one stored page carries.
pub fn player_summaries(rows: &[PlayerRow]) -> Vec<PlayerSummary> {
    rows.iter().map(PlayerSummary::from_row).collect()
}
