//! SHACL shapes: the constraints an asserted document must satisfy, and the
//! report a violating document is quarantined with.
//!
//! A bundle that declares the `shapes` artifact carries the shapes beside its
//! vocabulary. The shapes are compiled once per load and validate the
//! canonical N-Triples serialisation of one asserted document: a document the
//! shapes refuse never enters the graph, it is parked with the report the
//! constraints produce and a human reads (docs/03-knowledge-graph.md §6).

use rudof_rdf::rdf_core::RDFFormat;
use rudof_rdf::rdf_impl::{OxigraphInMemory, ReaderMode};
use shacl::ir::IRSchema;
use shacl::validator::processor::{GraphValidation, ShaclProcessor};
use shacl::validator::report::{ValidationReport, ValidationResult};
use shacl::validator::store::Graph;
use shacl::validator::{ShaclConfig, ShaclValidationMode};

use crate::bundle::{Bundle, BundleFile};
use crate::error::BundleError;
use crate::ruleset::RulesetVersion;

const SHAPES_DIR: &str = "shapes/";
const GOLDEN_DIR: &str = "tests/golden/";
const CASE_INPUT: &str = "input.ttl";
const CASE_EXPECTED: &str = "expected.violations";
const ABSENT: &str = "-";

/// One constraint a document violated: the component, the node it was checked
/// on, the property path it read, the value at fault, and what the engine
/// reported about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeViolation {
    pub component: String,
    pub focus: String,
    pub path: Option<String>,
    pub value: Option<String>,
    pub message: String,
    pub severity: String,
}

impl ShapeViolation {
    /// The canonical line the conformance golden cases compare: the component,
    /// the node, the path, and the value, with an absent slot rendered as a
    /// dash so a missing value and an empty value stay apart.
    pub fn canonical(&self) -> String {
        let path = self.path.as_deref().unwrap_or(ABSENT);
        let value = self.value.as_deref().unwrap_or(ABSENT);
        format!(
            "{} focus={} path={} value={}",
            self.component, self.focus, path, value
        )
    }
}

/// The compiled shapes of one bundle, addressed by the ruleset version they
/// travelled in.
#[derive(Debug, Clone)]
pub struct Shapes {
    schema: IRSchema,
    version: RulesetVersion,
}

impl Shapes {
    /// Compile every shapes file one bundle carries.
    pub fn load(bundle: &Bundle) -> Result<Self, BundleError> {
        let files: Vec<&BundleFile> = bundle
            .files()
            .iter()
            .filter(|file| file.relative.starts_with(SHAPES_DIR))
            .collect();
        if files.is_empty() {
            return Err(BundleError::MissingArtifact {
                bundle: bundle.name().to_string(),
                artifact: "shapes".to_string(),
                path: format!("{SHAPES_DIR}*.ttl"),
            });
        }
        let schema = compile(&files, bundle.name())?;
        Ok(Self {
            schema,
            version: bundle.ruleset_version().clone(),
        })
    }

    /// The ruleset version of the bundle that carried the shapes.
    pub fn version(&self) -> &str {
        self.version.as_str()
    }

    /// Validate one serialised document in the format it arrives in: the
    /// assert pipeline feeds the canonical N-Triples the commit id addresses,
    /// so what is checked is exactly what the commit would record, while the
    /// conformance golden cases stay readable Turtle.
    pub fn validate(
        &self,
        document: &str,
        format: &RDFFormat,
    ) -> Result<Vec<ShapeViolation>, BundleError> {
        let graph = OxigraphInMemory::from_str(document, format, None, &ReaderMode::default())
            .map_err(|reason| BundleError::Shapes {
                bundle: self.version.as_str().to_string(),
                reason: reason.to_string(),
            })?;
        let mut validation = GraphValidation::new(Graph::from(graph));
        let report = validation
            .validate(
                &self.schema,
                &ShaclValidationMode::Native,
                &ShaclConfig::default(),
            )
            .map_err(|reason| BundleError::Shapes {
                bundle: self.version.as_str().to_string(),
                reason: reason.to_string(),
            })?;
        Ok(violations(&report))
    }
}

fn compile(files: &[&BundleFile], bundle: &str) -> Result<IRSchema, BundleError> {
    let mut ordered: Vec<&BundleFile> = files.to_vec();
    ordered.sort_by(|left, right| left.relative.cmp(&right.relative));
    let text = ordered
        .iter()
        .map(|file| String::from_utf8_lossy(&file.bytes).into_owned())
        .collect::<Vec<_>>()
        .join("\n");
    IRSchema::from_str(&text, &RDFFormat::Turtle, None, &ReaderMode::default()).map_err(|reason| {
        BundleError::Shapes {
            bundle: bundle.to_string(),
            reason: reason.to_string(),
        }
    })
}

/// Every violation the report holds, ordered by the canonical line so the
/// report reads the same whatever order the engine walked the graph in.
///
/// why: the engine merges the nested results a `sh:node` verdict carries up
/// into the report itself, so reading the top-level results alone already holds
/// every violated constraint; walking the details again would list each twice.
fn violations(report: &ValidationReport) -> Vec<ShapeViolation> {
    let mut collected: Vec<ShapeViolation> = report.results().iter().map(project).collect();
    collected.sort_by_key(|left| left.canonical());
    collected
}

fn project(result: &ValidationResult) -> ShapeViolation {
    ShapeViolation {
        component: result.constraint_component().to_string(),
        focus: result.focus_node().to_string(),
        path: result.path().map(|path| path.to_string()),
        value: result.value().map(|value| value.to_string()),
        message: result.message().to_string(),
        severity: result.severity().to_string(),
    }
}

/// What one conformance case answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseOutcome {
    pub bundle: String,
    pub case: String,
    pub violations: Vec<String>,
}

/// Validate every golden case every shapes bundle carries: the case input
/// graph against the compiled shapes must produce exactly the violations its
/// expected file records, so an edited shape fails the runner instead of
/// quietly changing what a violating document is.
pub fn conformance(bundles: &[Bundle]) -> Result<Vec<CaseOutcome>, BundleError> {
    let shapes_bundles: Vec<&Bundle> = bundles
        .iter()
        .filter(|bundle| carries_shapes(bundle))
        .collect();
    let mut outcomes = Vec::new();
    for bundle in shapes_bundles {
        outcomes.extend(run_bundle(bundle)?);
    }
    Ok(outcomes)
}

fn carries_shapes(bundle: &Bundle) -> bool {
    bundle
        .manifest()
        .artifacts
        .iter()
        .any(|kind| kind == "shapes")
}

fn run_bundle(bundle: &Bundle) -> Result<Vec<CaseOutcome>, BundleError> {
    let shapes = Shapes::load(bundle)?;
    let mut outcomes = Vec::new();
    for case in cases(bundle) {
        let violations = run_case(&shapes, bundle, &case)?;
        compare(&violations, bundle, &case)?;
        outcomes.push(CaseOutcome {
            bundle: bundle.name().to_string(),
            case,
            violations,
        });
    }
    Ok(outcomes)
}

fn cases(bundle: &Bundle) -> Vec<String> {
    let mut names: Vec<String> = bundle
        .files()
        .iter()
        .filter(|file| file.relative.starts_with(GOLDEN_DIR))
        .filter_map(|file| case_name(&file.relative))
        .collect();
    names.sort();
    names.dedup();
    names
}

fn case_name(relative: &str) -> Option<String> {
    relative
        .strip_prefix(GOLDEN_DIR)?
        .split('/')
        .next()
        .map(str::to_string)
}

fn run_case(shapes: &Shapes, bundle: &Bundle, case: &str) -> Result<Vec<String>, BundleError> {
    let input = case_file(bundle, case, CASE_INPUT)?;
    let document = String::from_utf8_lossy(&input);
    let violations = shapes.validate(&document, &RDFFormat::Turtle)?;
    Ok(violations
        .iter()
        .map(ShapeViolation::canonical)
        .collect::<Vec<_>>())
}

fn case_file(bundle: &Bundle, case: &str, name: &str) -> Result<Vec<u8>, BundleError> {
    let relative = format!("{GOLDEN_DIR}{case}/{name}");
    bundle
        .files()
        .iter()
        .find(|file| file.relative == relative)
        .map(|file| file.bytes.clone())
        .ok_or_else(|| BundleError::MissingCase {
            bundle: bundle.name().to_string(),
            case: case.to_string(),
            path: relative,
        })
}

fn compare(violations: &[String], bundle: &Bundle, case: &str) -> Result<(), BundleError> {
    let expected = case_file(bundle, case, CASE_EXPECTED)?;
    let expected = String::from_utf8_lossy(&expected);
    let wanted: Vec<&str> = expected
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let mut wanted: Vec<String> = wanted.into_iter().map(str::to_string).collect();
    wanted.sort();
    let mut found = violations.to_vec();
    found.sort();
    if wanted == found {
        return Ok(());
    }
    Err(BundleError::CaseMismatch {
        bundle: bundle.name().to_string(),
        case: case.to_string(),
        expected: wanted.join("\n"),
        found: found.join("\n"),
    })
}
