//! The conformance harness: every golden case in the committed bundles decides
//! against the engine, and a rule that stops deciding what its case documents
//! fails the run instead of quietly changing what a verdict means.

use std::collections::BTreeSet;

use fantatt_reasoning::engine::{self, Request, Verdict};
use fantatt_rules::BundleSet;

fn main() {
    match run() {
        Ok(count) => println!("conformance: {count} golden cases decide as documented"),
        Err(error) => {
            eprintln!("conformance: {error}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<usize, String> {
    let set = BundleSet::discover().map_err(|error| error.to_string())?;
    let mut cases = 0;
    for bundle in set.bundles().map_err(|error| error.to_string())? {
        for entrypoint in bundle.manifest().entrypoints.iter() {
            cases += 1;
            decide(&bundle, entrypoint)?;
            println!("  {entrypoint}: decided");
        }
    }
    Ok(cases)
}

/// One entry point: the engine decides its case's document against the case's
/// contract, and the certificate it emits re-checks against the program that
/// produced it.
fn decide(bundle: &fantatt_rules::Bundle, entrypoint: &str) -> Result<(), String> {
    let case = Case::read(bundle, entrypoint)?;
    let request = Request {
        entrypoint: entrypoint.to_string(),
        rules_n3: case.rules.clone(),
        documents: vec![case.input.clone()],
        graph_name: format!("data:{entrypoint}/derived/conformance"),
    };
    let evaluation =
        engine::evaluate(&request).map_err(|error| format!("{entrypoint}: {error}"))?;
    case.compare(&evaluation)?;
    let program =
        engine::proof::program_of(&request).map_err(|error| format!("{entrypoint}: {error}"))?;
    let report = engine::proof::check(&program, &evaluation.certificate)
        .map_err(|error| format!("{entrypoint}: {error}"))?;
    if !report.valid() {
        return Err(format!("{entrypoint}: the certificate does not check"));
    }
    Ok(())
}

struct Case {
    rules: String,
    input: String,
    contract: Contract,
    expected: BTreeSet<String>,
}

impl Case {
    fn read(bundle: &fantatt_rules::Bundle, entrypoint: &str) -> Result<Self, String> {
        let rules = text(bundle, &format!("rules/{entrypoint}.n3"))?;
        let input = text(bundle, &format!("tests/golden/{entrypoint}/input.ttl"))?;
        let contract = Contract::read(&text(
            bundle,
            &format!("tests/golden/{entrypoint}/expected.proof"),
        )?)?;
        let expected = facts(&text(
            bundle,
            &format!("tests/golden/{entrypoint}/expected.ttl"),
        )?)
        .map_err(|error| format!("{entrypoint} expected.ttl: {error}"))?;
        Ok(Self {
            rules,
            input,
            contract,
            expected,
        })
    }

    fn compare(&self, evaluation: &engine::Evaluation) -> Result<(), String> {
        self.compare_verdict(evaluation)?;
        self.compare_rules(evaluation)?;
        self.compare_facts(evaluation)
    }

    fn compare_verdict(&self, evaluation: &engine::Evaluation) -> Result<(), String> {
        match (&evaluation.verdict, self.contract.verdict.as_str()) {
            (Verdict::Invalid { violations, .. }, "invalid") => self.compare_violations(
                &violations
                    .iter()
                    .map(|violation| violation.code.clone())
                    .collect::<Vec<_>>(),
            ),
            (Verdict::Checked { .. }, "checked") if evaluation.violations().is_empty() => Ok(()),
            (Verdict::Checked { .. }, "checked") => {
                Err("the case documents no violation, the engine reports one".to_string())
            }
            _ => Err(format!(
                "the case documents the verdict {}, the engine decided otherwise",
                self.contract.verdict
            )),
        }
    }

    /// Every code the case documents, reported by the engine.
    fn compare_violations(&self, codes: &[String]) -> Result<(), String> {
        for code in &self.contract.violations {
            if !codes.iter().any(|reported| reported == code) {
                return Err(format!(
                    "the case documents {code}, which the engine does not report"
                ));
            }
        }
        Ok(())
    }

    fn compare_rules(&self, evaluation: &engine::Evaluation) -> Result<(), String> {
        let fired: BTreeSet<&str> = evaluation
            .rules_fired()
            .iter()
            .map(String::as_str)
            .collect();
        for rule in &self.contract.rules_fired {
            if !fired.contains(rule.as_str()) {
                return Err(format!(
                    "the case documents {rule} firing, the engine does not fire it"
                ));
            }
        }
        if fired.len() != self.contract.rules_fired.len() {
            return Err("the engine fires a rule the case does not document".to_string());
        }
        Ok(())
    }

    fn compare_facts(&self, evaluation: &engine::Evaluation) -> Result<(), String> {
        let derived: BTreeSet<String> = evaluation.quads.iter().map(canonical_quad).collect();
        let missing: Vec<&String> = self.expected.difference(&derived).collect();
        let extra: Vec<&String> = derived.difference(&self.expected).collect();
        if missing.is_empty() && extra.is_empty() {
            return Ok(());
        }
        Err(format!(
            "the derived facts differ: missing {missing:?}, unexpected {extra:?}"
        ))
    }
}

struct Contract {
    verdict: String,
    rules_fired: Vec<String>,
    violations: Vec<String>,
}

impl Contract {
    fn read(text: &str) -> Result<Self, String> {
        let mut contract = Self {
            verdict: String::new(),
            rules_fired: Vec::new(),
            violations: Vec::new(),
        };
        let mut section = Section::None;
        for line in text.lines() {
            section = read_line(&mut contract, section, line.trim());
        }
        if contract.verdict.is_empty() {
            return Err("the contract states no verdict".to_string());
        }
        Ok(contract)
    }
}

/// One contract line into the contract, returning the section it opens.
fn read_line(contract: &mut Contract, section: Section, line: &str) -> Section {
    if let Some(verdict) = line.strip_prefix("verdict:") {
        contract.verdict = verdict.trim().to_string();
        return section;
    }
    match line {
        "rules-fired:" => return Section::Rules,
        "violations:" => return Section::Violations,
        item if line.starts_with("- ") => {
            let item = item[2..].trim().to_string();
            match section {
                Section::Rules => contract.rules_fired.push(item),
                Section::Violations => contract.violations.push(code_of(&item)),
                Section::None => {}
            }
        }
        _ => {}
    }
    section
}

enum Section {
    None,
    Rules,
    Violations,
}

/// The violation code a contract item names, before its explanation.
fn code_of(item: &str) -> String {
    item.split(':').next().unwrap_or(item).trim().to_string()
}

fn text(bundle: &fantatt_rules::Bundle, relative: &str) -> Result<String, String> {
    let file = bundle
        .files()
        .iter()
        .find(|file| file.relative == relative)
        .ok_or_else(|| format!("the bundle carries no {relative}"))?;
    String::from_utf8(file.bytes.clone()).map_err(|_| format!("{relative} is not UTF-8"))
}

/// The facts a Turtle document states, as canonical comparison lines.
fn facts(text: &str) -> Result<BTreeSet<String>, String> {
    use oxigraph::io::{RdfFormat, RdfParser};

    let quads: Vec<_> = RdfParser::from_format(RdfFormat::Turtle)
        .for_reader(text.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    Ok(quads.iter().map(canonical_quad).collect())
}

/// One quad as a canonical comparison line: a numeric literal reads as its
/// value, so the datatype a reasoner renders carries no meaning here.
fn canonical_quad(quad: &oxigraph::model::Quad) -> String {
    use oxigraph::model::Term;

    let object = match &quad.object {
        Term::Literal(literal) => canonical_literal(
            literal.value(),
            Some(literal.datatype().as_str().to_string()),
        ),
        other => other.to_string(),
    };
    format!("{} {} {}", quad.subject, quad.predicate, object)
}

fn canonical_literal(value: &str, datatype: Option<String>) -> String {
    let numeric = matches!(
        datatype.as_deref(),
        Some("http://www.w3.org/2001/XMLSchema#integer")
            | Some("http://www.w3.org/2001/XMLSchema#decimal")
            | Some("http://www.w3.org/2001/XMLSchema#double")
    );
    if numeric && let Ok(number) = value.parse::<f64>() {
        return format!("{number}");
    }
    format!("\"{value}\"")
}
