//! The published rows: one cost row per player per league, replaced in place so
//! a recompute republishes the same rows rather than forking history
//! (docs/24-cost-index.md §7).

use sqlx::{PgPool, Postgres, Transaction};

use crate::ids::deterministic_id;

/// One derived cost, as the rules state it.
#[derive(Debug, PartialEq)]
pub struct CostRow {
    pub player_id: String,
    pub cost_stored: i64,
}

/// What one publication records beside the stored value.
#[derive(Debug, PartialEq)]
pub struct Provenance {
    pub ruleset_version: String,
    pub derivation_commit: String,
}

/// What one publication writes: the league, the provenance, and the rows.
pub struct Publish<'a> {
    pub league_id: &'a str,
    pub provenance: &'a Provenance,
    pub rows: &'a [CostRow],
}

/// One priced row, addressed by the player and the league it is published for.
/// why: a deterministic id lets a recompute replace the row it published
/// instead of looking one up before every write.
async fn write_row(
    transaction: &mut Transaction<'_, Postgres>,
    job: &Publish<'_>,
    row: &CostRow,
) -> Result<u64, sqlx::Error> {
    sqlx::query!("INSERT INTO fantatt.cost_index (cost_id, player_id, league_id, cost_stored, ruleset_version, derivation_commit) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (player_id, league_id) DO UPDATE SET cost_stored = EXCLUDED.cost_stored, ruleset_version = EXCLUDED.ruleset_version, derivation_commit = EXCLUDED.derivation_commit, computed_at = now()",
        deterministic_id("cst", &[&row.player_id, job.league_id]),
        row.player_id,
        job.league_id,
        row.cost_stored,
        job.provenance.ruleset_version,
        job.provenance.derivation_commit
    )
    .execute(&mut **transaction)
    .await
    .map(|result| result.rows_affected())
}

/// Replaces one league's published prices in one transaction.
pub async fn publish(pool: &PgPool, job: &Publish<'_>) -> Result<u64, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let mut written = 0;
    for row in job.rows {
        written += write_row(&mut transaction, job, row).await?;
    }
    transaction.commit().await?;
    Ok(written)
}
