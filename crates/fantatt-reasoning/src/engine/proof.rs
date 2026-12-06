//! Proofs: the engine runs eyeron and reads its certificate.
//!
//! eyeron evaluates the compiled program and writes a proof in the `pe:`
//! vocabulary — the rule each step fired, the bindings it used, the facts it
//! read. The engine hands the certificate back untouched so a separate
//! process can re-check it against the program that produced it.

use super::book::RuleBook;
use super::syntax;
use crate::error::GraphError;

/// What one eyeron run produced.
#[derive(Debug, Clone)]
pub struct Run {
    pub lines: Vec<String>,
    pub proof: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ProofError {
    #[error("the compiled program is not valid N3: {0}")]
    Parse(String),
}

/// Run the compiled program with proof capture on.
pub fn run(program: &str) -> Result<Run, ProofError> {
    let document =
        eyeron::parse_n3(program, None).map_err(|source| ProofError::Parse(source.to_string()))?;
    let prepared = eyeron::reasoner::PreparedReasoner::new(document);
    let data =
        eyeron::parse_n3("", None).map_err(|source| ProofError::Parse(source.to_string()))?;
    let options = eyeron::reasoner::ReasonerOptions {
        proof: true,
        ..eyeron::reasoner::ReasonerOptions::default()
    };
    let result = prepared.reason(&data, &options);
    let lines = result
        .derived
        .iter()
        .map(|triple| eyeron::printing::triple_to_n3(&prepared.program().prefixes, triple))
        .collect();
    let proof = eyeron::proof_writer::proof_to_n3(&prepared.program().prefixes, &result);
    Ok(Run { lines, proof })
}

/// The evidence facts the SPARQL bridge materialised, as N3 lines.
pub fn evidence(program: &super::compile::Program) -> Vec<String> {
    program.evidence().to_vec()
}

/// The rules a run fired: a rule whose assertion the program derived or whose
/// bindings the bridge materialised.
pub fn rules_fired(run: &Run, book: &RuleBook, program: &super::compile::Program) -> Vec<String> {
    book.rules
        .iter()
        .filter(|rule| rule_fired(run, program, rule))
        .map(|rule| book.qualified(rule))
        .collect()
}

/// A rule fired when it took part in the evaluation: an aggregate rule whose
/// bindings the bridge materialised, a rule the program derived from.
fn rule_fired(run: &Run, program: &super::compile::Program, rule: &super::book::RuleShape) -> bool {
    if rule.is_aggregate() {
        return program
            .evidence()
            .iter()
            .any(|line| line.contains(&format!(" r:{}", rule.name)));
    }
    match &rule.assert {
        Some(assert) => {
            let predicate = assert_predicate(assert);
            run.lines
                .iter()
                .any(|line| line.contains(&format!(" {predicate} ")))
        }
        None => false,
    }
}

fn assert_predicate(assert: &str) -> String {
    let statements = syntax::read_statements(assert).unwrap_or_default();
    match statements.first() {
        Some(syntax::Statement::Triple(triple)) => match triple.path.first() {
            Some(term) => render_term(term),
            None => String::new(),
        },
        _ => String::new(),
    }
}

fn render_term(term: &syntax::Term) -> String {
    match term {
        syntax::Term::Name(name) => name.clone(),
        syntax::Term::Iri(iri) => iri.clone(),
        other => format!("{other:?}"),
    }
}

/// The violations a run reported, read off the `r:violation` conclusions: one
/// blank node per violation, carrying the code and the rule that reported it.
pub fn violations(lines: &[String]) -> Vec<super::Violation> {
    lines
        .iter()
        .filter(|line| line.contains(" r:violation "))
        .filter_map(|line| violation(lines, line))
        .collect()
}

fn violation(lines: &[String], line: &str) -> Option<super::Violation> {
    let object = line
        .split_once(" r:violation ")?
        .1
        .split_whitespace()
        .next()?;
    let subject = line.split_whitespace().next()?;
    let code = field(lines, object, "r:code")?;
    let rule = quoted(&field(lines, object, "r:rule")?)?;
    Some(super::Violation {
        subject: subject.to_string(),
        rule,
        code: local_name(&code),
    })
}

fn field(lines: &[String], node: &str, predicate: &str) -> Option<String> {
    lines
        .iter()
        .find(|line| line.starts_with(&format!("{node} {predicate} ")))
        .map(|line| {
            line[format!("{node} {predicate} ").len()..]
                .trim()
                .to_string()
        })
}

fn local_name(text: &str) -> String {
    let text = text.trim();
    let local = text.rsplit(['#', ':']).next().unwrap_or(text);
    local
        .trim_end_matches(['.', '>', ';', ']'])
        .trim()
        .to_string()
}

fn quoted(line: &str) -> Option<String> {
    let start = line.find('"')? + 1;
    let end = line[start..].find('"')? + start;
    Some(line[start..end].to_string())
}

/// The program a request compiles to, so a checker can re-verify a certificate
/// against the same program the engine ran.
pub fn program_of(request: &super::Request) -> Result<String, GraphError> {
    let (_, program, _) = super::derived(request)?;
    program.to_n3().map_err(GraphError::from)
}

/// One eyeron proof-check report over a program and a certificate.
#[derive(Debug)]
pub struct Report {
    document: eyeron::proof_check::Report,
}

impl Report {
    pub fn valid(&self) -> bool {
        self.document.valid()
    }
}

/// Re-check a certificate against the program that produced it.
pub fn check(program: &str, certificate: &str) -> Result<Report, ProofError> {
    let document =
        eyeron::parse_n3(program, None).map_err(|source| ProofError::Parse(source.to_string()))?;
    let report = eyeron::proof_check_n3::check_proof_document(&document, certificate)
        .map_err(|source| ProofError::Parse(source.to_string()))?;
    Ok(Report { document: report })
}
