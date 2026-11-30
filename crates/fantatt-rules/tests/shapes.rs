//! The shapes contract: the committed ontology compiles its shapes, the golden
//! conformance cases answer exactly what they record, and a document the shapes
//! refuse reports the constraint it broke instead of entering the graph.

use fantatt_rules::{BundleSet, Shapes, shapes};

const VALID_DOCUMENT: &str = r#"
@prefix tt:    <https://fantatt.org/ontology/tt#> .
@prefix prov:  <http://www.w3.org/ns/prov#> .
@prefix xsd:   <http://www.w3.org/2001/XMLSchema#> .

<https://fantatt.org/data/matchday/01ARZ3ND8XQK0C4V6B8N2QWE9> a tt:Matchday ;
  tt:number "1"^^xsd:integer ;
  tt:inCompetition <https://fantatt.org/data/competition/c2-trentino-a> ;
  tt:status tt:Complete ;
  tt:scheduledDate "2026-09-26"^^xsd:date ;
  tt:bitemporalAssertedAt "2026-09-26T20:41:03Z"^^xsd:dateTime ;
  prov:wasGeneratedBy <https://fantatt.org/data/commit/01ARZ3Q1Z5V2N4L7J9K0H8G6F> .

<https://fantatt.org/data/commit/01ARZ3Q1Z5V2N4L7J9K0H8G6F> a tt:AssertionCommit ;
  tt:commitId "01ARZ3Q1Z5V2N4L7J9K0H8G6F" ;
  tt:graphName "data:matchday/01ARZ3ND8XQK0C4V6B8N2QWE9/asserted/01ARZ3Q1Z5V2N4L7J9K0H8G6F" ;
  tt:importVersion "0.1.0" ;
  tt:sourceUrl "https://www.fitet.it/giornata.php?INCONTRO=370793" ;
  tt:contentHash "b5bb9d8014a0f9b1d61e21e796d78dccdf1352f23cd32812f4850b878ae4944c" ;
  prov:wasAttributedTo <https://fantatt.org/data/agent/fitet-ingest> ;
  prov:startedAt "2026-09-26T20:41:03Z"^^xsd:dateTime ;
  prov:endedAt "2026-09-26T20:41:03Z"^^xsd:dateTime .
"#;

/// The same document with the round ordinal the calendar cannot state.
const INVALID_DOCUMENT: &str = r#"
@prefix tt:    <https://fantatt.org/ontology/tt#> .
@prefix prov:  <http://www.w3.org/ns/prov#> .
@prefix xsd:   <http://www.w3.org/2001/XMLSchema#> .

<https://fantatt.org/data/matchday/01ARZ3ND8XQK0C4V6B8N2QWE9> a tt:Matchday ;
  tt:number "0"^^xsd:integer ;
  tt:inCompetition <https://fantatt.org/data/competition/c2-trentino-a> ;
  tt:status tt:Complete ;
  tt:scheduledDate "2026-09-26"^^xsd:date ;
  tt:bitemporalAssertedAt "2026-09-26T20:41:03Z"^^xsd:dateTime ;
  prov:wasGeneratedBy <https://fantatt.org/data/commit/01ARZ3Q1Z5V2N4L7J9K0H8G6F> .

<https://fantatt.org/data/commit/01ARZ3Q1Z5V2N4L7J9K0H8G6F> a tt:AssertionCommit ;
  tt:commitId "01ARZ3Q1Z5V2N4L7J9K0H8G6F" ;
  tt:graphName "data:matchday/01ARZ3ND8XQK0C4V6B8N2QWE9/asserted/01ARZ3Q1Z5V2N4L7J9K0H8G6F" ;
  tt:importVersion "0.1.0" ;
  tt:sourceUrl "https://www.fitet.it/giornata.php?INCONTRO=370793" ;
  tt:contentHash "b5bb9d8014a0f9b1d61e21e796d78dccdf1352f23cd32812f4850b878ae4944c" ;
  prov:wasAttributedTo <https://fantatt.org/data/agent/fitet-ingest> ;
  prov:startedAt "2026-09-26T20:41:03Z"^^xsd:dateTime ;
  prov:endedAt "2026-09-26T20:41:03Z"^^xsd:dateTime .
"#;

fn committed_shapes() -> Shapes {
    let bundles = BundleSet::discover()
        .expect("rules directory")
        .bundles()
        .expect("bundles");
    let bundle = bundles
        .iter()
        .find(|bundle| {
            bundle
                .manifest()
                .artifacts
                .iter()
                .any(|kind| kind == "shapes")
        })
        .expect("a shapes bundle");
    Shapes::load(bundle).expect("shapes compile")
}

#[test]
fn the_committed_shapes_address_the_bundle_they_travel_in() {
    let shapes = committed_shapes();
    assert_eq!(shapes.version().len(), 64);
}

#[test]
fn a_document_the_shapes_accept_reports_no_violation() {
    let violations = committed_shapes()
        .validate(VALID_DOCUMENT, &rudof_rdf::rdf_core::RDFFormat::Turtle)
        .expect("valid document");
    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn a_document_the_shapes_refuse_names_the_constraint_it_broke() {
    let violations = committed_shapes()
        .validate(INVALID_DOCUMENT, &rudof_rdf::rdf_core::RDFFormat::Turtle)
        .expect("document parses");
    let [violation] = violations.as_slice() else {
        panic!("one constraint broke, not several: {violations:?}");
    };
    assert_eq!(
        violation.component,
        "http://www.w3.org/ns/shacl#MinInclusiveConstraintComponent"
    );
    assert_eq!(
        violation.focus,
        "https://fantatt.org/data/matchday/01ARZ3ND8XQK0C4V6B8N2QWE9"
    );
    assert_eq!(
        violation.path.as_deref(),
        Some("https://fantatt.org/ontology/tt#number")
    );
    assert_eq!(violation.value.as_deref(), Some("\"0\"^^xsd:integer"));
    assert_eq!(violation.severity, "Violation");
}

#[test]
fn a_violation_renders_one_deterministic_canonical_line() {
    let violations = committed_shapes()
        .validate(INVALID_DOCUMENT, &rudof_rdf::rdf_core::RDFFormat::Turtle)
        .expect("document parses");
    let [violation] = violations.as_slice() else {
        panic!("one constraint broke, not several: {violations:?}");
    };
    assert_eq!(
        violation.canonical(),
        "http://www.w3.org/ns/shacl#MinInclusiveConstraintComponent \
focus=https://fantatt.org/data/matchday/01ARZ3ND8XQK0C4V6B8N2QWE9 \
path=https://fantatt.org/ontology/tt#number value=\"0\"^^xsd:integer"
    );
}

#[test]
fn the_committed_conformance_cases_answer_what_they_record() {
    let bundles = BundleSet::discover()
        .expect("rules directory")
        .bundles()
        .expect("bundles");
    let outcomes = shapes::conformance(&bundles).expect("conformance");
    assert_eq!(outcomes.len(), 7);
    let valid = outcomes
        .iter()
        .find(|outcome| outcome.case == "matchday-document")
        .expect("the valid document case");
    assert!(valid.violations.is_empty(), "{:?}", valid.violations);
    let recorded: usize = outcomes
        .iter()
        .map(|outcome| outcome.violations.len())
        .sum();
    assert_eq!(recorded, 8);
}

#[test]
fn an_edited_golden_expectation_fails_the_conformance_run() {
    let bundle = seed_scratch_bundle();
    let error = shapes::conformance(&[bundle]).expect_err("mismatch");
    assert!(
        matches!(error, fantatt_rules::BundleError::CaseMismatch { .. }),
        "{error}"
    );
}

/// A scratch bundle shaped like the committed one, whose single golden case
/// records no violation while the document it validates breaks one.
fn seed_scratch_bundle() -> fantatt_rules::Bundle {
    let root = scratch_root();
    let bundle = root.join("tt-ontology").join("1.0.0");
    std::fs::create_dir_all(bundle.join("shapes")).expect("directory");
    std::fs::create_dir_all(bundle.join("tests/golden/case")).expect("directory");
    std::fs::write(bundle.join("manifest.toml"), scratch_manifest()).expect("manifest");
    std::fs::write(bundle.join("shapes/shapes.ttl"), committed_shapes_ttl()).expect("shapes");
    std::fs::write(bundle.join("tests/golden/case/input.ttl"), INVALID_DOCUMENT).expect("input");
    std::fs::write(bundle.join("tests/golden/case/expected.violations"), "").expect("expected");
    let loaded = fantatt_rules::Bundle::load(&bundle).expect("bundle");
    std::fs::remove_dir_all(&root).ok();
    loaded
}

fn scratch_root() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("fantatt-shapes-mismatch-{}", std::process::id()))
}

fn scratch_manifest() -> &'static str {
    r#"name = "tt-ontology"
version = "1.0.0"
entrypoints = []
artifacts = ["shapes"]
requires = []

[evidence]
source = "docs/03-knowledge-graph.md"
commit = "internal"
spec = "G1.9"
"#
}

/// why: the committed shapes are the ones the conformance cases were written
/// against, so a scratch bundle copies them rather than restating the
/// constraint set.
fn committed_shapes_ttl() -> Vec<u8> {
    BundleSet::discover()
        .expect("rules directory")
        .bundles()
        .expect("bundles")
        .iter()
        .flat_map(|bundle| bundle.files().iter())
        .find(|file| file.relative == "shapes/shapes.ttl")
        .expect("shapes file")
        .bytes
        .clone()
}
