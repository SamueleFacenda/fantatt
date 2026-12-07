//! One recorded matchday, derived into the rows the read model stores.
//!
//! Every field a recorded surface states travels verbatim; the flags and the
//! defaulted values are derived here, in one place, from the rules
//! docs/05-scoring-spec.md §8 states as the scoring inputs. Nothing is
//! invented: where a surface is silent (a player's gender, an opponent's
//! rating, a leg the calendar does not score) the derived row carries the
//! absence, not a guess.

use serde_json::Value;

use crate::discovery::seed::{
    AppearanceSeed, CompetitionSeed, DerivedMatchday, DerivedTie, MatchdaySeed, PlayerSeed,
    ScoringInputs, Side, TieSeed,
};

/// The tie format the recorded Serie A referti print: five ties per team
/// match. why: no recorded surface states the format, and the column is not
/// nullable, so the seed carries the one the corpus shows (docs/06 §3.4).
pub const DEFAULT_FORMAT: &str = "SWAYTHLING";

/// One recorded matchday as the seed reads it: the referto's rows, the two
/// societies, and the calendar facts that give a tie its venue sense and team
/// outcome.
pub struct MatchdayRecord {
    pub competition: CompetitionSeed,
    pub home_team: String,
    pub away_team: String,
    pub matchday: MatchdaySeed,
    /// The calendar's `(home, away)` team score for this matchday, when the
    /// recorded calendar states one; `None` while the leg is unplayed.
    pub team_score: Option<(u32, u32)>,
    /// Every tie the referto kept, in the order it prints them.
    pub rows: Vec<MatchRow>,
    /// Every player the rows name, with what a surface states about them.
    pub players: Vec<PlayerSeed>,
}

/// One tie of the referto: the players of each side and the set scores in the
/// referto's own `(home, away)` orientation.
pub struct MatchRow {
    pub ordinal: u32,
    /// One normalised name for a singles tie; the pair for a doubles tie, the
    /// portal's `MOTTA L - RIZZO A` cell split into two names.
    pub home_players: Vec<String>,
    pub away_players: Vec<String>,
    pub sets: Vec<(u8, u8)>,
}

/// The status one matchday reads as: no kept tie is a matchday that has not
/// been played, a calendar score over the kept ties is a complete one, and
/// kept ties the calendar does not score yet are a partial matchday.
pub fn matchday_status(rows: usize, team_score: Option<(u32, u32)>) -> String {
    match (rows, team_score) {
        (0, _) => "SCHEDULED".to_owned(),
        (_, Some(_)) => "COMPLETE".to_owned(),
        (_, None) => "PARTIAL".to_owned(),
    }
}

/// Derives the rows one matchday seeds.
pub fn derive_matchday(record: &MatchdayRecord) -> DerivedMatchday {
    let rows = record.rows.len();
    let ties = record
        .rows
        .iter()
        .enumerate()
        .map(|(index, row)| derive_tie(record, row, index + 1 == rows))
        .collect();
    DerivedMatchday {
        competition: record.competition.clone(),
        teams: unique_societies(record),
        matchday: record.matchday.clone(),
        ties,
        players: record.players.clone(),
    }
}

/// The two societies of the referto, in first-seen order.
fn unique_societies(record: &MatchdayRecord) -> Vec<String> {
    let home = record.home_team.clone();
    let away = record.away_team.clone();
    if home == away {
        vec![home]
    } else {
        vec![home, away]
    }
}

/// One tie row beside the appearances each side plays.
fn derive_tie(record: &MatchdayRecord, row: &MatchRow, last: bool) -> DerivedTie {
    let context = TieContext {
        record,
        row,
        doubles: row.home_players.len() > 1 || row.away_players.len() > 1,
        last_row: last,
    };
    DerivedTie {
        tie: tie_seed(record, row),
        appearances: [Side::Home, Side::Away]
            .into_iter()
            .flat_map(|side| appearances(&context, side))
            .collect(),
    }
}

/// One tie row: the societies, the calendar's team scores, and the format the
/// recorded referti print.
fn tie_seed(record: &MatchdayRecord, row: &MatchRow) -> TieSeed {
    TieSeed {
        ordinal: row.ordinal,
        home_team: record.home_team.clone(),
        away_team: record.away_team.clone(),
        home_score: record.team_score.map(|(home, _)| home as i32),
        away_score: record.team_score.map(|(_, away)| away as i32),
        format: DEFAULT_FORMAT.to_owned(),
    }
}

/// One tie as its appearances derive from it: the matchday and row it belongs
/// to, whether the row reads as a doublet, and whether it is the referto's
/// last tie.
struct TieContext<'a> {
    record: &'a MatchdayRecord,
    row: &'a MatchRow,
    doubles: bool,
    last_row: bool,
}

/// The appearances one side of one tie plays: a single player for a singles
/// tie, one appearance per player of a doublet naming the partner.
fn appearances(context: &TieContext<'_>, side: Side) -> Vec<AppearanceSeed> {
    let players = players_of(context.row, side);
    (0..players.len())
        .map(|index| appearance(context, side, index))
        .collect()
}

/// The result one side of one tie reads as: the sets it won, the outcome they
/// give, and whether it won after losing the opening set.
struct SideOutcome {
    won: usize,
    lost: usize,
    outcome: &'static str,
    is_comeback: bool,
}

fn appearance(context: &TieContext<'_>, side: Side, index: usize) -> AppearanceSeed {
    let (players, outcome) = (players_of(context.row, side), side_outcome(context, side));
    AppearanceSeed {
        side,
        kind: kind_label(context.doubles).to_owned(),
        player: players[index].clone(),
        partner: partner(players, index),
        opponent: singles_opponent(players_of(context.row, side.opponent()), context.doubles),
        played: true,
        outcome: Some(outcome.outcome.to_owned()),
        sets_won: outcome.won as i32,
        sets_lost: outcome.lost as i32,
        scoreline: scoreline(context.row.sets.as_slice()),
        inputs: ScoringInputs {
            is_decider: decider(context.record, context.last_row),
            is_comeback: outcome.is_comeback,
            is_away: side.is_away(),
            is_team_win: team_win(context.record.team_score, side),
            is_doublet: players.len() > 1,
        },
    }
}

/// The players one side of one tie names.
fn players_of(row: &MatchRow, side: Side) -> &[String] {
    match side {
        Side::Home => &row.home_players,
        Side::Away => &row.away_players,
    }
}

fn side_outcome(context: &TieContext<'_>, side: Side) -> SideOutcome {
    let won = won_sets(context.row.sets.as_slice(), side);
    let lost = context.row.sets.len().saturating_sub(won);
    let outcome = SideOutcome {
        won,
        lost,
        outcome: if won > lost { "WIN" } else { "LOSS" },
        is_comeback: false,
    };
    SideOutcome {
        is_comeback: comeback(context.row.sets.as_slice(), side, &outcome),
        ..outcome
    }
}

/// The tie kind the row reads as.
fn kind_label(doubles: bool) -> &'static str {
    if doubles { "DOUBLES" } else { "SINGLES" }
}

/// The sets one side won in the referto's own orientation.
fn won_sets(sets: &[(u8, u8)], side: Side) -> usize {
    sets.iter()
        .filter(|(home, away)| match side {
            Side::Home => home > away,
            Side::Away => away > home,
        })
        .count()
}

/// The first-set loss a comeback claim reads: the side lost the opening set
/// and won the tie after it.
fn comeback(sets: &[(u8, u8)], side: Side, outcome: &SideOutcome) -> bool {
    let opening = match sets.first() {
        Some((home, away)) => match side {
            Side::Home => *home < *away,
            Side::Away => *away < *home,
        },
        None => return false,
    };
    outcome.won > outcome.lost && opening
}

/// The team win a stated calendar score gives one side.
fn team_win(score: Option<(u32, u32)>, side: Side) -> bool {
    match (score, side) {
        (Some((home, away)), Side::Home) => home > away,
        (Some((home, away)), Side::Away) => away > home,
        (None, _) => false,
    }
}

/// why: the referto's last tie decides the team match when the calendar
/// states a one-set team score over exactly the ties the referto kept, so the
/// flag reads the tie the printout proves rather than the last row alone.
fn decider(record: &MatchdayRecord, last: bool) -> bool {
    let Some((home, away)) = record.team_score else {
        return false;
    };
    let decided = home.abs_diff(away) == 1;
    let complete = u32::try_from(record.rows.len()).is_ok_and(|rows| home + away == rows);
    decided && complete && last
}

/// The other player of the doublet this appearance's partner is.
fn partner(players: &[String], index: usize) -> Option<String> {
    players
        .iter()
        .enumerate()
        .find(|(other, _)| *other != index)
        .map(|(_, name)| name.clone())
}

/// The opposing player a singles tie names; a doublet has no single opponent.
fn singles_opponent(opponents: &[String], doubles: bool) -> Option<String> {
    (!doubles).then(|| opponents.first().cloned()).flatten()
}

/// The set scores as the storage shape: one `{home, away}` object per set.
fn scoreline(sets: &[(u8, u8)]) -> Value {
    Value::Array(
        sets.iter()
            .map(|(home, away)| serde_json::json!({ "home": home, "away": away }))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn competition() -> CompetitionSeed {
        CompetitionSeed {
            kind: "CHAMPIONSHIP".to_owned(),
            region: "FITET".to_owned(),
            season_year: 41,
            division_tier: "C1".to_owned(),
            name: "Serie A/1 Gir.U".to_owned(),
            gender_band: "MIXED".to_owned(),
            source_uri: None,
        }
    }

    fn player(name: &str, gender: Option<&str>) -> PlayerSeed {
        PlayerSeed {
            name: name.to_owned(),
            fitet_person_id: None,
            gender: gender.map(str::to_owned),
        }
    }

    fn players() -> Vec<PlayerSeed> {
        vec![
            player("Puppo Andrea", Some("MALE")),
            player("Kozul Deni", Some("MALE")),
            player("Motta Lodovica", Some("FEMALE")),
            player("Rizzo Alessandro", Some("MALE")),
            player("Gacina Andrej", Some("MALE")),
            player("Abusev Artur", Some("MALE")),
        ]
    }

    /// The three ties one recorded referto of the corpus prints.
    fn rows() -> Vec<MatchRow> {
        vec![
            MatchRow {
                ordinal: 1,
                home_players: vec!["Puppo Andrea".to_owned()],
                away_players: vec!["Kozul Deni".to_owned()],
                sets: vec![(5, 11), (11, 9), (11, 7), (9, 11), (11, 8)],
            },
            MatchRow {
                ordinal: 2,
                home_players: vec!["Motta Lodovica".to_owned()],
                away_players: vec!["Rizzo Alessandro".to_owned()],
                sets: vec![(11, 6), (11, 8)],
            },
            MatchRow {
                ordinal: 3,
                home_players: vec!["Gacina Andrej".to_owned()],
                away_players: vec!["Abusev Artur".to_owned()],
                sets: vec![(11, 6), (5, 11), (9, 11)],
            },
        ]
    }

    /// One recorded referto: the Sassari matchday of the corpus.
    fn record(number: i32, team_score: Option<(u32, u32)>) -> MatchdayRecord {
        MatchdayRecord {
            competition: competition(),
            home_team: "TENNISTAVOLO SASSARI".to_owned(),
            away_team: "ASD MURAVERA TT".to_owned(),
            matchday: MatchdaySeed {
                number,
                scheduled_date: time::Date::from_calendar_date(2026, time::Month::September, 26)
                    .ok(),
                status: "COMPLETE".to_owned(),
                source_uri: None,
            },
            team_score,
            rows: rows(),
            players: players(),
        }
    }

    fn side_of(appearance: &AppearanceSeed, side: Side) -> bool {
        appearance.side == side
    }

    #[test]
    fn the_last_tie_of_a_one_set_team_score_is_the_decider() {
        let derived = derive_matchday(&record(3, Some((2, 1))));
        let tie = derived.ties.last().expect("the last tie");
        assert_eq!(derived.ties.len(), 3);
        assert!(tie.appearances.iter().all(|a| a.inputs.is_decider));
        let first = &derived.ties[0];
        assert!(first.appearances.iter().all(|a| !a.inputs.is_decider));
    }

    #[test]
    fn a_tie_won_after_the_opening_set_is_a_comeback() {
        let derived = derive_matchday(&record(3, Some((2, 1))));
        let first = &derived.ties[0];
        let home = first
            .appearances
            .iter()
            .find(|a| side_of(a, Side::Home))
            .expect("the home side");
        assert_eq!(home.outcome.as_deref(), Some("WIN"));
        assert!(home.inputs.is_comeback);
        assert!(home.inputs.is_team_win);
        let away = first
            .appearances
            .iter()
            .find(|a| side_of(a, Side::Away))
            .expect("the away side");
        assert!(away.inputs.is_away);
        assert!(!away.inputs.is_team_win);
        assert!(!away.inputs.is_comeback);
    }

    #[test]
    fn a_lost_tie_records_the_loss_and_the_sets() {
        let derived = derive_matchday(&record(3, Some((2, 1))));
        let last = &derived.ties[2];
        let home = last
            .appearances
            .iter()
            .find(|a| side_of(a, Side::Home))
            .expect("the home side");
        assert_eq!(home.outcome.as_deref(), Some("LOSS"));
        assert_eq!(home.sets_won, 1);
        assert_eq!(home.sets_lost, 2);
        assert_eq!(home.opponent.as_deref(), Some("Abusev Artur"));
        assert_eq!(
            home.scoreline,
            serde_json::json!([
                {"home": 11, "away": 6},
                {"home": 5, "away": 11},
                {"home": 9, "away": 11}
            ])
        );
    }

    #[test]
    fn a_doublet_reads_as_doubles_with_a_partner() {
        let mut with_pair = record(3, Some((2, 1)));
        with_pair.rows[0].home_players = vec!["Motta L".to_owned(), "Rizzo A".to_owned()];
        let derived = derive_matchday(&with_pair);
        let tie = &derived.ties[0];
        let pair: Vec<_> = tie
            .appearances
            .iter()
            .filter(|a| a.inputs.is_doublet)
            .collect();
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0].opponent, None);
        assert_eq!(pair[0].partner.as_deref(), Some("Rizzo A"));
        assert_eq!(pair[1].partner.as_deref(), Some("Motta L"));
        let singles = tie
            .appearances
            .iter()
            .find(|a| side_of(a, Side::Away))
            .expect("the away side");
        assert_eq!(singles.kind, "DOUBLES");
    }

    #[test]
    fn an_unscored_leg_claims_no_team_win() {
        let derived = derive_matchday(&record(3, None));
        let all = derived
            .ties
            .iter()
            .flat_map(|tie| tie.appearances.iter())
            .collect::<Vec<_>>();
        assert!(all.iter().all(|a| !a.inputs.is_team_win));
        assert!(all.iter().all(|a| !a.inputs.is_decider));
        assert_eq!(
            derived.ties[0].tie.home_score, None,
            "the tie carries the calendar's absence"
        );
    }

    #[test]
    fn the_matchday_status_reads_the_referti_the_page_kept() {
        assert_eq!(matchday_status(0, None), "SCHEDULED");
        assert_eq!(matchday_status(5, Some((3, 2))), "COMPLETE");
        assert_eq!(matchday_status(5, None), "PARTIAL");
    }
}
