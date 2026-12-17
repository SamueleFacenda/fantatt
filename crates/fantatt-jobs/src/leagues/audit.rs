//! The append-only audit log: how a mutation records itself, how the entries
//! read back, and how the hash chain verifies.

use sha2::{Digest, Sha256};
use sqlx::{PgPool, Postgres, Transaction};

use super::LeagueError;

/// How many audit entries one page returns.
pub const PAGE_LIMIT: i64 = 50;

/// One entry a mutation appends beside the row it changed.
#[derive(Debug)]
pub struct AuditWrite<'a> {
    pub actor_id: &'a str,
    pub league_id: &'a str,
    pub action: &'a str,
    pub entity_type: &'a str,
    pub entity_id: &'a str,
    pub payload: serde_json::Value,
}

/// Appends one entry inside the transaction that made the change, so the row
/// and its history commit together.
pub async fn append(
    transaction: &mut Transaction<'_, Postgres>,
    entry: &AuditWrite<'_>,
) -> Result<(), LeagueError> {
    sqlx::query!("INSERT INTO fantatt.audit_log (actor_id, league_id, action, entity_type, entity_id, payload) VALUES ($1, $2, $3, $4, $5, $6)", entry.actor_id, entry.league_id, entry.action, entry.entity_type, entry.entity_id, entry.payload)
        .execute(&mut **transaction)
        .await?;
    Ok(())
}

/// Appends one entry beside the change it records.
pub(super) async fn record(
    transaction: &mut Transaction<'_, Postgres>,
    entry: AuditWrite<'_>,
) -> Result<(), LeagueError> {
    append(transaction, &entry).await
}

/// One audit entry as the log reads it back.
#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub entry_id: i64,
    pub actor_id: Option<String>,
    pub league_id: Option<String>,
    pub action: String,
    pub entity_type: Option<String>,
    pub entity_id: Option<String>,
    pub payload: String,
    pub prev_hash: String,
    pub entry_hash: String,
    pub created_at: time::OffsetDateTime,
}

impl AuditEntry {
    /// The message the entry hashes, rebuilt exactly as the database trigger
    /// builds it: the pipe-joined fields, with the payload as the database
    /// renders it.
    fn chained_message(&self, previous: &str) -> String {
        let actor = self.actor_id.as_deref().unwrap_or_default();
        let league = self.league_id.as_deref().unwrap_or_default();
        let entity_type = self.entity_type.as_deref().unwrap_or_default();
        let entity_id = self.entity_id.as_deref().unwrap_or_default();
        format!(
            "{previous}|{actor}|{league}|{}|{entity_type}|{entity_id}|{}",
            self.action, self.payload
        )
    }

    /// The digest of the message the entry commits to.
    fn chained_hash(&self, previous: &str) -> String {
        sha256_hex(self.chained_message(previous).as_bytes())
    }
}

/// One page of audit entries, newest first.
#[derive(Debug, Clone)]
pub struct AuditPage {
    pub items: Vec<AuditEntry>,
    pub next_cursor: Option<i64>,
}

/// Where the chain stopped verifying.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainBreak {
    pub entry_id: i64,
    pub reason: ChainBreakReason,
}

/// How the chain broke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChainBreakReason {
    /// The entry does not point at the hash the previous entry wrote.
    PreviousHash,
    /// The entry does not hash to the digest it carries.
    EntryHash,
}

/// What one verification found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainReport {
    pub entries: usize,
    pub broken: Option<ChainBreak>,
}

/// One page of entries: how many, and which entry to stop before.
#[derive(Debug, Clone, Copy)]
pub struct AuditQuery {
    pub limit: i64,
    pub before: Option<i64>,
}

/// Reads one league's audit entries, newest first, paging before an entry.
pub async fn entries(
    pool: &PgPool,
    league_id: &str,
    query: AuditQuery,
) -> Result<AuditPage, LeagueError> {
    // why: one statement covers both pages, so the cursor is optional and the
    // first page reads from the newest entry backwards.
    let rows = sqlx::query_as!(AuditEntry, "SELECT entry_id, actor_id, league_id, action, entity_type, entity_id, payload::text AS \"payload!\", prev_hash, entry_hash, created_at FROM fantatt.audit_log WHERE league_id = $1 AND entry_id < COALESCE($2::bigint, 9223372036854775807) ORDER BY entry_id DESC LIMIT $3", league_id, query.before, query.limit)
        .fetch_all(pool)
        .await?;
    let full = rows.len() as i64 >= query.limit;
    let next_cursor = match full {
        true => rows.last().map(|row| row.entry_id),
        false => None,
    };
    Ok(AuditPage {
        items: rows,
        next_cursor,
    })
}

/// Re-reads the whole chain and re-hashes every entry, so a database whose
/// rows were rewritten by any other means fails to verify.
pub async fn verify_chain(pool: &PgPool) -> Result<ChainReport, LeagueError> {
    let rows: Vec<AuditEntry> = sqlx::query_as!(
        AuditEntry,
        "SELECT entry_id, actor_id, league_id, action, entity_type, entity_id, payload::text AS \"payload!\", prev_hash, entry_hash, created_at FROM fantatt.audit_log ORDER BY entry_id"
    )
    .fetch_all(pool)
    .await?;
    let entries = rows.len();
    let broken = find_break(&rows);
    Ok(ChainReport { entries, broken })
}

/// The first entry that does not chain onto its predecessor.
fn find_break(rows: &[AuditEntry]) -> Option<ChainBreak> {
    let mut previous = "GENESIS".to_owned();
    for row in rows {
        if row.prev_hash != previous {
            return Some(ChainBreak {
                entry_id: row.entry_id,
                reason: ChainBreakReason::PreviousHash,
            });
        }
        if row.entry_hash != row.chained_hash(&previous) {
            return Some(ChainBreak {
                entry_id: row.entry_id,
                reason: ChainBreakReason::EntryHash,
            });
        }
        previous = row.entry_hash.clone();
    }
    None
}

/// The lowercase hexadecimal form of one byte slice.
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        write!(text, "{byte:02x}").expect("write to a string");
    }
    text
}
