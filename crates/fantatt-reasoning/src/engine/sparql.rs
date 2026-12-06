//! Materialisation: a run's derived facts land as quads in a named graph.
//!
//! The engine writes one derived graph per evaluation, named by the request,
//! so the commit that names the derivation also names the graph holding it.
//! A failed derivation writes nothing.

use std::collections::BTreeMap;

use oxigraph::model::{GraphName, NamedNode, Quad, Term};

use super::Request;

/// The derived facts of a run as quads in the request's named graph.
pub fn derived_quads(
    request: &Request,
    lines: &[String],
    prefixes: &BTreeMap<String, String>,
) -> Vec<Quad> {
    let graph = graph_name(&request.graph_name);
    lines
        .iter()
        .filter(|line| !is_internal(line))
        .filter_map(|line| quad(line, &graph, prefixes))
        .collect()
}

/// The report triples a rule writes to name its violation never land in the
/// derived graph the commit names.
fn is_internal(line: &str) -> bool {
    line.contains(" r:violation ") || line.contains(" r:code ") || line.contains(" r:rule ")
}

/// Load the documents a request evaluates over into one in-memory graph.
pub fn load_graph(documents: &[String]) -> Result<crate::graph::Graph, crate::error::GraphError> {
    use oxigraph::io::{RdfFormat, RdfParser};

    let graph = crate::graph::Graph::in_memory()?;
    let mut quads = Vec::new();
    for document in documents {
        quads.extend(
            RdfParser::from_format(RdfFormat::Turtle)
                .for_reader(document.as_bytes())
                .collect::<Result<Vec<_>, _>>()?,
        );
    }
    graph.insert_quads(&quads)?;
    Ok(graph)
}

/// The bindings an aggregate rule's pattern decides, read as one N3 fact per
/// projected variable: the engine's evidence for the violation rule.
pub fn bridge(
    graph: &crate::graph::Graph,
    book: &super::book::RuleBook,
    rule: &super::RuleShape,
) -> Result<Vec<String>, crate::error::GraphError> {
    let answers = graph.select(&query_of(book, rule))?;
    let variables = rule.variables();
    let mut lines = Vec::new();
    for (index, row) in answers.rows().iter().enumerate() {
        let node = format!("_:{}{}", rule.name, index);
        lines.extend(
            RowFacts {
                node: &node,
                rule_name: &rule.name,
                variables: &variables,
                row,
            }
            .render(),
        );
    }
    lines.sort();
    Ok(lines)
}

/// The query that asks the store for one rule's bindings.
fn query_of(book: &super::book::RuleBook, rule: &super::RuleShape) -> String {
    let projection = rule
        .variables()
        .iter()
        .map(|variable| format!("?{variable}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "{} SELECT {projection} WHERE {{ {} }}",
        prologue(book),
        rule.when
    )
}

/// One solution row as the evidence facts it decides.
/// One solution row as the evidence facts it decides.
struct RowFacts<'a> {
    node: &'a str,
    rule_name: &'a str,
    variables: &'a [String],
    row: &'a oxigraph::sparql::QuerySolution,
}

impl RowFacts<'_> {
    fn render(&self) -> Vec<String> {
        self.variables
            .iter()
            .filter_map(|variable| {
                let value = self.row.get(variable.as_str()).and_then(render_term)?;
                Some(format!(
                    "{} r:{}{} {value} .",
                    self.node,
                    self.rule_name,
                    super::syntax::capitalised(variable)
                ))
            })
            .collect()
    }
}

/// The prefix declarations the rule file carries, as a SPARQL prologue.
fn prologue(book: &super::book::RuleBook) -> String {
    book.prefixes
        .iter()
        .map(|prefix| format!("PREFIX {}: <{}>", prefix.name, prefix.iri))
        .collect::<Vec<_>>()
        .join("\n")
}

fn render_term(term: &oxigraph::model::Term) -> Option<String> {
    use oxigraph::model::Term;
    match term {
        Term::NamedNode(node) => Some(format!("<{}>", node.as_str())),
        Term::Literal(literal) => Some(match literal.datatype().as_str() {
            "http://www.w3.org/2001/XMLSchema#integer"
            | "http://www.w3.org/2001/XMLSchema#decimal" => literal.value().to_string(),
            _ => format!("\"{}\"", literal.value()),
        }),
        _ => None,
    }
}

fn graph_name(name: &str) -> GraphName {
    match NamedNode::new(name) {
        Ok(node) => GraphName::NamedNode(node),
        Err(_) => GraphName::DefaultGraph,
    }
}

fn quad(line: &str, graph: &GraphName, prefixes: &BTreeMap<String, String>) -> Option<Quad> {
    let mut parts = line.split_whitespace();
    let subject = parts.next()?;
    let predicate = parts.next()?;
    let object = parts.collect::<Vec<_>>().join(" ");
    Some(Quad::new(
        node(subject, prefixes)?,
        node(predicate, prefixes)?,
        object_term(&object, prefixes)?,
        graph.clone(),
    ))
}

/// One rendered N3 IRI as a node, expanded through the book's prefixes.
fn node(text: &str, prefixes: &BTreeMap<String, String>) -> Option<NamedNode> {
    if let Some(inner) = text
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
    {
        return NamedNode::new(inner.to_string()).ok();
    }
    let (name, local) = text.split_once(':')?;
    let base = prefixes.get(name)?;
    NamedNode::new(format!("{base}{local}")).ok()
}

/// One rendered N3 object as a term: an IRI, a number, a quoted string, or a
/// typed literal.
fn object_term(text: &str, prefixes: &BTreeMap<String, String>) -> Option<Term> {
    let text = clean(text);
    if let Some(inner) = bracketed(text) {
        return NamedNode::new(inner.to_string()).ok().map(Term::from);
    }
    if let Some((value, datatype)) = text.split_once("^^") {
        return typed_literal(value.trim_matches('"'), datatype, prefixes);
    }
    if let Some(value) = quoted(text) {
        return Term::from(oxigraph::model::Literal::new_simple_literal(value)).into();
    }
    if text == "true" || text == "false" {
        return boolean(text);
    }
    numeric(text)
}

/// The inside of a bracketed IRI.
fn bracketed(text: &str) -> Option<&str> {
    text.strip_prefix('<')?.strip_suffix('>')
}

/// The inside of a quoted string.
fn quoted(text: &str) -> Option<&str> {
    text.strip_prefix('"')?.strip_suffix('"')
}

/// A `value^^datatype` literal.
fn typed_literal(value: &str, datatype: &str, prefixes: &BTreeMap<String, String>) -> Option<Term> {
    let datatype = node(datatype, prefixes)?;
    Term::from(oxigraph::model::Literal::new_typed_literal(value, datatype)).into()
}

/// A rendered N3 term without the statement separator the line carries.
fn clean(text: &str) -> &str {
    text.trim().trim_end_matches(['.', ';']).trim()
}

fn boolean(text: &str) -> Option<Term> {
    let literal = oxigraph::model::Literal::new_typed_literal(
        text,
        NamedNode::new("http://www.w3.org/2001/XMLSchema#boolean").ok()?,
    );
    Term::from(literal).into()
}

fn numeric(text: &str) -> Option<Term> {
    let datatype = if text.parse::<i64>().is_ok() {
        "http://www.w3.org/2001/XMLSchema#integer"
    } else if text.parse::<f64>().is_ok() {
        "http://www.w3.org/2001/XMLSchema#decimal"
    } else {
        return None;
    };
    let literal = oxigraph::model::Literal::new_typed_literal(
        text,
        oxigraph::model::NamedNode::new(datatype).ok()?,
    );
    Term::from(literal).into()
}

/// The derived facts of a run as quads in the default graph, where the next
/// rule's bridge reads them: the scratch space the incremental derivation
/// chains through.
pub fn scratch_quads(lines: &[String], prefixes: &BTreeMap<String, String>) -> Vec<Quad> {
    let graph = GraphName::DefaultGraph;
    lines
        .iter()
        .filter(|line| !is_internal(line))
        .filter_map(|line| quad(line, &graph, prefixes))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> Request {
        Request {
            entrypoint: "case".to_string(),
            rules_n3: String::new(),
            documents: Vec::new(),
            graph_name: "data:case/derived/test".to_string(),
        }
    }

    fn prefixes() -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "tt".to_string(),
                "https://fantatt.org/ontology/tt#".to_string(),
            ),
            (
                "r".to_string(),
                "https://fantatt.org/rules/case#".to_string(),
            ),
            (
                "xsd".to_string(),
                "http://www.w3.org/2001/XMLSchema#".to_string(),
            ),
        ])
    }

    #[test]
    fn a_derived_fact_lands_in_the_request_graph() {
        let line = "<https://fantatt.org/data/appearance/1> tt:opponentRatingAdjusted 4425 .";
        let quads = derived_quads(&request(), &[line.to_string()], &prefixes());
        assert_eq!(quads.len(), 1);
        let expected_graph = GraphName::NamedNode(
            NamedNode::new("data:case/derived/test".to_string()).expect("graph"),
        );
        assert_eq!(quads[0].graph_name, expected_graph);
        let expected_object = Term::Literal(oxigraph::model::Literal::new_typed_literal(
            "4425",
            NamedNode::new("http://www.w3.org/2001/XMLSchema#integer").expect("datatype"),
        ));
        assert_eq!(quads[0].object, expected_object);
    }

    #[test]
    fn every_rendered_line_becomes_one_quad() {
        let lines = [
            "<https://fantatt.org/data/appearance/1> tt:opponentRatingAdjusted \"4425\"^^xsd:decimal .".to_string(),
            "<https://fantatt.org/data/appearance/1> tt:ratingRatio 0.8875 .".to_string(),
            "<https://fantatt.org/data/appearance/1> r:multiplier 1.0 .".to_string(),
            "<https://fantatt.org/data/appearance/2> tt:opponentRatingAdjusted 5200 .".to_string(),
            "<https://fantatt.org/data/appearance/2> tt:ratingRatio 2.825 .".to_string(),
            "<https://fantatt.org/data/appearance/2> r:multiplier 2.825 .".to_string(),
            "<https://fantatt.org/data/slot/b2-1> r:eligible true .".to_string(),
        ];
        let quads = derived_quads(&request(), &lines, &prefixes());
        assert_eq!(quads.len(), lines.len(), "{quads:#?}");
    }

    #[test]
    fn the_bookkeeping_triple_never_lands_in_the_graph() {
        let quads = derived_quads(
            &request(),
            &[
                "<https://fantatt.org/data/squad/7f2a> r:violation _:b1_abc .".to_string(),
                "_:b1_abc r:code r:E_RosterSize .".to_string(),
                "_:b1_abc r:rule \"case.squadSize\" .".to_string(),
            ],
            &prefixes(),
        );
        assert!(quads.is_empty(), "{quads:#?}");
    }

    #[test]
    fn a_quoted_string_reads_as_a_literal() {
        let quads = derived_quads(
            &request(),
            &["<https://fantatt.org/data/x> r:note \"hello\" .".to_string()],
            &prefixes(),
        );
        assert_eq!(
            quads[0].object,
            Term::Literal(oxigraph::model::Literal::new_simple_literal("hello"))
        );
    }
}
