//! Ledger and job identifiers: canonical ULIDs from the OS random source.
//! why: the schema asserts the ULID shape on every ingest id column and the
//! workspace carries no ULID crate, so the Crockford encoding lives here.

use rand::RngCore;
use sha2::{Digest, Sha256};

/// Crockford base32 without the ambiguous I, L, O, and U letters.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Length of a canonical ULID body.
const LENGTH: usize = 26;

/// Bits one Crockford character carries.
const SYMBOL_BITS: u32 = 5;

/// A fresh canonical ULID: 128 random bits in 26 Crockford characters.
pub fn ulid() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    crockford(u128::from_be_bytes(bytes))
}

/// A fresh identifier under one of the schema's prefixes, the shape every
/// prefixed column asserts.
pub fn prefixed_id(prefix: &str) -> String {
    format!("{prefix}_{}", ulid())
}

/// A stable prefixed id for one known entity: the same prefix and material
/// always address the same row, so a re-run over the same source upserts one
/// row instead of forking its history. why: a fresh ULID cannot be re-derived,
/// so an idempotent seed would need a lookup before every write.
pub fn deterministic_id(prefix: &str, material: &[&str]) -> String {
    format!("{prefix}_{}", deterministic_ulid(material))
}

/// The bare 26-character ULID body the schema asserts, derived from material
/// that names one entity.
pub fn deterministic_ulid(material: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in material {
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    let digest = hasher.finalize();
    let mut value = [0u8; 16];
    value.copy_from_slice(&digest[..16]);
    crockford(u128::from_be_bytes(value))
}

/// The 26 Crockford characters of 128 bits, the ULID body the schema asserts.
fn crockford(value: u128) -> String {
    let mut body = String::with_capacity(LENGTH);
    for index in 0..LENGTH {
        let shift = (LENGTH as u32 - 1 - index as u32) * SYMBOL_BITS;
        let symbol = ((value >> shift) as usize) & 0x1F;
        body.push(ALPHABET[symbol] as char);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_material_addresses_the_same_id() {
        assert_eq!(
            deterministic_id("cmp", &["fitet", "CAM=1"]),
            deterministic_id("cmp", &["fitet", "CAM=1"])
        );
    }

    #[test]
    fn one_changed_part_addresses_a_new_id() {
        assert_ne!(
            deterministic_id("md", &["cmp_1", "3"]),
            deterministic_id("md", &["cmp_1", "4"])
        );
    }

    #[test]
    fn a_concatenation_cannot_forge_the_same_material() {
        assert_ne!(
            deterministic_id("tie", &["md_1", "1", "2"]),
            deterministic_id("tie", &["md_1", "12"])
        );
    }

    #[test]
    fn a_deterministic_id_is_a_prefixed_ulid() {
        let id = deterministic_id("plr", &["fitet:737436"]);
        assert!(id.starts_with("plr_"), "{id}");
        assert_eq!(id.len(), 4 + LENGTH);
        assert!(
            id[4..].chars().all(|c| ALPHABET.contains(&(c as u8))),
            "{id}"
        );
    }

    #[test]
    fn a_ulid_is_26_crockford_characters() {
        let id = ulid();
        assert_eq!(id.len(), LENGTH);
        assert!(
            id.chars().all(|c| ALPHABET.contains(&(c as u8))),
            "{id} carries a non-Crockford character"
        );
    }

    #[test]
    fn two_ulids_do_not_collide() {
        assert_ne!(ulid(), ulid());
    }
}
