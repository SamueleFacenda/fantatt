//! `fantatt-rules verify`: load every rule bundle under `rules/` and report the
//! content-addressed version each one holds.
//!
//! `fantatt-rules shapes`: validate every conformance golden case every shapes
//! bundle carries — the case input graph against the compiled shapes must
//! produce exactly the violations the case records.

use std::process::ExitCode;

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("shapes") => shapes(),
        _ => verify(),
    }
}

fn verify() -> ExitCode {
    match run(fantatt_rules::BundleSet::verify) {
        Ok(report) => {
            println!("rule bundles verified: {report}");
            ExitCode::SUCCESS
        }
        Err(error) => failure(error),
    }
}

fn shapes() -> ExitCode {
    match run(|discovered| {
        let bundles = discovered.bundles()?;
        fantatt_rules::shapes::conformance(&bundles)
    }) {
        Ok(outcomes) => {
            println!(
                "shape conformance verified: {report}",
                report = summarise(&outcomes)
            );
            ExitCode::SUCCESS
        }
        Err(error) => failure(error),
    }
}

fn run<T>(
    work: impl FnOnce(&fantatt_rules::BundleSet) -> Result<T, fantatt_rules::BundleError>,
) -> Result<T, fantatt_rules::BundleError> {
    let discovered = fantatt_rules::BundleSet::discover()?;
    work(&discovered)
}

fn summarise(outcomes: &[fantatt_rules::CaseOutcome]) -> String {
    let violations: usize = outcomes
        .iter()
        .map(|outcome| outcome.violations.len())
        .sum();
    format!(
        "{} case(s), {} violation(s) recorded",
        outcomes.len(),
        violations
    )
}

fn failure(error: fantatt_rules::BundleError) -> ExitCode {
    eprintln!("error: {error}");
    ExitCode::FAILURE
}
