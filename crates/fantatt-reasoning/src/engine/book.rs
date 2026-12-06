//! The rule-shape reader: an authored entry-point file becomes a `RuleBook`.
//!
//! An entry point carries N3 rules in the `rule:` vocabulary — each rule names
//! the pattern it reads (`when`), the facts it derives (`assert`), the condition
//! those facts must satisfy (`check`), and the violation a failing check
//! reports (`violation`). The bodies are authored for review, so the reader
//! keeps them verbatim and leaves interpretation to the compiler.

use std::collections::BTreeMap;

/// A prefix directive the rule file declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefix {
    pub name: String,
    pub iri: String,
}

/// One rule as the file authors it: name plus the bodies it declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleShape {
    pub name: String,
    pub when: String,
    pub assert: Option<String>,
    pub check: Option<String>,
    pub violation: Option<String>,
}

impl RuleShape {
    pub fn is_aggregate(&self) -> bool {
        self.when.contains("SELECT")
    }

    /// Every variable the rule reads, across the bodies it declares, in order
    /// of first appearance: the projection the bridge asks for and the facts
    /// the violation rule reads.
    pub fn variables(&self) -> Vec<String> {
        let mut variables = super::syntax::variables(&self.when);
        for body in [&self.assert, &self.check].into_iter().flatten() {
            for variable in super::syntax::variables(body) {
                if !variables.contains(&variable) {
                    variables.push(variable);
                }
            }
        }
        variables
    }

    /// The variables one declared body names, in order of first appearance.
    pub fn body_variables(body: Option<&String>) -> Vec<String> {
        body.as_ref()
            .map(|body| super::syntax::variables(body))
            .unwrap_or_default()
    }
}

/// Every rule an entry-point file declares, with its prefixes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleBook {
    pub entrypoint: String,
    pub prefixes: Vec<Prefix>,
    pub rules: Vec<RuleShape>,
}

impl RuleBook {
    pub fn prefix_map(&self) -> BTreeMap<String, String> {
        self.prefixes
            .iter()
            .map(|prefix| (prefix.name.clone(), prefix.iri.clone()))
            .collect()
    }

    pub fn qualified(&self, rule: &RuleShape) -> String {
        format!("{}.{}", self.entrypoint, rule.name)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BookError {
    #[error("the rule file declares no rule in the rule: vocabulary")]
    NoRules { entrypoint: String },

    #[error("rule {rule} is missing its when body")]
    MissingWhen { rule: String },

    #[error("rule {rule} has an unterminated body at offset {offset}")]
    Unterminated { rule: String, offset: usize },

    #[error("rule {rule} declares the unknown key {key}")]
    UnknownKey { rule: String, key: String },

    #[error("rule {rule} declares a violation without a check")]
    ViolationWithoutCheck { rule: String },
}

/// Read the entry-point file into its rules, prefix directives included.
pub fn read_book(entrypoint: &str, text: &str) -> Result<RuleBook, BookError> {
    let stripped = strip_line_comments(text);
    let prefixes = read_prefixes(&stripped);
    let rules = read_rules(entrypoint, &stripped)?;
    if rules.is_empty() {
        return Err(BookError::NoRules {
            entrypoint: entrypoint.to_string(),
        });
    }
    Ok(RuleBook {
        entrypoint: entrypoint.to_string(),
        prefixes,
        rules,
    })
}

fn strip_line_comments(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The prefix directives a text declares, whatever it is.
pub fn read_prefixes(text: &str) -> Vec<Prefix> {
    text.lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("@prefix "))
        .filter_map(|line| line.strip_suffix(" ."))
        .filter_map(|line| line.split_once(':'))
        .filter_map(|(name, iri)| {
            let iri = iri.trim().strip_prefix('<')?.strip_suffix('>')?;
            Some(Prefix {
                name: name.trim().to_string(),
                iri: iri.to_string(),
            })
        })
        .collect()
}

const BODY_KEYS: &[&str] = &["r:when", "r:assert", "r:check", "r:violation"];

fn read_rules(entrypoint: &str, text: &str) -> Result<Vec<RuleShape>, BookError> {
    let mut rules = Vec::new();
    for (offset, name) in rule_starts(text) {
        let end = block_end(text, offset).ok_or(BookError::Unterminated {
            rule: qualify(entrypoint, &name),
            offset,
        })?;
        rules.push(read_rule(entrypoint, &name, &text[offset..end])?);
    }
    Ok(rules)
}

fn qualify(entrypoint: &str, name: &str) -> String {
    format!("{entrypoint}.{name}")
}

fn rule_starts(text: &str) -> Vec<(usize, String)> {
    let mut starts = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some(name) = rule_start(line) {
            starts.push((offset, name));
        }
        offset += line.len();
    }
    starts
}

fn rule_start(line: &str) -> Option<String> {
    let rest = line.trim().strip_suffix(" a rule:Rule ;")?;
    rest.rsplit(':').next().map(str::to_string)
}

/// The offset just past the rule block's terminating `.` outside any body.
fn block_end(text: &str, start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, character) in text[start..].char_indices() {
        depth = adjust_depth(character, depth)?;
        if depth == 0 && character == '.' {
            return Some(start + index + 1);
        }
    }
    None
}

fn adjust_depth(character: char, depth: usize) -> Option<usize> {
    match character {
        '{' | '(' => Some(depth + 1),
        '}' | ')' => Some(depth.checked_sub(1)?),
        _ => Some(depth),
    }
}

fn read_rule(entrypoint: &str, name: &str, block: &str) -> Result<RuleShape, BookError> {
    let qualified = qualify(entrypoint, name);
    let body = block
        .split_once(';')
        .map(|(_, rest)| rest)
        .unwrap_or_default();
    let mut shape = RuleShape {
        name: name.to_string(),
        when: String::new(),
        assert: None,
        check: None,
        violation: None,
    };
    for (key, value) in keyed_bodies(&qualified, body)? {
        assign(&mut shape, key, value);
    }
    check_shape(&mut shape, qualified)?;
    Ok(shape)
}

/// The reader's invariants over one shape: a rule names its when body, a
/// violation names the check it reports, and a check that always holds takes
/// no violation with it.
fn check_shape(shape: &mut RuleShape, qualified: String) -> Result<(), BookError> {
    if shape.when.is_empty() {
        return Err(BookError::MissingWhen { rule: qualified });
    }
    // why: a check that always holds can never report a violation, so the
    // reader drops the pair instead of compiling a rule that cannot fire.
    if shape.check.as_deref() == Some("true") {
        shape.check = None;
        shape.violation = None;
    }
    if shape.violation.is_some() && shape.check.is_none() {
        return Err(BookError::ViolationWithoutCheck { rule: qualified });
    }
    Ok(())
}

/// One keyed body into the shape it belongs to.
fn assign(shape: &mut RuleShape, key: String, value: String) {
    match key.as_str() {
        "r:when" => shape.when = value,
        "r:assert" => shape.assert = Some(value),
        "r:check" => shape.check = Some(value),
        _ => shape.violation = Some(value),
    }
}

fn keyed_bodies(rule: &str, body: &str) -> Result<Vec<(String, String)>, BookError> {
    let mut bodies = Vec::new();
    let mut rest = body.trim();
    while !rest.is_empty() {
        let (key, value, tail) = split_pair(rest);
        if !BODY_KEYS.contains(&key.as_str()) {
            return Err(BookError::UnknownKey {
                rule: rule.to_string(),
                key,
            });
        }
        bodies.push((key, value));
        rest = tail;
    }
    Ok(bodies)
}

fn split_pair(text: &str) -> (String, String, &str) {
    let text = text.trim_start();
    let Some(colon) = text.find(':') else {
        return (String::new(), String::new(), "");
    };
    let end = colon
        + text[colon..]
            .find(char::is_whitespace)
            .unwrap_or(text.len() - colon);
    let (value, tail) = split_value(&text[end..]);
    (text[..end].to_string(), value, tail)
}

fn split_value(text: &str) -> (String, &str) {
    if let Some(open) = text.find('{') {
        let close = matching_brace(text, open);
        let value = text[open + 1..close].trim().to_string();
        let tail = text[close + 1..]
            .trim_start()
            .trim_start_matches([';', '.']);
        return (value, tail.trim_start());
    }
    let end = text.find(';').unwrap_or(text.len());
    let end = text[..end].rfind('.').unwrap_or(end);
    let tail = &text[end..];
    (
        text[..end].trim().to_string(),
        tail.trim_start_matches([';', '.', ' ']),
    )
}

fn matching_brace(text: &str, open: usize) -> usize {
    let mut depth = 0usize;
    for (index, character) in text[open..].char_indices() {
        match adjust_depth(character, depth) {
            Some(next) => depth = next,
            None => return open + index,
        }
        if depth == 0 {
            return open + index;
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"# the roster rules
@prefix tt: <https://fantatt.org/ontology/tt#> .
@prefix r:  <https://fantatt.org/rules/roster/1.0.0#> .
@prefix rule: <https://fantatt.org/rules/> .

# INV-2: a squad fields fifteen slots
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

    #[test]
    fn the_reader_keeps_every_authored_body_verbatim() {
        let book = read_book("roster.validate", SAMPLE).expect("book");
        assert_eq!(
            book.prefixes,
            vec![
                prefix("tt", "https://fantatt.org/ontology/tt#"),
                prefix("r", "https://fantatt.org/rules/roster/1.0.0#"),
                prefix("rule", "https://fantatt.org/rules/"),
            ]
        );
        let rule = &book.rules[0];
        assert_eq!(rule.name, "squadSize");
        assert!(rule.when.contains("?squad a tt:Squad ."));
        assert!(rule.when.contains("SELECT ?squad (COUNT(?slot) AS ?n)"));
        assert_eq!(rule.assert.as_deref(), Some("?squad r:squadSlotCount ?n"));
        assert_eq!(rule.check.as_deref(), Some("?n = 15"));
        assert_eq!(rule.violation.as_deref(), Some("r:E_RosterSize"));
        assert_eq!(book.qualified(rule), "roster.validate.squadSize");
    }

    fn prefix(name: &str, iri: &str) -> Prefix {
        Prefix {
            name: name.to_string(),
            iri: iri.to_string(),
        }
    }

    #[test]
    fn a_rule_whose_select_materialises_reads_as_aggregate() {
        let book = read_book("roster.validate", SAMPLE).expect("book");
        assert!(book.rules[0].is_aggregate());
        assert_eq!(
            book.rules[0].variables(),
            vec!["squad".to_string(), "slot".to_string(), "n".to_string()]
        );
    }

    #[test]
    fn a_file_without_a_rule_fails_naming_the_entry_point() {
        let error = read_book("roster.validate", "@prefix tt: <https://x#> .").unwrap_err();
        assert!(matches!(error, BookError::NoRules { .. }));
    }

    #[test]
    fn a_rule_with_an_unknown_key_fails_naming_the_key() {
        let text = SAMPLE.replace(
            "r:assert { ?squad r:squadSlotCount ?n } ;",
            "r:asserts { ?x } ;",
        );
        let error = read_book("roster.validate", &text).unwrap_err();
        match error {
            BookError::UnknownKey { rule, key } => {
                assert_eq!(rule, "roster.validate.squadSize");
                assert_eq!(key, "r:asserts");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn a_rule_without_a_when_body_fails_naming_the_rule() {
        let text = SAMPLE.replace(
            "  r:when {\n    ?squad a tt:Squad .\n    { SELECT ?squad (COUNT(?slot) AS ?n) WHERE {\n        ?squad tt:hasSlot ?slot .\n      } GROUP BY ?squad }\n  } ;\n",
            "",
        );
        let error = read_book("roster.validate", &text).unwrap_err();
        assert!(matches!(error, BookError::MissingWhen { .. }), "{error}");
    }

    #[test]
    fn a_check_that_always_holds_carries_no_violation() {
        let text = SAMPLE.replace("r:check  { ?n = 15 } ;", "r:check  { true } ;");
        let book = read_book("roster.validate", &text).expect("book");
        assert_eq!(book.rules[0].check, None);
        assert_eq!(book.rules[0].violation, None);
    }

    #[test]
    fn a_violation_without_a_check_fails_naming_the_rule() {
        let text = SAMPLE.replace(
            "r:check  { ?n = 15 } ;\n  r:violation r:E_RosterSize .",
            "r:violation r:E_RosterSize .",
        );
        let error = read_book("roster.validate", &text).unwrap_err();
        assert!(
            matches!(error, BookError::ViolationWithoutCheck { .. }),
            "{error}"
        );
    }
}
