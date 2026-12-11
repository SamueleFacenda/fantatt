//! Golden cases for the scoring engine: every worked example of
//! docs/05-scoring-spec.md §8 beside the boundary cases the execution roadmap
//! names, each scored through the engine and compared with the case the
//! golden directory carries.
//!
//! Every unrounded value sits in the case as a string: the shortest text an
//! f64 round-trips through, which is the only form that carries the engine's
//! exact value rather than a neighbouring double a JSON number rounds to.

use std::path::Path;

use fantatt_scoring::matchday::MatchdayContribution;
use fantatt_scoring::{MatchdayInput, MatchdayScore};
use serde::Deserialize;

/// The number of cases the golden directory must carry, so a removed file
/// fails the suite instead of quietly narrowing what is verified.
const CASE_FLOOR: usize = 19;

/// One golden case as the directory carries it.
#[derive(Debug, Deserialize)]
struct GoldenCase {
    input: MatchdayInput,
    expected: ExpectedMatchday,
}

/// What the engine answers for the case's input.
#[derive(Debug, Deserialize)]
struct ExpectedMatchday {
    contribution: String,
    appearances: Vec<serde_json::Value>,
    match_points: String,
    team_win_bonus: String,
    doublet_bonus: String,
    total: String,
    total_stored: String,
    total_display: String,
}

#[test]
fn every_golden_case_scores_exactly_as_recorded() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut cases = 0;
    for entry in std::fs::read_dir(&directory).expect("golden directory") {
        let path = entry.expect("directory entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let case = read_case(&path);
        assert_case(
            &path,
            &case.expected,
            &fantatt_scoring::score_matchday(&case.input),
        );
        cases += 1;
    }
    assert!(cases >= CASE_FLOOR, "the golden set carries {cases} cases");
}

fn read_case(path: &Path) -> GoldenCase {
    let text = std::fs::read_to_string(path).expect("case text");
    serde_json::from_str(&text).expect("case parses")
}

fn assert_case(path: &Path, expected: &ExpectedMatchday, contribution: &MatchdayContribution) {
    let score = contribution.score();
    assert_eq!(
        contribution_name(contribution),
        expected.contribution,
        "{}",
        case_name(path)
    );
    assert_eq!(
        breakdowns(score),
        expected.appearances,
        "{}",
        case_name(path)
    );
    assert_totals(expected, score, &case_name(path));
}

fn assert_totals(expected: &ExpectedMatchday, score: &MatchdayScore, label: &str) {
    let unrounded_scores = [
        (&expected.match_points, score.match_points.raw()),
        (&expected.team_win_bonus, score.team_win_bonus.raw()),
        (&expected.doublet_bonus, score.doublet_bonus.raw()),
        (&expected.total, score.total().raw()),
    ];
    for (text, value) in unrounded_scores {
        assert_eq!(value, unrounded(text), "{label}");
    }
    assert_eq!(
        score.total().stored().to_string(),
        expected.total_stored,
        "{label}"
    );
    assert_eq!(score.total().display(), expected.total_display, "{label}");
}

fn case_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .expect("case name")
        .to_owned()
}

fn contribution_name(contribution: &MatchdayContribution) -> &'static str {
    match contribution {
        MatchdayContribution::Counted(_) => "counted",
        MatchdayContribution::Excluded(_) => "excluded",
    }
}

/// Every breakdown the engine traced, with each unrounded value carried as
/// its shortest exact text.
fn breakdowns(score: &MatchdayScore) -> Vec<serde_json::Value> {
    score
        .appearances
        .iter()
        .map(|scored| exact_text(&serde_json::to_value(scored.breakdown()).expect("serialize")))
        .collect()
}

/// Renders a value's numbers as the shortest text each one round-trips
/// through.
fn exact_text(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Number(number) => serde_json::Value::String(number.to_string()),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(exact_text).collect())
        }
        serde_json::Value::Object(entries) => serde_json::Value::Object(
            entries
                .iter()
                .map(|(key, item)| (key.clone(), exact_text(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The f64 a case records, read from the shortest text that round-trips.
fn unrounded(text: &str) -> f64 {
    text.parse().expect("an unrounded value")
}
