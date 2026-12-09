//! The twelve-hour absolute session cap (docs/10-security.md §1.4).
//!
//! tower-sessions has no absolute-expiry variant, so the creation time rides
//! inside the session data and every request with a live session past the cap
//! is destroyed. The thirty-day sliding window is the layer's
//! `OnInactivity` expiry with `always_save`.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use time::OffsetDateTime;

use crate::error::{Problem, ProblemType};
use crate::state::AppState;

pub const SESSION_STARTED_AT_KEY: &str = "started_at";

pub async fn enforce_absolute_lifetime(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let Some(session) = live_session(&request) else {
        return next.run(request).await;
    };
    let started_at: Option<i64> = session.get(SESSION_STARTED_AT_KEY).await.unwrap_or(None);
    let cap = i64::from(state.settings().session.absolute_seconds);
    if started_at.is_some_and(|started| expired(started, unix_now(), cap)) {
        session.flush().await.ok();
        return Problem::from_type(ProblemType::SessionExpired).into_response();
    }
    if started_at.is_none() {
        session
            .insert(SESSION_STARTED_AT_KEY, unix_now())
            .await
            .ok();
    }
    next.run(request).await
}

/// Whether a session that started at the given second outlived the cap.
pub fn expired(started_at: i64, now: i64, absolute_cap: i64) -> bool {
    now.saturating_sub(started_at) > absolute_cap
}

/// why: a session without an id belongs to a first-time visitor; acting on it
/// would mint a server-side session for every anonymous request.
pub(crate) fn live_session(request: &Request) -> Option<tower_sessions::Session> {
    let session = request
        .extensions()
        .get::<tower_sessions::Session>()
        .cloned()?;
    session.id().is_some().then_some(session)
}

pub fn unix_now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: i64 = 12 * 3_600;

    #[test]
    fn a_session_inside_the_cap_stays_alive() {
        let started = 1_700_000_000;
        assert!(!expired(started, started + CAP - 1, CAP));
        assert!(!expired(started, started + CAP, CAP));
    }

    #[test]
    fn a_session_past_the_cap_is_expired() {
        let started = 1_700_000_000;
        assert!(expired(started, started + CAP + 1, CAP));
    }

    #[test]
    fn a_start_time_from_the_future_does_not_expire_a_session() {
        assert!(!expired(1_700_000_000, 1_699_999_000, CAP));
    }
}
