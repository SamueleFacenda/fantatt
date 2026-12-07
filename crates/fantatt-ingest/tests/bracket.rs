//! The bracket golden suite: every recorded tabellone home and section page
//! parses to the canonical record committed beside the giornata goldens, a
//! partial bracket is refused with its counts, and the structures the
//! portal prints once in a while — a walkover marker, a third-place branch,
//! a retired tie — are asserted by name.

use fantatt_fixtures::FixtureSet;
use fantatt_fixtures::capture::SurfaceKind;
use fantatt_ingest::bracket::{
    BracketCoordinates, BracketParseError, BracketPhase, ParsedBracketSection, ParsedTabelloneHome,
    parse_bracket_section, parse_tabellone_home,
};
use fantatt_ingest::uri::Uri;

/// The recorded fixture set.
fn set() -> FixtureSet {
    FixtureSet::discover().expect("fixture tree")
}

/// Where the golden records of this crate are committed.
fn golden() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// The bytes of one recorded surface, named as the capture index spells it.
fn bytes(set: &FixtureSet, file: &str) -> Vec<u8> {
    std::fs::read(set.file_path(file)).expect("recorded page")
}

/// The coordinates one recorded section page carries.
fn coordinates(url: &str) -> BracketCoordinates {
    let uri = Uri::parse(url).expect("url");
    BracketCoordinates::from_uri(&uri).expect("coordinates")
}

/// The recorded surfaces of one kind, in capture-index order.
fn surfaces_of(set: &FixtureSet, kind: SurfaceKind) -> Vec<String> {
    set.capture_index()
        .expect("capture index")
        .surfaces
        .into_iter()
        .filter(|surface| surface.kind == kind)
        .map(|surface| surface.file)
        .collect()
}

/// One recorded tabellone home, parsed.
fn home_of(set: &FixtureSet, file: &str) -> ParsedTabelloneHome {
    parse_tabellone_home(&bytes(set, file)).unwrap_or_else(|error| panic!("{file}: {error}"))
}

/// One recorded section page, parsed.
fn section_of(set: &FixtureSet, file: &str) -> ParsedBracketSection {
    let url = set
        .capture_index()
        .expect("capture index")
        .surfaces
        .into_iter()
        .find(|surface| surface.file == file)
        .map(|surface| surface.url)
        .expect("a recorded url");
    parse_bracket_section(&bytes(set, file), &coordinates(&url))
        .unwrap_or_else(|error| panic!("{file}: {error}"))
}

/// Assert one parsed record equals its golden file, byte for byte.
fn assert_golden(stem: &str, parsed: &impl serde::Serialize) {
    let expected =
        std::fs::read_to_string(golden().join(format!("bracket_{stem}.json"))).expect("golden");
    let canonical = serde_json::to_string_pretty(parsed).expect("canonical json");
    assert_eq!(canonical, expected.trim_end(), "golden {stem}");
}

/// The golden stem a recorded file name carries.
fn stem_of(file: &str) -> &str {
    file.trim_start_matches("html/tabellone_")
        .trim_end_matches(".html")
}

#[test]
fn every_recorded_tabellone_home_parses_to_its_expected_canonical_record() {
    let set = set();
    let homes = surfaces_of(&set, SurfaceKind::TabelloneHome);
    assert_eq!(homes.len(), 4);
    for file in homes {
        assert_golden(stem_of(&file), &home_of(&set, &file));
    }
}

#[test]
fn every_recorded_section_parses_to_its_expected_canonical_record() {
    let set = set();
    let sections = surfaces_of(&set, SurfaceKind::BracketSection);
    assert_eq!(sections.len(), 47);
    for file in sections {
        let stem = stem_of(&file).to_string();
        let golden = golden().join(format!("bracket_{stem}.json"));
        match parse_bracket_section(&bytes(&set, &file), &coordinates(&url_of(&set, &file))) {
            Ok(parsed) => assert_golden(&stem, &parsed),
            Err(error) => assert!(
                !golden.exists(),
                "{file}: parses but a golden exists: {error}"
            ),
        }
    }
}

/// The recorded URL of one surface.
fn url_of(set: &FixtureSet, file: &str) -> String {
    set.capture_index()
        .expect("capture index")
        .surfaces
        .into_iter()
        .find(|surface| surface.file == file)
        .map(|surface| surface.url)
        .expect("a recorded url")
}

#[test]
fn a_partial_bracket_is_refused_with_its_counts() {
    let set = set();
    let file = "html/tabellone_1_6_SXO51-0001.html";
    let error = parse_bracket_section(&bytes(&set, file), &coordinates(&url_of(&set, file)))
        .expect_err("partial bracket");
    assert!(
        matches!(
            error,
            BracketParseError::PartialBracket {
                played: 31,
                total: 46
            }
        ),
        "{error}"
    );
}

#[test]
fn a_home_marks_the_section_its_page_reports_partial() {
    let set = set();
    let parsed = home_of(&set, "html/tabellone_home_1_6.html");
    let partial = parsed
        .sections
        .iter()
        .find(|section| section.completeness.is_some())
        .expect("a partial section");
    assert_eq!(partial.href, "1_6_home-SXO51-0001.html");
    let completeness = partial.completeness.expect("marker");
    assert!(completeness.is_partial());
    assert_eq!(completeness.played, 31);
    assert_eq!(completeness.total, 46);
}

#[test]
fn every_section_a_home_links_resolves_to_a_recorded_page() {
    let set = set();
    for file in surfaces_of(&set, SurfaceKind::TabelloneHome) {
        let parsed = home_of(&set, &file);
        let base = url_of(&set, &file);
        let base = base
            .rsplit_once('/')
            .map(|(prefix, _)| prefix)
            .expect("a directory");
        let recorded = surfaces_of(&set, SurfaceKind::BracketSection);
        for section in &parsed.sections {
            let target = format!("{base}/{}", section.href);
            let url_of_section = recorded
                .iter()
                .map(|file| url_of(&set, file))
                .any(|url| url == target);
            assert!(url_of_section, "{file} links the unrecorded {target}");
        }
    }
}

#[test]
fn the_third_place_of_a_top_ab_bracket_is_a_branch_of_its_own() {
    let set = set();
    let parsed = section_of(&set, "html/tabellone_935_30_SMO56-0011.html");
    let BracketPhase::Placement { branches } = parsed.phase else {
        panic!("a Top AB page carries placement branches");
    };
    let third = branches
        .iter()
        .find(|branch| branch.label == "Pos 3")
        .expect("the third place branch");
    assert_eq!(third.matches.len(), 1);
    let tie = &third.matches[0];
    let player_a = tie.player_a.as_ref().expect("the first finalist");
    let player_b = tie.player_b.as_ref().expect("the second finalist");
    assert_eq!(player_a.name, "Trevisan Riccardo");
    assert_eq!(player_b.name, "Di Natale Leandro");
    let winner = tie.winner.as_ref().expect("the third place");
    assert_eq!(winner.name, player_a.name);
    assert_eq!(tie.sets.len(), 4);
    assert_eq!(parsed.tournament, "935_30");
    assert_eq!(parsed.section, "SMO56-0011");
}

#[test]
fn a_top_ab_gara_prints_its_final_classification_beside_the_bracket() {
    let set = set();
    let parsed = section_of(&set, "html/tabellone_935_30_SMO56-0011-final.html");
    let BracketPhase::FinalClassification { rows } = parsed.phase else {
        panic!("a final page carries its classification");
    };
    assert_eq!(rows.len(), 26);
    assert_eq!(rows[0].rank, 1);
    assert_eq!(rows[0].player, "Ragni Cristian");
    assert_eq!(rows[2].player, "Trevisan Riccardo");
}

#[test]
fn a_walkover_marker_records_three_sets_to_love_for_the_present_side() {
    let set = set();
    let parsed = section_of(&set, "html/tabellone_1_6_SXO52-0002.html");
    let BracketPhase::Gironi { gironi } = parsed.phase else {
        panic!("a gironi page carries its groups");
    };
    let walkovers: Vec<_> = gironi
        .iter()
        .flat_map(|girone| girone.matches.iter())
        .filter(|tie| tie.sets.iter().all(|(home, away)| *home == 0 || *away == 0))
        .collect();
    assert_eq!(walkovers.len(), 2);
    let (sets_won, sets) = walkovers
        .iter()
        .map(|tie| (tie.sets_won, tie.sets.clone()))
        .find(|(_, sets)| sets[0] == (11, 0))
        .expect("the side that played wins three sets to love");
    assert_eq!(sets_won, Some((3, 0)));
    assert_eq!(sets, vec![(11, 0), (11, 0), (11, 0)]);
}

#[test]
fn the_legacy_corpus_records_a_retired_tournament_tie_as_zero_point_sets() {
    let set = set();
    let retired: Vec<_> = set
        .legacy_matches()
        .expect("legacy corpus")
        .into_iter()
        .filter(|record| record.source.source_type == "torneo")
        .filter(|record| record.score.iter().all(|set| set[0] == 0 || set[1] == 0))
        .collect();
    // why: the corpus records a retired tie as three sets to love with the
    // retired side scoring nothing, the encoding the bracket parser applies
    // to the (R) marker; an isolated zero set is an ordinary 11-0
    assert_eq!(retired.len(), 18);
    assert!(retired.iter().all(|record| record.score.len() == 3));
}

#[test]
fn a_retired_marker_scores_the_set_zero() {
    let page = br#"<html><body>
    <h1>Torneo</h1><h2>Luogo - 01/01/2026</h2>
    <h3>Singolo - fase eliminatoria</h3>
    <table><tr><td>Rossi Mario (1)</td>
    <td rowspan="2">Rossi Mario (1)<br>11,9,(R)</td></tr>
    <tr><td>Bianchi Luca (2)</td></tr></table>
    </body></html>"#;
    let url = "https://portale.fitet.org/risultati/tornei/tabelloni/7_1_home-SXO51-0000.html";
    let parsed = parse_bracket_section(page, &coordinates(url)).expect("eliminatoria parses");
    let BracketPhase::Eliminatorie { brackets } = parsed.phase else {
        panic!("an eliminatoria page carries its brackets");
    };
    let tie = &brackets[0].matches[0];
    assert!(tie.retired);
    let retired_set = tie.sets.last().expect("the retired set");
    assert_eq!(retired_set.points, 0);
    assert!(!retired_set.won);
    assert_eq!(tie.sets.len(), 3);
}

#[test]
fn a_mutated_tabellone_home_fails_naming_the_selector() {
    let set = set();
    let page = bytes(&set, "html/tabellone_home_1_6.html");
    let text = String::from_utf8(page).expect("utf8 page");
    let broken = text.replacen("<h1>", "<h6>", 1);
    let error = parse_tabellone_home(broken.as_bytes()).expect_err("no title");
    assert!(
        matches!(
            error,
            BracketParseError::MissingSelector { selector: "h1", .. }
        ),
        "{error}"
    );
}

#[test]
fn a_mutated_girone_page_fails_naming_the_row() {
    let set = set();
    let file = "html/tabellone_1_6_SXO52-0002.html";
    let text = String::from_utf8(bytes(&set, file)).expect("utf8 page");
    let broken = text.replacen("&nbsp;11-", "&nbsp;undici-", 1);
    let error = parse_bracket_section(broken.as_bytes(), &coordinates(&url_of(&set, file)))
        .expect_err("malformed sets");
    assert!(
        matches!(error, BracketParseError::MalformedScore { girone: 1, .. }),
        "{error}"
    );
}

#[test]
fn the_coordinates_read_the_tournament_and_section_off_the_uri() {
    let coordinates = coordinates(
        "https://portale.fitet.org/risultati/tornei/tabelloni/935_30_home-SMO56-0011-final.html",
    );
    assert_eq!(coordinates.tournament, "935_30");
    assert_eq!(coordinates.section, "SMO56-0011-final");
    let none = BracketCoordinates::from_uri(
        &Uri::parse("https://portale.fitet.org/risultati/tornei/elenco_gare.php?IDT=1&COM=6")
            .expect("url"),
    );
    assert!(none.is_none());
}
