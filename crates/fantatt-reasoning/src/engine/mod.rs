//! The reasoning engine: rule bundles evaluate over the graph.
//!
//! An entry point is a versioned directory the loader verifies, a golden case
//! per entry point, and a proof certificate per verdict. The engine reads an
//! entry point's rules, compiles them into an N3 program eyeron evaluates,
//! materialises the bindings the SPARQL bodies decide into the derived graph
//! of a commit, and returns the verdict with its certificate.
//!
//! The engine is a library: the API calls it, the jobs worker materialises its
//! derived facts, and the conformance harness runs it over every golden case so
//! an edited rule fails the gate instead of changing what a verdict means.

pub mod book;
pub mod compile;
pub mod proof;
pub mod sparql;
pub mod syntax;

use crate::error::GraphError;

pub use book::{RuleBook, RuleShape, read_book};
pub use compile::Program;

/// A verdict over one entry point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The rules decided without a violation.
    Checked {
        rules_fired: Vec<String>,
        derived: Vec<String>,
    },
    /// A rule reported a violation.
    Invalid {
        rules_fired: Vec<String>,
        violations: Vec<Violation>,
    },
}

/// One violation a failing check reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub subject: String,
    pub rule: String,
    pub code: String,
}

/// The evaluation of one entry point over one document set.
#[derive(Debug, Clone)]
pub struct Evaluation {
    pub verdict: Verdict,
    pub lines: Vec<String>,
    pub certificate: String,
    pub commit: crate::commit::CommitId,
    pub quads: Vec<oxigraph::model::Quad>,
}

impl Evaluation {
    pub fn rules_fired(&self) -> &[String] {
        match &self.verdict {
            Verdict::Checked { rules_fired, .. } | Verdict::Invalid { rules_fired, .. } => {
                rules_fired
            }
        }
    }

    pub fn violations(&self) -> &[Violation] {
        match &self.verdict {
            Verdict::Invalid { violations, .. } => violations,
            Verdict::Checked { .. } => &[],
        }
    }

    /// The derived facts the run produced, whatever the verdict.
    pub fn derived_lines(&self) -> Vec<String> {
        self.lines.clone()
    }
}

/// What the engine evaluates: a rule book and the document it reads.
#[derive(Debug, Clone)]
pub struct Request {
    pub entrypoint: String,
    pub rules_n3: String,
    pub documents: Vec<String>,
    pub graph_name: String,
}

/// Evaluate one request: compile the rules, run eyeron, and materialise the
/// result into the derived graph the request names.
/// Evaluate one request: compile the rules, run eyeron, and materialise the
/// result into the derived graph the request names.
pub fn evaluate(request: &Request) -> Result<Evaluation, GraphError> {
    let (book, program, run) = derived(request)?;
    let verdict = verdict_of(&run, &book, &program);
    Ok(Evaluation {
        certificate: run.proof.clone(),
        commit: commit_of(&run),
        lines: run.lines.clone(),
        quads: sparql::derived_quads(request, &run.lines, program.prefixes()),
        verdict,
    })
}

/// The verdict a run reached: the rules that fired, the facts it derived, and
/// the violations it reported when any fired.
fn verdict_of(run: &proof::Run, book: &RuleBook, program: &Program) -> Verdict {
    let rules_fired = proof::rules_fired(run, book, program);
    let violations = proof::violations(&run.lines);
    if violations.is_empty() {
        return Verdict::Checked {
            rules_fired,
            derived: run.lines.clone(),
        };
    }
    Verdict::Invalid {
        rules_fired,
        violations,
    }
}

/// The derivation commit a run's facts commit to.
fn commit_of(run: &proof::Run) -> crate::commit::CommitId {
    crate::commit::CommitId::hash_of(&sorted(&run.lines))
}

/// The incremental derivation a request reads: one rule at a time, each rule's
/// bindings bridged from what the earlier rules derived, so a chained
/// aggregation sees the facts it builds on.
pub fn derived(request: &Request) -> Result<(RuleBook, Program, proof::Run), GraphError> {
    let book = read_book(&request.entrypoint, &request.rules_n3).map_err(GraphError::RuleShape)?;
    let document = request.documents.join("\n");
    let graph = sparql::load_graph(&request.documents)?;
    let mut program = Program::empty(&book, &document);
    let mut run =
        proof::run(&program.to_n3().map_err(GraphError::Compile)?).map_err(GraphError::Proof)?;
    for rule in &book.rules {
        if rule.is_aggregate() {
            program.add_evidence(sparql::bridge(&graph, &book, rule)?);
        }
        program.add_rule(&book, rule).map_err(GraphError::Compile)?;
        let current = proof::run(&program.to_n3().map_err(GraphError::Compile)?)
            .map_err(GraphError::Proof)?;
        let quads = sparql::scratch_quads(&current.lines, program.prefixes());
        graph.insert_quads(&quads)?;
        run = current;
    }
    Ok((book, program, run))
}

fn sorted(lines: &[String]) -> Vec<u8> {
    let mut copy = lines.to_vec();
    copy.sort();
    copy.join("\n").into_bytes()
}
