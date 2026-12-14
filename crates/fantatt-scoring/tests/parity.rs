//! Rule parity: the scoring.matchday entry point of the rule bundle and the
//! Rust engine decide the same stored values for the same matchday.
//!
//! Every golden case the golden directory carries and every matchday the
//! proptests generate goes through both engines: the input converts to a
//! Turtle document the rules read, and the stored four-decimal facts the rules
//! derive are compared with the stored score the engine computes, the proof
//! certificate of each run re-checked (docs/18-execution-roadmap.md G2.2,
//! docs/04-reasoning-rules.md §9).

use std::path::Path;

use fantatt_core::appearance::{AppearanceKind, Outcome};
use fantatt_core::division::DivisionTier;
use fantatt_core::player::Gender;
use fantatt_core::rating::PROVISIONAL_RATING;
use fantatt_reasoning::engine::{self, Request};
use fantatt_rules::BundleSet;
use fantatt_scoring::appearance::{AppearanceConditions, AppearanceScoreInput};
use fantatt_scoring::ratio::Contestants;
use fantatt_scoring::{MatchdayContribution, MatchdayInput, score_matchday};
use proptest::prelude::*;
use serde::Deserialize;
use time::{Date, Month};

/// The number of cases the golden directory must carry, the floor the golden
/// suite names.
const CASE_FLOOR: usize = 19;

const BASE_IRI: &str = "https://fantatt.org/data";
const SCORED_MATCHDAY: &str = "https://fantatt.org/data/matchday/scored";

/// One golden case as the directory carries it: the input is what both engines
/// read, the recorded answers do not reach this suite, which decides the parity
/// on the engines' own terms.
#[derive(Debug, Deserialize)]
struct GoldenCase {
    input: MatchdayInput,
}

#[test]
fn every_golden_case_scores_identically_in_both_engines() {
    let rules = scoring_rules();
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut cases = 0;
    for entry in std::fs::read_dir(&directory).expect("golden directory") {
        let path = entry.expect("directory entry").path();
        if !is_case(&path) {
            continue;
        }
        let parity = parity_of(&rules, read_case(&path).input, &case_name(&path));
        parity.assert_same();
        cases += 1;
    }
    assert!(cases >= CASE_FLOOR, "the golden set carries {cases} cases");
}

fn is_case(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()) == Some("json")
}

fn parity_of(rules: &str, input: MatchdayInput, label: &str) -> Parity {
    let contribution = score_matchday(&input);
    let decision = decide(rules, &input);
    Parity {
        label: label.to_owned(),
        input,
        contribution,
        lines: decision.lines,
    }
}

fn read_case(path: &Path) -> GoldenCase {
    let text = std::fs::read_to_string(path).expect("case text");
    serde_json::from_str(&text).expect("case parses")
}

fn case_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .expect("case name")
        .to_owned()
}

/// The rules the scoring.matchday entry point carries, read from the discovered
/// bundle the conformance harness runs.
fn scoring_rules() -> String {
    let set = BundleSet::discover().expect("the rule bundles");
    let bundle = set
        .bundles()
        .expect("the bundles load")
        .into_iter()
        .find(|bundle| bundle.manifest().name == "fantatt-core")
        .expect("the fantatt-core bundle");
    bundle
        .files()
        .iter()
        .find(|file| file.relative == "rules/scoring.matchday.n3")
        .map(|file| String::from_utf8(file.bytes.clone()).expect("UTF-8 rules"))
        .expect("the scoring entry point")
}

/// One derivation over the document the input converts to, its certificate
/// re-checked against the program that produced it.
fn decide(rules: &str, input: &MatchdayInput) -> Decision {
    let request = Request {
        entrypoint: "scoring.matchday".to_string(),
        rules_n3: rules.to_string(),
        documents: vec![document(input)],
        graph_name: "data:scoring.matchday/derived/parity".to_string(),
    };
    let (_, program, run) = engine::derived(&request).expect("the rules decide the document");
    let program = program.to_n3().expect("the program renders");
    let report = engine::proof::check(&program, &run.proof).expect("the certificate parses");
    assert!(
        report.valid(),
        "the certificate does not check: {request:?}"
    );
    Decision { lines: run.lines }
}

struct Decision {
    lines: Vec<String>,
}

/// The two engines' answers for one input, asserted against each other.
struct Parity {
    label: String,
    input: MatchdayInput,
    contribution: MatchdayContribution,
    lines: Vec<String>,
}

impl Parity {
    fn assert_same(&self) {
        self.assert_appearances();
        self.assert_matchday();
        assert_eq!(
            self.excluded(),
            matches!(self.contribution, MatchdayContribution::Excluded(_)),
            "{}: the exclusion the rules and the engine decide",
            self.label
        );
    }

    /// The stored points of every appearance the player contested, in the
    /// order the input lists them.
    fn assert_appearances(&self) {
        let label = &self.label;
        let mut scored = self.contribution.score().appearances.iter();
        for (index, appearance) in self.input.appearances.iter().enumerate() {
            if !appearance.played {
                continue;
            }
            let points = scored.next().expect("a played appearance scores").points();
            let subject = format!("{BASE_IRI}/appearance/{index}");
            let stored = Stored {
                lines: &self.lines,
                subject: &subject,
                predicate: "r:pointsStored",
                value: points.stored().ten_thousandths(),
                tolerance: 0,
                label,
            };
            assert_stored(stored);
        }
    }

    fn assert_matchday(&self) {
        let label = &self.label;
        let score = self.contribution.score();
        let total = score.total().stored().ten_thousandths();
        assert_stored(Stored {
            lines: &self.lines,
            subject: SCORED_MATCHDAY,
            predicate: "r:matchdayPointsStored",
            value: total,
            tolerance: 1,
            label,
        });
        self.assert_bonuses(score, label);
        let contributing = if self.excluded() { 0 } else { total };
        assert!(
            (self.contribution.contributing().stored().ten_thousandths() - contributing).abs() <= 1,
            "{label}: the points the matchday contributes moved by more than one unit"
        );
    }

    fn assert_bonuses(&self, score: &fantatt_scoring::MatchdayScore, label: &str) {
        let bonuses = [
            ("r:teamWinBonusStored", score.team_win_bonus.stored()),
            ("r:doubletBonusStored", score.doublet_bonus.stored()),
        ];
        for (predicate, stored) in bonuses {
            assert_stored(Stored {
                lines: &self.lines,
                subject: SCORED_MATCHDAY,
                predicate,
                value: stored.ten_thousandths(),
                tolerance: 0,
                label,
            });
        }
    }

    fn excluded(&self) -> bool {
        let prefix = format!("<{SCORED_MATCHDAY}> r:excluded ");
        self.lines.iter().any(|line| line.starts_with(&prefix))
    }
}

/// One stored value the rules derive for one subject and predicate, beside the
/// number of ten-thousandth units the two engines may differ by.
struct Stored<'a> {
    lines: &'a [String],
    subject: &'a str,
    predicate: &'a str,
    value: i64,
    /// The units a summed value may carry: the rules sum the appearance points
    /// as exact decimals while the engine accumulates f64, so a matchday total
    /// landing exactly on a half-way ten-thousandth rounds one unit apart. A
    /// per-appearance value or a bonus is one arithmetic step and exact.
    tolerance: i64,
    label: &'a str,
}

fn assert_stored(expected: Stored<'_>) {
    let prefix = format!("<{}> {} ", expected.subject, expected.predicate);
    let found = expected
        .lines
        .iter()
        .find_map(|line| line.strip_prefix(&prefix)?.strip_suffix(" .")?.parse().ok());
    let found: i64 = found.expect("the rules derive the fact");
    assert!(
        (found - expected.value).abs() <= expected.tolerance,
        "{}: the {} fact moved to {found} from {}",
        expected.label,
        expected.predicate,
        expected.value
    );
}

/// One matchday as the Turtle document the scoring rules read: the scored
/// matchday node, one dated node per earlier date of the calendar, and one
/// appearance node carrying the player, the opponent, and the competition the
/// appearance was contested in.
fn document(input: &MatchdayInput) -> String {
    let prefix = "@prefix tt: <https://fantatt.org/ontology/tt#> .\n\
                  @prefix xsd: <http://www.w3.org/2001/XMLSchema#> .";
    let mut facts = vec![matchday_facts(input)];
    if input.team_won {
        facts.push(format!("<{SCORED_MATCHDAY}> tt:isTeamWin true ."));
    }
    facts.extend(input.played_before.iter().enumerate().map(|(index, date)| {
        format!(
            "<{BASE_IRI}/date/before/{index}> tt:scheduledDate {} .",
            date_literal(date)
        )
    }));
    facts.extend(
        input
            .appearances
            .iter()
            .enumerate()
            .map(|(index, appearance)| appearance_facts(index, appearance)),
    );
    format!("{prefix}\n{}", facts.join("\n"))
}

fn matchday_facts(input: &MatchdayInput) -> String {
    let date = date_literal(&input.date);
    format!("<{SCORED_MATCHDAY}> a tt:Matchday ; tt:number 1 ; tt:scheduledDate {date} .")
}

fn appearance_facts(index: usize, appearance: &AppearanceScoreInput) -> String {
    let subject = format!("{BASE_IRI}/appearance/{index}");
    let player = player_facts(
        &subject,
        appearance.contestants.player_rating,
        appearance.contestants.player_gender,
    );
    let opponent = opponent_facts(
        &subject,
        appearance.contestants.opponent_rating,
        appearance.contestants.opponent_gender,
    );
    let tier = appearance.tier.as_str();
    let block = appearance_block(&subject, tier, appearance);
    format!("{block}\n         {player}\n         {opponent}")
}

fn appearance_block(subject: &str, tier: &str, appearance: &AppearanceScoreInput) -> String {
    format!(
        "<{subject}> a tt:PlayerAppearance ;
           tt:player <{subject}/player> ;
           tt:opponent <{subject}/opponent> ;
           tt:matchday <{SCORED_MATCHDAY}> ;
           tt:inCompetition <{BASE_IRI}/competition/{tier}> ;
           {flags} .
         {competition}",
        flags = appearance_flags(appearance),
        competition = competition_facts(tier),
    )
}

fn appearance_flags(appearance: &AppearanceScoreInput) -> String {
    format!(
        "tt:appearanceKind {kind} ; tt:played {played} ; tt:outcome {outcome} ;
           tt:isAway {away} ; tt:isComeback {comeback} ; tt:isDecider {decider}",
        kind = kind_name(appearance.kind),
        played = appearance.played,
        outcome = outcome_name(appearance.outcome),
        away = appearance.conditions.is_away,
        comeback = appearance.conditions.is_comeback,
        decider = appearance.conditions.is_decider,
    )
}

fn competition_facts(tier: &str) -> String {
    format!("<{BASE_IRI}/competition/{tier}> a tt:Competition ; tt:divisionTier tt:{tier} .")
}

/// The scored player's node: an unstated rating plays provisionally, exactly
/// where the engine falls back to the provisional rating.
fn player_facts(subject: &str, rating: Option<i64>, gender: Option<Gender>) -> String {
    let node = format!(
        "<{subject}/player> a tt:Player ; tt:rating {rating}",
        rating = rating.unwrap_or(PROVISIONAL_RATING)
    );
    with_gender(node, gender)
}

/// The opponent's node: a source that names no opponent rating states none, so
/// the rating multiplier keeps its floor rather than a provisional value.
fn opponent_facts(subject: &str, rating: Option<i64>, gender: Option<Gender>) -> String {
    let node = format!("<{subject}/opponent> a tt:Player");
    let node = match rating {
        Some(rating) => format!("{node} ; tt:rating {rating}"),
        None => node,
    };
    with_gender(node, gender)
}

fn with_gender(node: String, gender: Option<Gender>) -> String {
    match gender {
        Some(gender) => format!("{node} ; tt:gender {} .", gender_name(gender)),
        None => format!("{node} ."),
    }
}

fn kind_name(kind: AppearanceKind) -> &'static str {
    match kind {
        AppearanceKind::Singles => "tt:Singles",
        AppearanceKind::Doubles => "tt:Doubles",
    }
}

fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Win => "tt:Win",
        Outcome::Loss => "tt:Loss",
    }
}

fn gender_name(gender: Gender) -> &'static str {
    match gender {
        Gender::Male => "tt:Male",
        Gender::Female => "tt:Female",
    }
}

fn date_literal(date: &Date) -> String {
    let month = u8::from(date.month());
    format!(
        "\"{}-{:02}-{:02}\"^^xsd:date",
        date.year(),
        month,
        date.day()
    )
}

fn tier() -> impl Strategy<Value = DivisionTier> {
    prop_oneof![
        Just(DivisionTier::B2),
        Just(DivisionTier::C1),
        Just(DivisionTier::C2),
        Just(DivisionTier::D1),
        Just(DivisionTier::D2),
    ]
}

fn kind() -> impl Strategy<Value = AppearanceKind> {
    prop_oneof![Just(AppearanceKind::Singles), Just(AppearanceKind::Doubles),]
}

fn outcome() -> impl Strategy<Value = Outcome> {
    prop_oneof![Just(Outcome::Win), Just(Outcome::Loss)]
}

fn rating() -> impl Strategy<Value = Option<i64>> {
    prop_oneof![Just(None), (1i64..=8000).prop_map(Some)]
}

fn gender() -> impl Strategy<Value = Option<Gender>> {
    prop_oneof![
        Just(None),
        Just(Some(Gender::Male)),
        Just(Some(Gender::Female)),
    ]
}

fn conditions() -> impl Strategy<Value = AppearanceConditions> {
    (any::<bool>(), any::<bool>(), any::<bool>()).prop_map(|(is_away, is_comeback, is_decider)| {
        AppearanceConditions {
            is_away,
            is_comeback,
            is_decider,
        }
    })
}

fn contestants() -> impl Strategy<Value = Contestants> {
    (rating(), rating(), gender(), gender()).prop_map(
        |(player_rating, opponent_rating, player_gender, opponent_gender)| Contestants {
            player_rating,
            opponent_rating,
            player_gender,
            opponent_gender,
        },
    )
}

fn appearance() -> impl Strategy<Value = AppearanceScoreInput> {
    (
        tier(),
        kind(),
        outcome(),
        any::<bool>(),
        contestants(),
        conditions(),
    )
        .prop_map(|(tier, kind, outcome, played, contestants, conditions)| {
            AppearanceScoreInput {
                tier,
                kind,
                outcome,
                played,
                contestants,
                conditions,
            }
        })
}

fn day() -> impl Strategy<Value = Date> {
    (2026i32..=2027, 1u8..=12, 1u8..=28).prop_map(|(year, month, day)| {
        Date::from_calendar_date(year, Month::try_from(month).expect("a month"), day)
            .expect("a valid date")
    })
}

fn matchday() -> impl Strategy<Value = MatchdayInput> {
    (
        prop::collection::vec(appearance(), 0..6),
        any::<bool>(),
        day(),
        prop::collection::vec(day(), 0..3),
    )
        .prop_map(
            |(appearances, team_won, date, played_before)| MatchdayInput {
                appearances,
                team_won,
                date,
                played_before,
            },
        )
}

// why: each case re-checks the derivation's certificate against the program
// that produced it, which costs a second derivation, so the generated set runs
// at half the determinism suite's breadth while the golden set covers every
// recorded boundary case.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn the_rules_and_the_engine_store_the_same_generated_score(input in matchday()) {
        let rules = scoring_rules();
        let contribution = score_matchday(&input);
        let decision = decide(&rules, &input);
        Parity {
            label: format!("{input:?}"),
            input,
            contribution,
            lines: decision.lines,
        }
        .assert_same();
    }
}
