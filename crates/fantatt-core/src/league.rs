use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::calendar::MonthYear;
use crate::error::DomainError;
use crate::ids::Identifier;
use crate::money::Money;
use crate::squad::SquadComposition;

/// How players are owned inside a league.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum OwnershipMode {
    /// Auction: at most one squad per league per month owns a player.
    Exclusive,
    /// Free pick: many squads may own the same player.
    Shared,
}

/// When a monthly roster locks for a manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RosterLockMode {
    /// A roster locks the moment it is submitted, or at the deadline.
    SubmitOrDeadline,
    /// A roster locks at the deadline hour, never on submission.
    DeadlineOnly,
}

/// How a bench player replaces a starter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BenchSubstitution {
    /// The engine substitutes without asking the manager.
    Automatic,
    /// The manager picks the substitute.
    Manual,
}

/// Lifecycle of a league.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LeagueState {
    Draft,
    Open,
    Auction,
    Rostering,
    Active,
    Archived,
}

impl OwnershipMode {
    /// Spelling stored in `fantatt.leagues.ownership_mode`.
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Exclusive => "EXCLUSIVE",
            Self::Shared => "SHARED",
        }
    }

    /// Parses a stored spelling back into an ownership mode.
    pub fn from_db_str(text: &str) -> Option<Self> {
        match text {
            "EXCLUSIVE" => Some(Self::Exclusive),
            "SHARED" => Some(Self::Shared),
            _ => None,
        }
    }
}

impl fmt::Display for LeagueState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_db_str())
    }
}

impl LeagueState {
    /// Spelling stored in `fantatt.leagues.state`.
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Draft => "DRAFT",
            Self::Open => "OPEN",
            Self::Auction => "AUCTION",
            Self::Rostering => "ROSTERING",
            Self::Active => "ACTIVE",
            Self::Archived => "ARCHIVED",
        }
    }

    /// Parses a stored spelling back into a lifecycle state.
    pub fn from_db_str(text: &str) -> Option<Self> {
        match text {
            "DRAFT" => Some(Self::Draft),
            "OPEN" => Some(Self::Open),
            "AUCTION" => Some(Self::Auction),
            "ROSTERING" => Some(Self::Rostering),
            "ACTIVE" => Some(Self::Active),
            "ARCHIVED" => Some(Self::Archived),
            _ => None,
        }
    }
}

/// Error produced when a league state transition is not allowed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("league cannot move from {from} to {to}")]
pub struct LeagueTransitionError {
    pub from: LeagueState,
    pub to: LeagueState,
}

/// The transitions any league may take: forward only, never skipping the
/// auction an exclusive league runs and never archiving mid-season.
pub fn transition_allowed(mode: OwnershipMode, from: LeagueState, to: LeagueState) -> bool {
    let forward = matches!(
        (from, to),
        (LeagueState::Draft, LeagueState::Open)
            | (LeagueState::Open, LeagueState::Auction)
            | (LeagueState::Open, LeagueState::Rostering)
            | (LeagueState::Auction, LeagueState::Rostering)
            | (LeagueState::Rostering, LeagueState::Active)
            | (LeagueState::Active, LeagueState::Archived)
    );
    // why: a shared league never auctions, and an exclusive one never rosters
    // before its auction did.
    forward
        && !(to == LeagueState::Auction && mode == OwnershipMode::Shared)
        && !(to == LeagueState::Rostering
            && from == LeagueState::Open
            && mode == OwnershipMode::Exclusive)
}

/// The league and its owner, plus the season it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeagueIdentity {
    league_id: Identifier,
    owner_id: Identifier,
    season_year: i32,
}

impl LeagueIdentity {
    pub fn new(league_id: Identifier, owner_id: Identifier, season_year: i32) -> Self {
        Self {
            league_id,
            owner_id,
            season_year,
        }
    }
}

/// Public naming of a league.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeagueNaming {
    name: String,
    slug: String,
}

impl LeagueNaming {
    pub fn new(name: &str, slug: &str) -> Self {
        Self {
            name: name.to_owned(),
            slug: slug.to_owned(),
        }
    }

    /// why: slugs are derived once and stored, so URLs never drift from names.
    pub fn slug_from(name: &str) -> String {
        name.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
            .map(str::to_ascii_lowercase)
            .collect::<Vec<_>>()
            .join("-")
    }
}

/// Roster rules a league enforces on its squads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RosterRules {
    composition: SquadComposition,
    resell_day_of_month: u8,
    ruleset_version: String,
}

impl RosterRules {
    pub fn new(
        composition: SquadComposition,
        resell_day_of_month: u8,
        ruleset_version: &str,
    ) -> Self {
        Self {
            composition,
            resell_day_of_month,
            ruleset_version: ruleset_version.to_owned(),
        }
    }

    pub fn composition(&self) -> SquadComposition {
        self.composition
    }

    pub fn ruleset_version(&self) -> &str {
        &self.ruleset_version
    }
}

/// The raw settings values a caller submits for a league.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeagueSettingsSpec {
    pub resell_day_of_month: u8,
    pub roster_lock_mode: RosterLockMode,
    pub lock_deadline_hour: u8,
    pub allow_week_one: bool,
    pub bench_substitution: BenchSubstitution,
}

/// The runtime configuration a league carries alongside its rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeagueSettings {
    resell_day_of_month: u8,
    roster_lock_mode: RosterLockMode,
    lock_deadline_hour: u8,
    allow_week_one: bool,
    bench_substitution: BenchSubstitution,
}

impl LeagueSettings {
    /// Validates the submitted values before the league adopts them.
    pub fn new(spec: LeagueSettingsSpec) -> Result<Self, DomainError> {
        let settings = Self {
            resell_day_of_month: spec.resell_day_of_month,
            roster_lock_mode: spec.roster_lock_mode,
            lock_deadline_hour: spec.lock_deadline_hour,
            allow_week_one: spec.allow_week_one,
            bench_substitution: spec.bench_substitution,
        };
        settings.validate()?;
        Ok(settings)
    }

    /// why: a day outside 1..=28 and an hour outside 0..=23 would roll the
    /// resell window into a month that does not contain it.
    pub fn validate(&self) -> Result<(), DomainError> {
        day_in_range(self.resell_day_of_month)?;
        hour_in_range(self.lock_deadline_hour)
    }

    pub fn resell_day_of_month(&self) -> u8 {
        self.resell_day_of_month
    }

    pub fn roster_lock_mode(&self) -> RosterLockMode {
        self.roster_lock_mode
    }

    pub fn lock_deadline_hour(&self) -> u8 {
        self.lock_deadline_hour
    }

    pub fn allow_week_one(&self) -> bool {
        self.allow_week_one
    }

    pub fn bench_substitution(&self) -> BenchSubstitution {
        self.bench_substitution
    }
}

impl Default for LeagueSettings {
    fn default() -> Self {
        Self {
            resell_day_of_month: 15,
            roster_lock_mode: RosterLockMode::SubmitOrDeadline,
            lock_deadline_hour: 22,
            allow_week_one: false,
            bench_substitution: BenchSubstitution::Automatic,
        }
    }
}

fn day_in_range(day: u8) -> Result<(), DomainError> {
    if (1..=28).contains(&day) {
        Ok(())
    } else {
        Err(DomainError::InvalidLeagueSetting {
            setting: "resellDayOfMonth",
            value: day.to_string(),
        })
    }
}

fn hour_in_range(hour: u8) -> Result<(), DomainError> {
    if hour <= 23 {
        Ok(())
    } else {
        Err(DomainError::InvalidLeagueSetting {
            setting: "lockDeadlineHour",
            value: hour.to_string(),
        })
    }
}

/// Money and ownership rules of a league.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeagueRules {
    ownership_mode: OwnershipMode,
    roster: RosterRules,
    starting_budget: Money,
}

impl LeagueRules {
    pub fn new(ownership_mode: OwnershipMode, roster: RosterRules, starting_budget: Money) -> Self {
        Self {
            ownership_mode,
            roster,
            starting_budget,
        }
    }
}

/// A manager-created fantasy league with rules, competitions, and members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct League {
    league_id: Identifier,
    owner_id: Identifier,
    season_year: i32,
    naming: LeagueNaming,
    rules: LeagueRules,
    competitions: Vec<Identifier>,
    settings: LeagueSettings,
    state: LeagueState,
    claims: HashSet<(MonthYear, Identifier)>,
}

impl League {
    pub fn new(spec: LeagueSpec) -> Self {
        Self {
            league_id: spec.identity.league_id,
            owner_id: spec.identity.owner_id,
            season_year: spec.identity.season_year,
            naming: spec.naming,
            rules: spec.rules,
            competitions: Vec::new(),
            settings: LeagueSettings::default(),
            state: LeagueState::Draft,
            claims: HashSet::new(),
        }
    }

    pub fn league_id(&self) -> &Identifier {
        &self.league_id
    }

    pub fn owner_id(&self) -> &Identifier {
        &self.owner_id
    }

    pub fn state(&self) -> LeagueState {
        self.state
    }

    pub fn ownership_mode(&self) -> OwnershipMode {
        self.rules.ownership_mode
    }

    pub fn starting_budget(&self) -> &Money {
        &self.rules.starting_budget
    }

    pub fn season_year(&self) -> i32 {
        self.season_year
    }

    pub fn name(&self) -> &str {
        &self.naming.name
    }

    pub fn slug(&self) -> &str {
        &self.naming.slug
    }

    pub fn competitions(&self) -> &[Identifier] {
        &self.competitions
    }

    pub fn settings(&self) -> &LeagueSettings {
        &self.settings
    }

    /// Replaces the runtime configuration, rejecting out-of-range values.
    pub fn configure_settings(&mut self, spec: LeagueSettingsSpec) -> Result<(), DomainError> {
        self.settings = LeagueSettings::new(spec)?;
        Ok(())
    }

    pub fn add_competition(&mut self, competition: Identifier) {
        if !self.competitions.contains(&competition) {
            self.competitions.push(competition);
        }
    }

    /// Claims a player for a month under the league's ownership mode.
    ///
    /// Exclusive leagues allow one claim per player per month (INV-4); shared
    /// leagues allow any number (INV-5).
    pub fn claim_player(
        &mut self,
        player: Identifier,
        month: MonthYear,
    ) -> Result<(), DomainError> {
        let taken = self.claims.contains(&(month, player.clone()));
        if taken && self.rules.ownership_mode == OwnershipMode::Exclusive {
            return Err(DomainError::PlayerAlreadyOwnedInMonth {
                player,
                league: self.league_id.clone(),
            });
        }
        self.claims.insert((month, player));
        Ok(())
    }

    pub fn release_player(&mut self, player: &Identifier, month: MonthYear) {
        if self.rules.ownership_mode == OwnershipMode::Exclusive {
            self.claims.remove(&(month, player.clone()));
        }
    }

    fn transition(&mut self, to: LeagueState) -> Result<(), LeagueTransitionError> {
        if transition_allowed(self.rules.ownership_mode, self.state, to) {
            self.state = to;
            Ok(())
        } else {
            Err(LeagueTransitionError {
                from: self.state,
                to,
            })
        }
    }

    pub fn open(&mut self) -> Result<(), LeagueTransitionError> {
        self.transition(LeagueState::Open)
    }

    pub fn start_auction(&mut self) -> Result<(), LeagueTransitionError> {
        self.transition(LeagueState::Auction)
    }

    pub fn start_rostering(&mut self) -> Result<(), LeagueTransitionError> {
        self.transition(LeagueState::Rostering)
    }

    pub fn activate(&mut self) -> Result<(), LeagueTransitionError> {
        self.transition(LeagueState::Active)
    }

    pub fn archive(&mut self) -> Result<(), LeagueTransitionError> {
        self.transition(LeagueState::Archived)
    }

    /// Moves the league to any forward state, applying the same rules the
    /// named transitions apply.
    pub fn move_to(&mut self, to: LeagueState) -> Result<(), LeagueTransitionError> {
        match to {
            LeagueState::Draft => self.transition(LeagueState::Draft),
            LeagueState::Open => self.open(),
            LeagueState::Auction => self.start_auction(),
            LeagueState::Rostering => self.start_rostering(),
            LeagueState::Active => self.activate(),
            LeagueState::Archived => self.archive(),
        }
    }

    /// why: the API validates a requested transition before it persists one,
    /// so the mode-specific guards stay in the named transitions and the check
    /// asks a clone instead of restating the table.
    pub fn can_transition(&self, to: LeagueState) -> bool {
        let mut probe = self.clone();
        probe.move_to(to).is_ok()
    }
}

/// Everything a league needs at creation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeagueSpec {
    identity: LeagueIdentity,
    naming: LeagueNaming,
    rules: LeagueRules,
}

impl LeagueSpec {
    pub fn new(identity: LeagueIdentity, naming: LeagueNaming, rules: LeagueRules) -> Self {
        Self {
            identity,
            naming,
            rules,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::DomainPrefix;
    use crate::squad::SquadComposition;
    use proptest::prelude::*;

    fn id(prefix: DomainPrefix, last: char) -> Identifier {
        let suffix = format!("01ARZ3XK7M0C4V6B8N2QWE9RT{last}");
        Identifier::new(prefix, &suffix).expect("valid id")
    }

    fn budget(minor_units: u64) -> Money {
        Money::new("EUR", minor_units).expect("valid money")
    }

    fn rules(mode: OwnershipMode) -> LeagueRules {
        LeagueRules::new(
            mode,
            RosterRules::new(SquadComposition::REGULATION, 15, "1.0.0"),
            budget(1000),
        )
    }

    fn league(mode: OwnershipMode) -> League {
        let spec = LeagueSpec::new(
            LeagueIdentity::new(
                id(DomainPrefix::League, 'A'),
                id(DomainPrefix::User, 'B'),
                2026,
            ),
            LeagueNaming::new("Fantabendoni", "fantabendoni"),
            rules(mode),
        );
        League::new(spec)
    }

    fn settings() -> LeagueSettingsSpec {
        LeagueSettingsSpec {
            resell_day_of_month: 7,
            roster_lock_mode: RosterLockMode::SubmitOrDeadline,
            lock_deadline_hour: 20,
            allow_week_one: false,
            bench_substitution: BenchSubstitution::Automatic,
        }
    }

    fn month() -> MonthYear {
        MonthYear::new(2026, 11).expect("valid month")
    }

    #[test]
    fn league_starts_in_draft() {
        let league = league(OwnershipMode::Exclusive);
        assert_eq!(league.state(), LeagueState::Draft);
        assert_eq!(league.starting_budget().minor_units(), 1000);
    }

    #[test]
    fn exclusive_mode_allows_one_claim_per_month() {
        let mut league = league(OwnershipMode::Exclusive);
        let player = id(DomainPrefix::Player, 'A');
        league
            .claim_player(player.clone(), month())
            .expect("first claim");
        assert_eq!(
            league.claim_player(player, month()),
            Err(DomainError::PlayerAlreadyOwnedInMonth {
                player: id(DomainPrefix::Player, 'A'),
                league: id(DomainPrefix::League, 'A'),
            })
        );
    }

    #[test]
    fn shared_mode_allows_many_claims() {
        let mut league = league(OwnershipMode::Shared);
        let player = id(DomainPrefix::Player, 'A');
        league.claim_player(player.clone(), month()).expect("first");
        league
            .claim_player(player, month())
            .expect("second is fine in shared mode");
    }

    #[test]
    fn releasing_frees_an_exclusive_claim() {
        let mut league = league(OwnershipMode::Exclusive);
        let player = id(DomainPrefix::Player, 'A');
        league.claim_player(player.clone(), month()).expect("first");
        league.release_player(&player, month());
        league
            .claim_player(player, month())
            .expect("claim again after release");
    }

    #[test]
    fn league_states_round_trip_their_stored_spelling() {
        for state in every_state() {
            assert_eq!(LeagueState::from_db_str(state.as_db_str()), Some(state));
            assert_eq!(state.to_string(), state.as_db_str());
        }
        assert_eq!(LeagueState::from_db_str("STARTED"), None);
    }

    #[test]
    fn ownership_modes_round_trip_their_stored_spelling() {
        for mode in [OwnershipMode::Exclusive, OwnershipMode::Shared] {
            assert_eq!(OwnershipMode::from_db_str(mode.as_db_str()), Some(mode));
        }
        assert_eq!(OwnershipMode::from_db_str("FREE"), None);
    }

    #[test]
    fn the_settings_enumerations_serialize_kebab_case() {
        let spec = LeagueSettingsSpec {
            resell_day_of_month: 7,
            roster_lock_mode: RosterLockMode::DeadlineOnly,
            lock_deadline_hour: 20,
            allow_week_one: true,
            bench_substitution: BenchSubstitution::Manual,
        };
        let document = serde_json::to_value(&spec).expect("settings serialize");
        assert_eq!(document["roster_lock_mode"], "deadline-only");
        assert_eq!(document["bench_substitution"], "manual");
        let round_trip: LeagueSettingsSpec =
            serde_json::from_value(document).expect("settings deserialize");
        assert_eq!(round_trip.roster_lock_mode, RosterLockMode::DeadlineOnly);
        assert_eq!(round_trip.bench_substitution, BenchSubstitution::Manual);
    }

    #[test]
    fn the_transition_table_matches_the_named_transitions() {
        let states = every_state();
        for mode in [OwnershipMode::Exclusive, OwnershipMode::Shared] {
            for from in states {
                for to in states {
                    let mut league = league(mode);
                    league.state = from;
                    let named = league.move_to(to).is_ok();
                    assert_eq!(
                        transition_allowed(mode, from, to),
                        named,
                        "{mode:?} {from} -> {to}"
                    );
                }
            }
        }
    }

    fn every_state() -> [LeagueState; 6] {
        [
            LeagueState::Draft,
            LeagueState::Open,
            LeagueState::Auction,
            LeagueState::Rostering,
            LeagueState::Active,
            LeagueState::Archived,
        ]
    }

    #[test]
    fn lifecycle_moves_forward_only() {
        let mut exclusive = league(OwnershipMode::Exclusive);
        exclusive.open().expect("open");
        exclusive.start_auction().expect("auction");
        exclusive.start_rostering().expect("roster");
        exclusive.activate().expect("activate");
        exclusive.archive().expect("archive");
        assert!(exclusive.archive().is_err());
        let mut shared = league(OwnershipMode::Shared);
        shared.open().expect("open");
        assert!(
            shared.start_auction().is_err(),
            "shared leagues skip the auction"
        );
        shared.start_rostering().expect("roster");
    }

    #[test]
    fn settings_default_to_the_documented_values() {
        let settings = LeagueSettings::default();
        assert_eq!(settings.resell_day_of_month(), 15);
        assert_eq!(settings.lock_deadline_hour(), 22);
        assert_eq!(
            settings.roster_lock_mode(),
            RosterLockMode::SubmitOrDeadline
        );
        assert_eq!(settings.bench_substitution(), BenchSubstitution::Automatic);
        assert!(!settings.allow_week_one());
    }

    #[test]
    fn settings_reject_a_resell_day_outside_the_month() {
        let mut spec = settings();
        spec.resell_day_of_month = 31;
        assert_eq!(
            LeagueSettings::new(spec).map(|_| ()),
            Err(DomainError::InvalidLeagueSetting {
                setting: "resellDayOfMonth",
                value: "31".to_owned(),
            })
        );
    }

    #[test]
    fn settings_reject_a_lock_hour_outside_the_day() {
        let mut spec = settings();
        spec.lock_deadline_hour = 24;
        assert_eq!(
            LeagueSettings::new(spec).map(|_| ()),
            Err(DomainError::InvalidLeagueSetting {
                setting: "lockDeadlineHour",
                value: "24".to_owned(),
            })
        );
    }

    #[test]
    fn an_invalid_setting_leaves_the_league_untouched() {
        let mut league = league(OwnershipMode::Exclusive);
        let mut spec = settings();
        spec.resell_day_of_month = 0;
        assert_eq!(
            league.configure_settings(spec),
            Err(DomainError::InvalidLeagueSetting {
                setting: "resellDayOfMonth",
                value: "0".to_owned(),
            })
        );
        assert_eq!(league.settings(), &LeagueSettings::default());
        league
            .configure_settings(settings())
            .expect("valid settings");
        assert_eq!(league.settings().resell_day_of_month(), 7);
    }

    #[test]
    fn a_requested_transition_follows_the_named_one() {
        let mut exclusive = league(OwnershipMode::Exclusive);
        exclusive.open().expect("open");
        assert!(exclusive.can_transition(LeagueState::Auction));
        assert!(!exclusive.can_transition(LeagueState::Archived));
        exclusive.move_to(LeagueState::Auction).expect("auction");
        assert_eq!(exclusive.state(), LeagueState::Auction);
        let mut shared = league(OwnershipMode::Shared);
        shared.open().expect("open");
        assert!(
            !shared.can_transition(LeagueState::Auction),
            "shared leagues skip the auction"
        );
        assert!(shared.can_transition(LeagueState::Rostering));
    }

    #[test]
    fn slugs_are_kebab_case() {
        assert_eq!(
            LeagueNaming::slug_from("Fantabendoni 2026!"),
            "fantabendoni-2026"
        );
        assert_eq!(
            LeagueNaming::slug_from("Campionato C2 Trentino"),
            "campionato-c2-trentino"
        );
    }

    #[test]
    fn league_state_displays_documented_labels() {
        assert_eq!(LeagueState::Draft.to_string(), "DRAFT");
        assert_eq!(LeagueState::Open.to_string(), "OPEN");
        assert_eq!(LeagueState::Auction.to_string(), "AUCTION");
        assert_eq!(LeagueState::Rostering.to_string(), "ROSTERING");
        assert_eq!(LeagueState::Active.to_string(), "ACTIVE");
        assert_eq!(LeagueState::Archived.to_string(), "ARCHIVED");
    }

    #[test]
    fn league_exposes_its_identity_and_rules() {
        let league = league(OwnershipMode::Shared);
        assert_eq!(league.league_id(), &id(DomainPrefix::League, 'A'));
        assert_eq!(league.owner_id(), &id(DomainPrefix::User, 'B'));
        assert_eq!(league.ownership_mode(), OwnershipMode::Shared);
        let rules = RosterRules::new(SquadComposition::new(2, 1), 15, "3.1.0");
        assert_eq!(rules.composition().total_slots(), 15);
        assert_eq!(rules.ruleset_version(), "3.1.0");
    }

    #[test]
    fn competitions_are_registered_once() {
        let mut league = league(OwnershipMode::Exclusive);
        let competition = id(DomainPrefix::Competition, 'C');
        league.add_competition(competition.clone());
        league.add_competition(competition);
        assert_eq!(league.competitions.len(), 1);
    }

    #[test]
    fn exclusive_leagues_cannot_roster_before_the_auction() {
        let mut league = league(OwnershipMode::Exclusive);
        league.open().expect("open");
        assert_eq!(
            league.start_rostering(),
            Err(LeagueTransitionError {
                from: LeagueState::Open,
                to: LeagueState::Rostering,
            })
        );
    }

    proptest! {
        #[test]
        fn exclusive_claims_are_unique_per_month(
            players in prop::collection::hash_set("[0-9A-HJKMNP-TV-Z]{26}", 1..=8),
        ) {
            let mut league = league(OwnershipMode::Exclusive);
            let month = month();
            for player in &players {
                let identifier = Identifier::new(DomainPrefix::Player, player)?;
                league.claim_player(identifier.clone(), month)?;
                prop_assert!(league.claim_player(identifier, month).is_err());
            }
            prop_assert_eq!(league.claims.len(), players.len());
        }
    }
}
