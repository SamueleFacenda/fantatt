//! Every way the discovery read model refuses a request.

use crate::discovery::pagination::PaginationError;

/// One refused read or write.
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// The page request is the caller's own doing: a bad limit or cursor.
    #[error("the page request is invalid: {0}")]
    Pagination(#[from] PaginationError),
    /// A stated filter value is outside the set the read tables carry.
    #[error("the {column} filter is not a value this API serves")]
    InvalidFilter { column: String },
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}
