//! The shapes the assert pipeline validates every document against, loaded from
//! the committed rules tree.
//!
//! A document that violates a shape is quarantined: the violation travels in
//! the error, the graph is left exactly as it was, and a human resolves the
//! parked document rather than the pipeline silently repairing it.
//!
//! The shapes validate the canonical N-Triples serialisation of one document,
//! so the bytes the commit id addresses are the bytes the shapes judge.

use fantatt_rules::{BundleSet, Shapes};

use crate::error::GraphError;

/// The shapes the committed shapes bundle carries.
pub fn committed() -> Result<Shapes, GraphError> {
    let bundle = BundleSet::discover()
        .map_err(|source| GraphError::Rules { source })?
        .bundles()
        .map_err(|source| GraphError::Rules { source })?
        .into_iter()
        .find(|bundle| {
            bundle
                .manifest()
                .artifacts
                .iter()
                .any(|kind| kind == "shapes")
        })
        .ok_or_else(|| GraphError::Rules {
            source: fantatt_rules::BundleError::MissingArtifact {
                bundle: "rules".to_string(),
                artifact: "shapes".to_string(),
                path: "shapes/*.ttl".to_string(),
            },
        })?;
    Shapes::load(&bundle).map_err(|source| GraphError::Rules { source })
}
