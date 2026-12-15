//! The cost index recompute job (goal G2.3): one league's prices are derived by
//! the `cost.index` entry point from the facts the read model carries and
//! published to `fantatt.cost_index`, one row per player per league naming the
//! ruleset version that produced it (docs/24-cost-index.md §6 and §7).
//!
//! The job is enqueued as `recompute.cost` and drained by the worker; it is
//! idempotent, so republishing the same inputs writes the same rows.

pub mod document;
pub mod inputs;
pub mod publish;

use std::collections::HashSet;

use fantatt_reasoning::GraphError;
use fantatt_reasoning::engine::{self, Request};
use fantatt_rules::BundleSet;
use oxigraph::model::{NamedOrBlankNode, Quad, Term};
use sqlx::PgPool;

use document::document;
use inputs::{CostInput, League, read_league, read_players};
use publish::{CostRow, Provenance, publish};

/// The entry point that prices a player.
pub const ENTRYPOINT: &str = "cost.index";

/// The job type the queue carries a recompute on.
pub const JOB_TYPE: &str = "recompute.cost";

/// The bundle the entry point lives in.
const BUNDLE: &str = "fantatt-core";

/// The predicate the derived costs carry.
const COST_STORED: &str = "https://fantatt.org/rules/cost/1.0.0#costStored";

/// The minor units one major currency unit carries.
const MINOR_UNITS: f64 = 100.0;

/// Why a recompute could not publish.
#[derive(Debug, thiserror::Error)]
pub enum CostError {
    #[error("the rule bundle could not be loaded: {0}")]
    Bundle(#[from] fantatt_rules::BundleError),

    #[error("the cost inputs could not be read: {0}")]
    Inputs(#[from] sqlx::Error),

    #[error("the engine refused the derivation: {0}")]
    Engine(#[from] GraphError),

    #[error("the proof certificate could not be checked: {0}")]
    ProofEngine(#[from] fantatt_reasoning::engine::proof::ProofError),

    #[error("the proof certificate does not check")]
    Proof,

    #[error("no league carries the id {0}")]
    UnknownLeague(String),

    #[error("the {BUNDLE} bundle carries no {ENTRYPOINT} entry point")]
    MissingEntrypoint,

    #[error("the {ENTRYPOINT} rule file is not UTF-8")]
    RuleFile,

    #[error("the derivation prices no {0}")]
    MissingCost(String),
}

/// What one recompute published.
pub struct Report {
    /// The ruleset version the published prices name.
    pub ruleset_version: String,
    /// The rows the recompute wrote.
    pub published: u64,
}

/// Reprices one league's pool and publishes the index.
pub async fn recompute(pool: &PgPool, league_id: &str) -> Result<Report, CostError> {
    let Some(league) = read_league(pool, league_id).await? else {
        return Err(CostError::UnknownLeague(league_id.to_owned()));
    };
    let inputs = read_players(pool, league_id, &league).await?;
    let rules = rules()?;
    let graph = document(league_id, &inputs, budget(&league));
    let evaluation = decide(&rules.n3, &graph)?;
    let rows = costs(&evaluation, &inputs)?;
    let job = publish::Publish {
        league_id,
        provenance: &provenance_of(&evaluation, &rules),
        rows: &rows,
    };
    let published = publish(pool, &job).await?;
    Ok(Report {
        ruleset_version: rules.version,
        published,
    })
}

/// The provenance every published row names: the ruleset version and the
/// derivation commit of the run that produced the rows.
fn provenance_of(evaluation: &engine::Evaluation, rules: &Rules) -> Provenance {
    Provenance {
        ruleset_version: rules.version.clone(),
        derivation_commit: evaluation.commit.as_str().to_owned(),
    }
}

/// The entry point's rules and the version of the bundle that carries them.
struct Rules {
    n3: String,
    version: String,
}

fn rules() -> Result<Rules, CostError> {
    let set = BundleSet::discover()?;
    let bundle = set
        .bundles()?
        .into_iter()
        .find(|bundle| bundle.name() == BUNDLE)
        .ok_or(CostError::MissingEntrypoint)?;
    let file = bundle
        .files()
        .iter()
        .find(|file| file.relative == format!("rules/{ENTRYPOINT}.n3"))
        .ok_or(CostError::MissingEntrypoint)?;
    let n3 = String::from_utf8(file.bytes.clone()).map_err(|_| CostError::RuleFile)?;
    Ok(Rules {
        n3,
        version: bundle.ruleset_version().as_str().to_owned(),
    })
}

/// The league's starting budget in major currency units.
fn budget(league: &League) -> f64 {
    league.budget_minor as f64 / MINOR_UNITS
}

/// Decides one document and re-checks the certificate the engine emitted.
fn decide(n3: &str, document: &str) -> Result<engine::Evaluation, CostError> {
    let request = Request {
        entrypoint: ENTRYPOINT.to_owned(),
        rules_n3: n3.to_owned(),
        documents: vec![document.to_owned()],
        graph_name: format!("data:{ENTRYPOINT}/derived/job"),
    };
    let evaluation = engine::evaluate(&request)?;
    let program = engine::proof::program_of(&request)?;
    let report = engine::proof::check(&program, &evaluation.certificate)?;
    if !report.valid() {
        return Err(CostError::Proof);
    }
    Ok(evaluation)
}

/// The stored costs the derivation reached, one per priced player, in player
/// order. why: a player the document names but the derivation prices nothing
/// for is a rule bug, and publishing a partial index would hide it.
fn costs(evaluation: &engine::Evaluation, inputs: &[CostInput]) -> Result<Vec<CostRow>, CostError> {
    let rows = stored_costs(evaluation);
    let priced: HashSet<&str> = rows.iter().map(|row| row.player_id.as_str()).collect();
    if let Some(input) = inputs
        .iter()
        .find(|input| !priced.contains(input.player_id.as_str()))
    {
        return Err(CostError::MissingCost(input.player_id.clone()));
    }
    Ok(rows)
}

/// The cost rows the derived quads carry.
fn stored_costs(evaluation: &engine::Evaluation) -> Vec<CostRow> {
    let mut rows: Vec<CostRow> = evaluation
        .quads
        .iter()
        .filter(|quad| quad.predicate.as_str() == COST_STORED)
        .filter_map(stored_cost)
        .collect();
    rows.sort_by(|left, right| left.player_id.cmp(&right.player_id));
    rows
}

/// One derived cost, when the quad names a player node and stores an integer.
fn stored_cost(quad: &Quad) -> Option<CostRow> {
    let NamedOrBlankNode::NamedNode(subject) = &quad.subject else {
        return None;
    };
    let player_id = document::player_id_of(subject.as_str())?;
    let Term::Literal(literal) = &quad.object else {
        return None;
    };
    Some(CostRow {
        player_id: player_id.to_owned(),
        cost_stored: literal.value().parse().ok()?,
    })
}
