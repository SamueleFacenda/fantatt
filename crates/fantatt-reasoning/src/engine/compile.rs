//! The compiler: authored rule bodies become an executable N3 program.
//!
//! eyeron evaluates the N3 rules and writes the proof certificate; Oxigraph
//! evaluates the SPARQL bodies and materialises their bindings as evidence
//! facts. This module renders each authored body into the N3 rule statements
//! that bridge the two, keeping the arithmetic in eyeron's builtins so a
//! derived value carries a checkable proof step.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::book::{RuleBook, RuleShape};
use super::syntax::{Compare, Expr, Statement, Term, Triple};

/// The generated N3 program for one entry point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    prefixes: BTreeMap<String, String>,
    facts: Vec<String>,
    rules: Vec<String>,
    evidence_facts: Vec<String>,
}

/// Why a rule body could not be compiled.
#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    #[error("rule {rule} could not be read: {source} (body {:?})", body.chars().take(40).collect::<String>())]
    RuleBody {
        rule: String,
        source: super::syntax::SyntaxError,
        body: String,
    },

    #[error("the rule body statement {statement} is not a triple, a comparison, or a filter")]
    Statement { statement: String },

    #[error("the rule body reads the empty term at {position}")]
    EmptyTerm { position: &'static str },

    #[error("the rule body renders a value the N3 writer refused: {0}")]
    Write(String),
}

/// Read one rule body, naming the rule a refuse belongs to.
fn read_body(
    book: &RuleBook,
    rule: &RuleShape,
    body: &str,
) -> Result<Vec<super::syntax::Statement>, CompileError> {
    super::syntax::read_statements(body).map_err(|source| CompileError::RuleBody {
        rule: book.qualified(rule),
        source,
        body: body.to_string(),
    })
}

/// One rule as the compiled program reads it: the book it came from and the
/// shape it declares.
#[derive(Clone, Copy)]
struct RuleView<'a> {
    book: &'a RuleBook,
    rule: &'a RuleShape,
}

impl RuleView<'_> {
    fn qualified(&self) -> String {
        self.book.qualified(self.rule)
    }
}

/// What a failing check reads as: the bindings a comparison refuses, or the
/// entity a closed-world pattern does not reach.
fn failure_premise(view: RuleView<'_>, renderer: &mut Renderer) -> Result<String, CompileError> {
    let check = read_body(
        view.book,
        view.rule,
        view.rule.check.as_deref().unwrap_or_default(),
    )?;
    // why: an aggregate rule's when body carries its SELECT, which is not N3,
    // so only the closed-world path reads it as statements.
    let closed_world = !view.rule.is_aggregate() && is_pattern(&check);
    let failure = if closed_world {
        let when = read_body(view.book, view.rule, &view.rule.when)?;
        pattern_failure(renderer, &when, &check)?
    } else {
        let negated = renderer.negate(&check)?;
        join_premise(&renderer.lifted(), &negated)
    };
    if view.rule.is_aggregate() {
        let check = view.rule.check.as_deref().unwrap_or_default();
        return Ok(join_premise(&evidence_reads(view.rule, &[check]), &failure));
    }
    Ok(failure)
}

impl Program {
    /// The prefixes and data facts, before any rule is added: the starting
    /// point of an incremental evaluation.
    pub fn empty(book: &RuleBook, data: &str) -> Self {
        let mut program = Self {
            prefixes: book.prefix_map(),
            facts: data.lines().map(str::to_string).collect(),
            rules: Vec::new(),
            evidence_facts: Vec::new(),
        };
        for prefix in super::book::read_prefixes(data) {
            program.prefixes.entry(prefix.name).or_insert(prefix.iri);
        }
        for (name, iri) in [
            ("math", "http://www.w3.org/2000/10/swap/math#"),
            ("log", "http://www.w3.org/2000/10/swap/log#"),
            ("xsd", "http://www.w3.org/2001/XMLSchema#"),
        ] {
            program.prefixes.insert(name.to_string(), iri.to_string());
        }
        program
    }

    pub fn compile(book: &RuleBook, data: &str) -> Result<Self, CompileError> {
        let mut program = Self::empty(book, data);
        for rule in &book.rules {
            program.add_rule(book, rule)?;
        }
        Ok(program)
    }

    /// One rule, added to the program the evaluation accumulates.
    pub fn add_rule(&mut self, book: &RuleBook, rule: &RuleShape) -> Result<(), CompileError> {
        self.compile_rule(book, rule)
    }

    /// The generated rules and the data facts, as one N3 document.
    pub fn to_n3(&self) -> Result<String, CompileError> {
        let mut document = String::new();
        for (name, iri) in &self.prefixes {
            if name.is_empty() {
                writeln!(document, "@prefix : <{iri}> .").map_err(error)?;
            } else {
                writeln!(document, "@prefix {name}: <{iri}> .").map_err(error)?;
            }
        }
        for fact in &self.facts {
            writeln!(document, "{fact}").map_err(error)?;
        }
        for fact in &self.evidence_facts {
            writeln!(document, "{fact}").map_err(error)?;
        }
        for rule in &self.rules {
            writeln!(document, "{rule}").map_err(error)?;
        }
        Ok(document)
    }

    /// The evidence facts a rule produced, kept apart from the authored data.
    pub fn evidence(&self) -> &[String] {
        &self.evidence_facts
    }

    /// The prefixes the compiled document renders terms under.
    pub fn prefixes(&self) -> &BTreeMap<String, String> {
        &self.prefixes
    }

    /// The evidence facts the SPARQL bridge decided, appended per rule.
    pub fn add_evidence(&mut self, facts: Vec<String>) {
        self.evidence_facts.extend(facts);
    }
}

fn error(source: std::fmt::Error) -> CompileError {
    CompileError::Write(source.to_string())
}

impl Program {
    fn compile_rule(&mut self, book: &RuleBook, rule: &RuleShape) -> Result<(), CompileError> {
        let view = RuleView { book, rule };
        if rule.is_aggregate() {
            return self.compile_aggregate_rule(view);
        }
        self.compile_n3_rule(view)
    }

    /// A rule Oxigraph already decided: its bindings arrive as evidence facts,
    /// and the engine only renders the failing check into a violation rule.
    fn compile_aggregate_rule(&mut self, view: RuleView<'_>) -> Result<(), CompileError> {
        let mut renderer = Renderer::new();
        if view.rule.assert.is_some() {
            self.push_aggregate_assert(view, &mut renderer)?;
        }
        if view.rule.violation.is_some() {
            self.push_violation(view, &mut renderer)?;
        }
        Ok(())
    }

    /// One aggregate rule's assertion: the bindings its check passes, under the
    /// rule's namespace.
    fn push_aggregate_assert(
        &mut self,
        view: RuleView<'_>,
        renderer: &mut Renderer,
    ) -> Result<(), CompileError> {
        let assert = view.rule.assert.as_deref().unwrap_or_default();
        let check = view.rule.check.as_deref().unwrap_or_default();
        let statements = read_body(view.book, view.rule, assert)?;
        let conclusion = renderer.render_conclusion(&statements)?;
        let evidence = evidence_reads(view.rule, &[assert, check]);
        let guard = match &view.rule.check {
            Some(check) => renderer.affirm(&read_body(view.book, view.rule, check)?)?,
            None => String::new(),
        };
        let premise = join_premise(&join_premise(&evidence, &guard), &renderer.lifted());
        self.rules
            .push(format!("{{ {premise} }} => {{ {conclusion} }} ."));
        Ok(())
    }

    /// A rule eyeron decides end to end: the pattern is its premise, the
    /// assertion its conclusion, and a failing check a violation rule.
    fn compile_n3_rule(&mut self, view: RuleView<'_>) -> Result<(), CompileError> {
        let when = read_body(view.book, view.rule, &view.rule.when)?;
        let assert = match &view.rule.assert {
            Some(assert) => read_body(view.book, view.rule, assert)?,
            None => Vec::new(),
        };
        let mut renderer = Renderer::new();
        let pattern = renderer.render_premise(&when)?;
        let variants = renderer.assert_variants(&assert)?;
        let premise = join_premise(&pattern, &renderer.lifted());
        for (guard, conclusion) in variants {
            let full = join_premise(&premise, &guard);
            self.rules
                .push(format!("{{ {full} }} => {{ {conclusion} }} ."));
        }
        if view.rule.violation.is_some() {
            self.push_violation(view, &mut renderer)?;
        }
        Ok(())
    }

    /// One rule's violation: the bindings the check refuses, or the entity the
    /// pattern does not reach when the check is itself a pattern.
    fn push_violation(
        &mut self,
        view: RuleView<'_>,
        renderer: &mut Renderer,
    ) -> Result<(), CompileError> {
        let premise = failure_premise(view, renderer)?;
        let conclusion = violation_conclusion(
            &violation_subject(view.rule),
            view.rule.violation.as_deref().unwrap_or_default(),
            &view.qualified(),
        );
        self.rules
            .push(format!("{{ {premise} }} => {{ {conclusion} }} ."));
        Ok(())
    }
}

/// One violation conclusion: the subject the rule judges, carrying the
/// violation code and the rule that reported it as one blank node.
fn violation_conclusion(subject: &str, code: &str, rule: &str) -> String {
    format!("{subject} r:violation [ r:code {code} ; r:rule \"{rule}\" ]")
}

/// The evidence facts a rule reads, as a premise fragment: the subject the rule
/// judges plus every variable the bodies it derives from name, so the check a
/// guard reads binds.
fn evidence_reads(rule: &RuleShape, bodies: &[&str]) -> String {
    let mut read: Vec<String> = vec![first_variable(rule)];
    for body in bodies {
        for variable in super::syntax::variables(body) {
            if !read.contains(&variable) {
                read.push(variable);
            }
        }
    }
    read.iter()
        .map(|variable| {
            format!(
                "{ROW} r:{}{} ?{variable}",
                rule.name,
                super::syntax::capitalised(variable)
            )
        })
        .collect::<Vec<_>>()
        .join(" . ")
}

/// The variable an evidence row reads through: one blank node per row the
/// bridge materialised, so a rule's bindings stay together.
const ROW: &str = "?row";

/// One branch of a selector as a conclusion: the selector's subject and path
/// with the object the branch names.
fn branch(subject: &Term, path: &[Term], object: &Expr) -> Triple {
    Triple {
        subject: subject.clone(),
        path: path.to_vec(),
        object: object.clone(),
    }
}

/// The parts of a conclusion whose object is an `if` selector.
#[allow(clippy::type_complexity)]
fn selector(statement: &Statement) -> Option<(&Term, Vec<Term>, &Expr, &Expr, &Expr)> {
    let Statement::Triple(Triple {
        subject,
        path,
        object: Expr::If {
            condition,
            then,
            otherwise,
        },
    }) = statement
    else {
        return None;
    };
    Some((subject, path.clone(), condition, then, otherwise))
}

/// One predicate hop, rendered for a premise or conclusion.
struct Hop<'a>(&'a Term, &'a Term, &'a str);

impl std::fmt::Display for Hop<'_> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "{} {} {}",
            render_term(self.0),
            render_term(self.1),
            self.2
        )
    }
}

struct Chain<'a> {
    subject: &'a Term,
    path: &'a [Term],
    fresh: &'a [String],
    object: &'a str,
}

impl Chain<'_> {
    fn render(&self) -> String {
        let mut lines = Vec::with_capacity(self.path.len());
        let mut current = render_term(self.subject);
        for (index, predicate) in self.path.iter().enumerate() {
            let target = self.target(index);
            lines.push(format!("{current} {} {target}", render_term(predicate)));
            current = target;
        }
        lines.join(" . ")
    }

    /// What one hop reaches: the next intermediate, or the object at the end.
    fn target(&self, index: usize) -> String {
        match self.fresh.get(index) {
            Some(intermediate) => intermediate.clone(),
            None => self.object.to_string(),
        }
    }
}

/// An infix assignment `?a - ?b = (result)` as the builtin it computes.
fn assignment(operator: &str, left: &Expr, right: &Expr) -> Option<String> {
    let (
        Expr::Binary {
            operator: inner,
            left: a,
            right: b,
        },
        Expr::Term(result),
    ) = (left, right)
    else {
        return None;
    };
    if operator != "=" {
        return None;
    }
    let operands = format!("({} {})", render_expr(a), render_expr(b));
    Some(format!(
        "{operands} math:{} {}",
        math_operator(inner),
        render_term(result)
    ))
}

/// The subject a rule's violation names: the first subject its when body
/// reads, which is the entity the rule judges.
fn violation_subject(rule: &RuleShape) -> String {
    format!("?{}", first_variable(rule))
}

fn first_variable(rule: &RuleShape) -> String {
    super::syntax::variables(&rule.when)
        .into_iter()
        .next()
        .unwrap_or_else(|| "subject".to_string())
}

/// Renders rule bodies into N3, numbering the variables it introduces.
struct Renderer {
    next: usize,
    bindings: Vec<String>,
}

impl Renderer {
    fn new() -> Self {
        Self {
            next: 0,
            bindings: Vec::new(),
        }
    }

    fn fresh(&mut self) -> String {
        let name = format!("?g{}", self.next);
        self.next += 1;
        name
    }

    /// The builtin bindings this renderer lifted out of the bodies rendered so
    /// far.
    fn lifted(&self) -> String {
        self.bindings.join(" . ")
    }

    fn render_premise(&mut self, statements: &[Statement]) -> Result<String, CompileError> {
        let mut lines = Vec::new();
        for statement in statements {
            lines.push(self.render_statement(statement)?);
        }
        Ok(lines.join(" . "))
    }

    /// The assertion body as premise-guarded conclusions: an `if` selector in
    /// the body doubles the rule, once per branch of its condition.
    fn assert_variants(
        &mut self,
        statements: &[Statement],
    ) -> Result<Vec<(String, String)>, CompileError> {
        let mut variants = vec![(String::new(), String::new())];
        for statement in statements {
            variants = match statement {
                Statement::Triple(_) if is_selector(statement) => {
                    self.split_on_selector(variants, statement)?
                }
                _ => self.extend_variants(variants, statement)?,
            };
        }
        Ok(variants)
    }

    /// Every variant, with one more conclusion line.
    fn extend_variants(
        &mut self,
        variants: Vec<(String, String)>,
        statement: &Statement,
    ) -> Result<Vec<(String, String)>, CompileError> {
        let rendered = self.render_conclusion_statement(statement)?;
        Ok(variants
            .into_iter()
            .map(|(guard, conclusion)| (guard, append_line(&conclusion, &rendered)))
            .collect())
    }

    /// Every variant, once per branch of an `if` selector in the conclusion.
    fn split_on_selector(
        &mut self,
        variants: Vec<(String, String)>,
        statement: &Statement,
    ) -> Result<Vec<(String, String)>, CompileError> {
        let Some((subject, path, condition, then, otherwise)) = selector(statement) else {
            return Ok(variants);
        };
        let (test, negated) = self.condition_guards(condition);
        let guarded = self.render_selection(branch(subject, &path, then))?;
        let flipped = self.render_selection(branch(subject, &path, otherwise))?;
        let mut next = Vec::with_capacity(variants.len() * 2);
        for (guard, conclusion) in variants {
            let kept = append_line(&conclusion, &guarded);
            let flipped_line = append_line(&conclusion, &flipped);
            next.push((guard_line(&guard, &test), kept));
            next.push((guard_line(&guard, &negated), flipped_line));
        }
        Ok(next)
    }

    /// One branch of a selector, as the conclusion it writes.
    fn render_selection(&mut self, triple: Triple) -> Result<String, CompileError> {
        self.render_conclusion_statement(&Statement::Triple(triple))
    }

    /// The guarded and negated premise test a condition renders to.
    fn condition_guards(&self, condition: &Expr) -> (String, String) {
        let Expr::Binary {
            operator,
            left,
            right,
        } = condition
        else {
            return (String::new(), String::new());
        };
        let left = render_expr(left);
        let right = render_expr(right);
        (
            format!("{left} math:{} {}", comparison_predicate(operator), right),
            format!("{left} math:{} {}", negated_predicate(operator), right),
        )
    }

    fn render_conclusion(&mut self, statements: &[Statement]) -> Result<String, CompileError> {
        let mut lines = Vec::new();
        for statement in statements {
            lines.push(self.render_conclusion_statement(statement)?);
        }
        Ok(lines.join(" . "))
    }

    fn render_conclusion_statement(
        &mut self,
        statement: &Statement,
    ) -> Result<String, CompileError> {
        let Statement::Triple(triple) = statement else {
            return Err(CompileError::Statement {
                statement: format!("{statement:?}"),
            });
        };
        if triple.path.len() > 1 {
            return Err(CompileError::Statement {
                statement: format!("{statement:?}"),
            });
        }
        let object = self.render_object(&triple.object);
        Ok(format!(
            "{} {} {}",
            render_term(&triple.subject),
            render_term(&triple.path[0]),
            object
        ))
    }

    fn render_statement(&mut self, statement: &Statement) -> Result<String, CompileError> {
        match statement {
            Statement::Triple(triple) => self.render_triple(triple),
            Statement::NotExists(statements) => {
                let scope = self.fresh();
                let inner = self.render_premise(statements)?;
                Ok(format!("{scope} log:notIncludes {{ {inner} }}"))
            }
            Statement::Compare(compare) => self.render_comparison(compare),
        }
    }

    fn render_triple(&mut self, triple: &Triple) -> Result<String, CompileError> {
        if triple.path.is_empty() || matches!(triple.object, Expr::If { .. }) {
            return Err(CompileError::Statement {
                statement: format!("{:?}", triple),
            });
        }
        let object = self.render_object(&triple.object);
        let hops = &triple.path[1..];
        if hops.is_empty() {
            return Ok(Hop(&triple.subject, &triple.path[0], &object).to_string());
        }
        let fresh: Vec<String> = (0..hops.len()).map(|_| self.fresh()).collect();
        Ok(Chain {
            subject: &triple.subject,
            path: &triple.path,
            fresh: &fresh,
            object: &object,
        }
        .render())
    }

    fn render_object(&mut self, object: &Expr) -> String {
        match object {
            Expr::Term(term) => render_term(term),
            Expr::Binary {
                operator,
                left,
                right,
            } => {
                let fresh = self.fresh();
                self.bindings.push(format!(
                    "({} {}) math:{} {}",
                    render_expr(left),
                    render_expr(right),
                    math_operator(operator),
                    fresh
                ));
                fresh
            }
            Expr::If { .. } => String::new(),
        }
    }

    fn render_comparison(&mut self, compare: &Compare) -> Result<String, CompileError> {
        let Compare {
            operator,
            left,
            right,
        } = compare;
        if let Some(assignment) = assignment(operator, left, right) {
            return Ok(assignment);
        }
        let left = self.arithmetic(left);
        let right = self.arithmetic(right);
        Ok(format!(
            "{} math:{} {}",
            left,
            comparison_predicate(operator),
            right
        ))
    }

    fn arithmetic(&mut self, expr: &Expr) -> String {
        match expr {
            Expr::Binary {
                operator,
                left,
                right,
            } => {
                let fresh = self.fresh();
                self.bindings.push(format!(
                    "({} {}) math:{} {}",
                    render_expr(left),
                    render_expr(right),
                    math_operator(operator),
                    fresh
                ));
                fresh
            }
            other => render_expr(other),
        }
    }

    /// The failing form of a check body: the comparison that must NOT hold, or
    /// the pattern the scope must not include.
    fn negate(&mut self, statements: &[Statement]) -> Result<String, CompileError> {
        let mut lines = Vec::new();
        for statement in statements {
            lines.push(self.negate_statement(statement)?);
        }
        Ok(lines.join(" . "))
    }

    /// The passing form of a check body: the comparison that must hold.
    fn affirm(&mut self, statements: &[Statement]) -> Result<String, CompileError> {
        let mut lines = Vec::new();
        for statement in statements {
            lines.push(self.affirm_statement(statement)?);
        }
        Ok(lines.join(" . "))
    }

    fn affirm_statement(&mut self, statement: &Statement) -> Result<String, CompileError> {
        let Statement::Compare(Compare {
            operator,
            left,
            right,
        }) = statement
        else {
            return Err(CompileError::Statement {
                statement: format!("{statement:?}"),
            });
        };
        let left = self.arithmetic(left);
        let right = self.arithmetic(right);
        Ok(format!(
            "{} math:{} {}",
            left,
            comparison_predicate(operator),
            right
        ))
    }

    fn negate_statement(&mut self, statement: &Statement) -> Result<String, CompileError> {
        match statement {
            Statement::Compare(compare) => {
                let left = self.arithmetic(&compare.left);
                let right = self.arithmetic(&compare.right);
                Ok(format!(
                    "{} math:{} {}",
                    left,
                    negated_predicate(&compare.operator),
                    right
                ))
            }
            Statement::Triple(_) => {
                let scope = self.fresh();
                let inner = self.render_premise(std::slice::from_ref(statement))?;
                Ok(format!("{scope} log:notIncludes {{ {inner} }}"))
            }
            Statement::NotExists(_) => Err(CompileError::Statement {
                statement: format!("{statement:?}"),
            }),
        }
    }
}

/// A check body whose statements are all patterns reads as a closed-world
/// question: the violation fires when the entity the rule judges exists while
/// the pattern the check names does not hold for it.
fn is_pattern(check: &[super::syntax::Statement]) -> bool {
    check
        .iter()
        .all(|statement| matches!(statement, super::syntax::Statement::Triple(_)))
}

/// A conclusion whose object is an `if` selector, which the rule renders twice.
fn is_selector(statement: &Statement) -> bool {
    matches!(
        statement,
        Statement::Triple(Triple {
            object: Expr::If { .. },
            ..
        })
    )
}

/// A pattern-shaped check as a closed-world question over the rule's own
/// bindings: the rule judges the entities its `when` body names, and reports
/// its violation when the check's pattern does not hold for them — which
/// includes the facts the rule itself derived, so a check that restates what
/// the assertion derives never fails.
fn pattern_failure(
    renderer: &mut Renderer,
    when: &[super::syntax::Statement],
    check: &[super::syntax::Statement],
) -> Result<String, CompileError> {
    let scope = renderer.fresh();
    let pattern = renderer.render_premise(when)?;
    let excluded = renderer.render_premise(check)?;
    Ok(format!(
        "{pattern} . {scope} log:notIncludes {{ {excluded} }}"
    ))
}

fn join_premise(first: &str, second: &str) -> String {
    match (first.trim().is_empty(), second.trim().is_empty()) {
        (true, true) => String::new(),
        (true, false) => second.trim().to_string(),
        (false, true) => first.trim().to_string(),
        (false, false) => format!("{first} . {second}"),
    }
}

fn guard_line(guard: &str, test: &str) -> String {
    if guard.is_empty() {
        return test.to_string();
    }
    format!("{guard} . {test}")
}

fn append_line(conclusion: &str, line: &str) -> String {
    if conclusion.is_empty() {
        return line.to_string();
    }
    format!("{conclusion} . {line}")
}

fn render_term(term: &Term) -> String {
    match term {
        Term::Var(name) => format!("?{name}"),
        Term::Name(name) => name.clone(),
        Term::Iri(iri) => iri.clone(),
        Term::Number(number) => number.clone(),
        Term::Str(text) => text.clone(),
        Term::Bool(value) => value.to_string(),
    }
}

fn render_expr(expr: &Expr) -> String {
    match expr {
        Expr::Term(term) => render_term(term),
        Expr::Binary {
            operator,
            left,
            right,
        } => format!(
            "({} {} {})",
            render_expr(left),
            operator,
            render_expr(right)
        ),
        Expr::If { .. } => String::new(),
    }
}

fn math_operator(operator: &str) -> &'static str {
    match operator {
        "*" => "product",
        "+" => "sum",
        "-" => "difference",
        "/" => "quotient",
        _ => "sum",
    }
}

fn comparison_predicate(operator: &str) -> &'static str {
    match operator {
        "=" => "equalTo",
        "<" => "lessThan",
        ">" => "greaterThan",
        "<=" => "notGreaterThan",
        ">=" => "notLessThan",
        _ => "sum",
    }
}

fn negated_predicate(operator: &str) -> &'static str {
    match operator {
        "=" => "notEqualTo",
        "<" => "notLessThan",
        ">" => "notGreaterThan",
        "<=" => "greaterThan",
        ">=" => "lessThan",
        _ => "sum",
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const SCORING: &str = r#"@prefix tt: <https://fantatt.org/ontology/tt#> .
@prefix r:  <https://fantatt.org/rules/scoring/1.0.0#> .
@prefix rule: <https://fantatt.org/rules/> .

r:adjustedOpponentRating a rule:Rule ;
  r:when {
    ?app tt:opponent ?opp .
    ?opp tt:gender tt:Female .
    ?player tt:gender tt:Male .
    ?opp tt:rating ?base .
  } ;
  r:assert { ?app tt:opponentRatingAdjusted (base * 0.75) } .

r:ratingMultiplier a rule:Rule ;
  r:when {
    ?app a tt:PlayerAppearance ; tt:appearanceKind tt:Singles ;
         tt:player ?player ; tt:opponentRatingAdjusted ?adj .
    ?player tt:rating ?own .
    ?adj - ?own = (diff) .
    ?diff / 400 = (ratio) .
  } ;
  r:assert { ?app tt:ratingRatio ?ratio ;
             r:multiplier (if(ratio > 1.0, ratio, 1.0)) } .
"#;

    const ROSTER: &str = r#"@prefix tt: <https://fantatt.org/ontology/tt#> .
@prefix r:  <https://fantatt.org/rules/roster/1.0.0#> .
@prefix rule: <https://fantatt.org/rules/> .

r:squadSize a rule:Rule ;
  r:when {
    ?squad a tt:Squad .
    { SELECT ?squad (COUNT(?slot) AS ?n) WHERE {
        ?squad tt:hasSlot ?slot .
      } GROUP BY ?squad }
  } ;
  r:assert { ?squad r:squadSlotCount ?n } ;
  r:check  { ?n = 15 } ;
  r:violation r:E_RosterSize .
"#;

    const STORAGE: &str = r#"@prefix tt: <https://fantatt.org/ontology/tt#> .
@prefix r:  <https://fantatt.org/rules/scoring/1.0.0#> .
@prefix rule: <https://fantatt.org/rules/> .

r:pointsStored a rule:Rule ;
  r:when {
    ?app r:points ?points .
    ?points * 10000 = (scaled) .
    ?scaled math:rounded ?stored .
  } ;
  r:assert { ?app r:pointsStored ?stored } .

r:noTeamWinBonus a rule:Rule ;
  r:when {
    ?md a tt:Matchday .
    { FILTER NOT EXISTS { ?md tt:isTeamWin true } }
  } ;
  r:assert { ?md r:teamWinBonus 0.0 } .

r:matchdayPoints a rule:Rule ;
  r:when {
    { SELECT ?md (COALESCE(SUM(?points), 0) AS ?total) WHERE {
        ?md a tt:Matchday .
        OPTIONAL { ?app tt:matchday ?md . ?app r:points ?points }
      } GROUP BY ?md }
  } ;
  r:assert { ?md r:matchdayPoints ?total } .

r:doubletBonus a rule:Rule ;
  r:when {
    { SELECT ?md (COUNT(DISTINCT ?win) AS ?n) (IF(COUNT(DISTINCT ?win) = 2, 2.0, 0.0) AS ?bonus) WHERE {
        ?md a tt:Matchday .
        OPTIONAL { ?win tt:matchday ?md ; tt:appearanceKind tt:Singles ;
                   tt:outcome tt:Win ; tt:played true . }
      } GROUP BY ?md }
  } ;
  r:assert { ?md r:doubletBonus ?bonus } .
"#;

    fn rules(text: &str) -> Vec<String> {
        let book = super::super::book::read_book("case", text).expect("book");
        let program = Program::compile(&book, "").expect("program");
        program.rules
    }

    #[test]
    fn an_arithmetic_conclusion_lifts_its_builtin_into_the_premise() {
        let rules = rules(SCORING);
        assert_eq!(
            rules[0],
            "{ ?app tt:opponent ?opp . ?opp tt:gender tt:Female . ?player tt:gender tt:Male . ?opp tt:rating ?base . (?base 0.75) math:product ?g0 } => { ?app tt:opponentRatingAdjusted ?g0 } ."
        );
    }

    #[test]
    fn a_chained_rating_multiplier_reads_its_bindings_in_order() {
        let rules = rules(SCORING);
        let premise = &rules[1];
        assert!(
            premise.contains("(?adj ?own) math:difference ?diff"),
            "{premise}"
        );
        assert!(
            premise.contains("(?diff 400) math:quotient ?ratio"),
            "{premise}"
        );
        assert!(
            premise.contains("?app rdf:type tt:PlayerAppearance"),
            "{premise}"
        );
    }

    #[test]
    fn an_if_selector_doubles_the_rule_once_per_branch() {
        let rules = rules(SCORING);
        assert_eq!(rules.len(), 3, "{rules:#?}");
        assert!(
            rules[1].contains("?ratio math:greaterThan 1.0"),
            "{}",
            rules[1]
        );
        assert!(
            rules[1].ends_with("=> { ?app tt:ratingRatio ?ratio . ?app r:multiplier ?ratio } .")
        );
        assert!(
            rules[2].contains("?ratio math:notGreaterThan 1.0"),
            "{}",
            rules[2]
        );
        assert!(rules[2].ends_with("=> { ?app tt:ratingRatio ?ratio . ?app r:multiplier 1.0 } ."));
    }

    #[test]
    fn an_aggregate_rule_reads_its_evidence_and_reports_its_violation() {
        let rules = rules(ROSTER);
        assert_eq!(
            rules[0],
            "{ ?row r:squadSizeSquad ?squad . ?row r:squadSizeN ?n . ?n math:equalTo 15 } => { ?squad r:squadSlotCount ?n } ."
        );
        assert_eq!(
            rules[1],
            "{ ?row r:squadSizeSquad ?squad . ?row r:squadSizeN ?n . ?n math:notEqualTo 15 } => { ?squad r:violation [ r:code r:E_RosterSize ; r:rule \"case.squadSize\" ] } ."
        );
    }

    #[test]
    fn a_rounding_assignment_scales_and_rounds_in_the_premise() {
        let rules = rules(STORAGE);
        assert_eq!(
            rules[0],
            "{ ?app r:points ?points . (?points 10000) math:product ?scaled . ?scaled math:rounded ?stored } => { ?app r:pointsStored ?stored } ."
        );
    }

    #[test]
    fn a_default_rule_guards_on_the_absent_fact_without_a_violation() {
        let rules = rules(STORAGE);
        let default = &rules[1];
        assert!(default.contains("log:notIncludes"), "{default}");
        assert!(
            default.ends_with("=> { ?md r:teamWinBonus 0.0 } ."),
            "{default}"
        );
        assert_eq!(rules.len(), 4, "{rules:#?}");
    }

    #[test]
    fn an_aggregate_sum_reads_its_rows_as_evidence() {
        let rules = rules(STORAGE);
        assert_eq!(
            rules[2],
            "{ ?row r:matchdayPointsMd ?md . ?row r:matchdayPointsTotal ?total } => { ?md r:matchdayPoints ?total } ."
        );
    }

    #[test]
    fn a_bridged_expression_binds_the_value_the_rule_asserts() {
        let rules = rules(STORAGE);
        assert_eq!(
            rules[3],
            "{ ?row r:doubletBonusMd ?md . ?row r:doubletBonusBonus ?bonus } => { ?md r:doubletBonus ?bonus } ."
        );
    }

    #[test]
    fn the_compiled_document_carries_the_prefixes_the_rules_read() {
        let book = super::super::book::read_book("case", SCORING).expect("book");
        let program = Program::compile(&book, "").expect("program");
        let document = program.to_n3().expect("document");
        assert!(document.contains("@prefix math: <http://www.w3.org/2000/10/swap/math#> ."));
        assert!(document.contains("@prefix r: <https://fantatt.org/rules/scoring/1.0.0#> ."));
    }
}
