//! The engine over the committed golden cases: an entry point's rules decide
//! the case's document, the derived facts are what the engine says, and the
//! proof certificate re-checks against the program that produced it.

use std::path::{Path, PathBuf};

use fantatt_reasoning::engine::{self, Request, Verdict};

fn golden(entrypoint: &str, artifact: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("rules/fantatt-core/1.0.0/tests/golden")
        .join(entrypoint)
        .join(artifact)
}

fn evaluate(entrypoint: &str) -> engine::Evaluation {
    let request = Request {
        entrypoint: entrypoint.to_string(),
        rules_n3: read(rules_of(entrypoint)),
        documents: vec![read(golden(entrypoint, "input.ttl"))],
        graph_name: format!("data:{entrypoint}/derived/test"),
    };
    engine::evaluate(&request).expect("evaluation")
}

fn rules_of(entrypoint: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(format!("rules/fantatt-core/1.0.0/rules/{entrypoint}.n3"))
}

fn read(path: PathBuf) -> String {
    std::fs::read_to_string(path).expect("read file")
}

fn derived_of(entrypoint: &str) -> Vec<String> {
    evaluate(entrypoint).derived_lines()
}

fn rules_of_evaluation(evaluation: &engine::Evaluation) -> Vec<&str> {
    evaluation
        .rules_fired()
        .iter()
        .map(String::as_str)
        .collect()
}

fn codes_of(evaluation: &engine::Evaluation) -> Vec<&str> {
    evaluation
        .violations()
        .iter()
        .map(|violation| violation.code.as_str())
        .collect()
}

#[test]
fn the_roster_case_reports_its_size_and_tier_violations() {
    let evaluation = evaluate("roster.validate");
    assert_eq!(rules_of_evaluation(&evaluation), roster_fired_rules());
    assert_eq!(codes_of(&evaluation), ["E_RosterSize", "E_TierSlotCount"]);
    assert!(matches!(evaluation.verdict, Verdict::Invalid { .. }));
    let derived = derived_of("roster.validate");
    assert!(derives(&derived, "slot/b2-1", "r:eligible"));
    assert!(derives(&derived, "slot/b2-2", "r:eligible"));
}

/// The rules the roster case documents as firing, in order.
fn roster_fired_rules() -> [&'static str; 7] {
    [
        "roster.validate.squadSize",
        "roster.validate.slotTierMatchesPlayer",
        "roster.validate.noDuplicatePlayer",
        "roster.validate.noSharedPlayerInExclusiveLeague",
        "roster.validate.starterCountPerTier",
        "roster.validate.benchCountPerTier",
        "roster.validate.slotCountPerTier",
    ]
}

/// A derived line naming one subject and one predicate.
fn derives(derived: &[String], subject: &str, predicate: &str) -> bool {
    derived
        .iter()
        .any(|line| line.contains(subject) && line.contains(predicate))
}

/// A derived line naming one subject, one predicate, and one value.
fn derives_value(derived: &[String], expected: (&str, &str, &str)) -> bool {
    let (subject, predicate, value) = expected;
    derived
        .iter()
        .any(|line| line.contains(subject) && line.contains(predicate) && line.contains(value))
}

/// The rating chain, the base points, the contextual multipliers, the composed
/// points, and the matchday totals the scoring case derives.
const SCORED_FACTS: [(&str, &str, &str); 20] = [
    ("appearance/1", "opponentRatingAdjusted", "4425"),
    ("appearance/1", "ratingRatio", "0.8875"),
    ("appearance/1", "multiplier", "1.0"),
    ("appearance/2", "opponentRatingAdjusted", "4847"),
    ("appearance/2", "ratingRatio", "1.9425"),
    ("appearance/2", "multiplier", "1.9425"),
    ("appearance/1", "basePoints", "8"),
    ("appearance/3", "basePoints", "2"),
    ("appearance/4", "basePoints", "15"),
    ("appearance/1", "awayMultiplier", "1.2"),
    ("appearance/1", "deciderMultiplier", "1.3"),
    ("appearance/3", "comebackMultiplier", "1.0"),
    ("appearance/2", "points", "15.54"),
    ("appearance/1", "points", "16.224"),
    ("appearance/1", "pointsStored", "162240"),
    ("appearance/4", "pointsStored", "117000"),
    ("matchday/1", "teamWinBonus", "3.0"),
    ("matchday/1", "teamWinBonusStored", "30000"),
    ("matchday/1", "doubletBonusStored", "20000"),
    ("matchday/1", "matchdayPointsStored", "504640"),
];

/// The rules the scoring case documents as firing, in order: the year's opening
/// week does not reach this matchday, because the calendar holds an earlier date
/// inside the same year.
const SCORING_FIRED_RULES: [&str; 30] = [
    "scoring.matchday.adjustedOpponentRating",
    "scoring.matchday.unadjustedOpponentRating",
    "scoring.matchday.ratingMultiplier",
    "scoring.matchday.floorMultiplier",
    "scoring.matchday.basePointsB2Win",
    "scoring.matchday.basePointsB2Loss",
    "scoring.matchday.basePointsC1Win",
    "scoring.matchday.basePointsC1Loss",
    "scoring.matchday.basePointsC2Win",
    "scoring.matchday.basePointsC2Loss",
    "scoring.matchday.basePointsD1Win",
    "scoring.matchday.basePointsD1Loss",
    "scoring.matchday.basePointsD2Win",
    "scoring.matchday.basePointsD2Loss",
    "scoring.matchday.awayMultiplier",
    "scoring.matchday.homeMultiplier",
    "scoring.matchday.comebackMultiplier",
    "scoring.matchday.quietComebackMultiplier",
    "scoring.matchday.deciderMultiplier",
    "scoring.matchday.quietDeciderMultiplier",
    "scoring.matchday.singlesPoints",
    "scoring.matchday.doublesPoints",
    "scoring.matchday.pointsStored",
    "scoring.matchday.teamWinBonus",
    "scoring.matchday.noTeamWinBonus",
    "scoring.matchday.teamWinBonusStored",
    "scoring.matchday.doubletBonus",
    "scoring.matchday.doubletBonusStored",
    "scoring.matchday.matchdayPoints",
    "scoring.matchday.matchdayPointsStored",
];

#[test]
fn the_scoring_case_derives_its_score_facts() {
    let derived = derived_of("scoring.matchday");
    assert_eq!(derived.len(), 40, "{derived:?}");
    for appearance in ["appearance/1", "appearance/2"] {
        assert!(
            derives(&derived, appearance, "opponentRatingAdjusted"),
            "{appearance}"
        );
        assert!(derives(&derived, appearance, "ratingRatio"), "{appearance}");
        assert!(derives(&derived, appearance, "multiplier"), "{appearance}");
    }
    for expected in SCORED_FACTS {
        assert!(derives_value(&derived, expected), "{expected:?}");
    }
    assert!(!derives(&derived, "matchday/1", "excluded"));
}

#[test]
fn the_scoring_case_fires_every_rule_it_decides() {
    let evaluation = evaluate("scoring.matchday");
    assert_eq!(rules_of_evaluation(&evaluation), SCORING_FIRED_RULES);
    assert!(evaluation.violations().is_empty());
    assert!(matches!(evaluation.verdict, Verdict::Checked { .. }));
}

#[test]
fn the_auction_case_reports_the_outbid_bid() {
    let evaluation = evaluate("auction.bid");
    assert_eq!(
        rules_of_evaluation(&evaluation),
        vec!["auction.bid.bidValidity", "auction.bid.budgetCeiling"]
    );
    assert_eq!(codes_of(&evaluation), vec!["E_Outbid"]);
    let derived = derived_of("auction.bid");
    assert!(derives_value(&derived, ("lot/9", "winningBid", "bid/91")));
    assert!(!derives_value(&derived, ("lot/9", "winningBid", "bid/92")));
    assert!(derives_value(
        &derived,
        ("manager/3", "budgetRemaining", "80")
    ));
}

#[test]
fn the_standings_case_aggregates_its_scores() {
    let evaluation = evaluate("settle.standings");
    assert_eq!(
        rules_of_evaluation(&evaluation),
        vec![
            "settle.standings.matchdayScore",
            "settle.standings.monthStandings",
            "settle.standings.seasonStandings",
        ]
    );
    assert!(evaluation.violations().is_empty());
    let derived = derived_of("settle.standings");
    for score in ["matchdayScore", "monthStandings", "seasonStandings"] {
        assert!(
            derives_value(&derived, ("squad/7f2a", score, "24")),
            "{score}"
        );
    }
}

#[test]
fn a_derived_fact_lands_in_the_request_graph() {
    let evaluation = evaluate("settle.standings");
    let graph = oxigraph::model::GraphName::NamedNode(
        oxigraph::model::NamedNode::new("data:settle.standings/derived/test").expect("graph"),
    );
    assert_eq!(evaluation.quads.len(), 3);
    assert!(evaluation.quads.iter().all(|quad| quad.graph_name == graph));
}

#[test]
fn a_certificate_re_checks_against_the_program_that_produced_it() {
    for entrypoint in [
        "roster.validate",
        "scoring.matchday",
        "auction.bid",
        "settle.standings",
    ] {
        let request = Request {
            entrypoint: entrypoint.to_string(),
            rules_n3: read(rules_of(entrypoint)),
            documents: vec![read(golden(entrypoint, "input.ttl"))],
            graph_name: format!("data:{entrypoint}/derived/test"),
        };
        let evaluation = engine::evaluate(&request).expect("evaluation");
        let program = engine::proof::program_of(&request).expect("program");
        let report =
            engine::proof::check(&program, &evaluation.certificate).expect("check certificate");
        assert!(report.valid(), "{entrypoint} certificate does not check");
    }
}

#[test]
fn an_entry_point_that_does_not_exist_fails() {
    let request = Request {
        entrypoint: "missing.entrypoint".to_string(),
        rules_n3: "@prefix tt: <https://fantatt.org/ontology/tt#> .".to_string(),
        documents: Vec::new(),
        graph_name: "data:missing/derived/test".to_string(),
    };
    assert!(engine::evaluate(&request).is_err());
}
