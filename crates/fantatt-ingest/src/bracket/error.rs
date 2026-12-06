//! Why a tabellone page could not become canonical records. Every variant
//! names the selector, row, or cell at fault, so a portal structure change
//! reports where it happened instead of failing silently
//! (docs/06-data-pipeline.md §5).

/// The failure of one bracket parse.
#[derive(Debug, thiserror::Error)]
pub enum BracketParseError {
    #[error("the {selector} element naming {purpose} is missing from the page")]
    MissingSelector {
        selector: &'static str,
        purpose: &'static str,
    },

    #[error("the {selector} element naming {purpose} carries no usable text")]
    EmptyHeading {
        selector: &'static str,
        purpose: &'static str,
    },

    #[error("row {row} does not read as a day: {text:?}")]
    MalformedDate { row: usize, text: String },

    #[error("the section link at position {position} carries no href")]
    MissingHref { position: usize },

    #[error("girone {girone} row {row} does not read as a set score: {text:?}")]
    MalformedScore {
        girone: u32,
        row: usize,
        text: String,
    },

    #[error("girone {girone} row {row} leaves the {side} player unnamed")]
    EmptyPlayer {
        girone: u32,
        row: usize,
        side: &'static str,
    },

    #[error("girone {girone} row {row} does not read as a classification row: {text:?}")]
    MalformedStanding {
        girone: u32,
        row: usize,
        text: String,
    },

    #[error(
        "table {table} row {row} names an entrant that reads neither as a player nor as a bye: {text:?}"
    )]
    MalformedEntrant {
        table: usize,
        row: usize,
        text: String,
    },

    #[error("table {table} row {row} does not read as a set: {text:?}")]
    MalformedSet {
        table: usize,
        row: usize,
        text: String,
    },

    #[error("the page reports {played} of {total} ties played; the bracket is incomplete")]
    PartialBracket { played: u32, total: u32 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_selector_names_the_selector_and_its_purpose() {
        let error = BracketParseError::MissingSelector {
            selector: "h3",
            purpose: "the gara and its phase",
        };
        let message = error.to_string();
        assert!(message.contains("h3"), "{message}");
        assert!(message.contains("the gara and its phase"), "{message}");
    }

    #[test]
    fn a_malformed_score_names_the_girone_the_row_and_the_text() {
        let error = BracketParseError::MalformedScore {
            girone: 2,
            row: 4,
            text: "undici".to_string(),
        };
        let message = error.to_string();
        assert!(message.contains("girone 2"), "{message}");
        assert!(message.contains("row 4"), "{message}");
        assert!(message.contains("undici"), "{message}");
    }

    #[test]
    fn a_partial_bracket_reports_its_counts() {
        let error = BracketParseError::PartialBracket {
            played: 31,
            total: 46,
        };
        let message = error.to_string();
        assert!(message.contains("31"), "{message}");
        assert!(message.contains("46"), "{message}");
    }
}
