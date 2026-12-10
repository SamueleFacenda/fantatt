//! CSRF double-submit: a token bound to the session id by HMAC-SHA256 with the
//! configured secret (docs/10-security.md §2).

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::error::{Problem, ProblemType};
use crate::state::AppState;

pub async fn enforce_csrf(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let Some(session) = request
        .extensions()
        .get::<tower_sessions::Session>()
        .cloned()
    else {
        return Problem::from_type(ProblemType::Internal).into_response();
    };
    let supplied = supplied_tag(&request, &state.settings().csrf.header);
    match expected_tag(&session, state.csrf_key()) {
        Some(expected) if tags_match(supplied.as_deref(), &expected) => next.run(request).await,
        Some(_) => Problem::from_type(ProblemType::CsrfTokenMismatch).into_response(),
        None => Problem::from_type(ProblemType::CsrfTokenMissing).into_response(),
    }
}

fn supplied_token(request: &Request, header_name: &str) -> Option<String> {
    let value = request
        .headers()
        .get(header_name)
        .and_then(|value| value.to_str().ok())?;
    Some(value.to_owned())
}

/// The supplied token as its raw bytes; a token that is not hexadecimal never
/// matches.
fn supplied_tag(request: &Request, header_name: &str) -> Option<Vec<u8>> {
    let value = supplied_token(request, header_name)?;
    super::security_headers::decode_hex(&value)
}

/// why: the token recomputes per request instead of being stored in the
/// session, so every session rotation invalidates outstanding tokens without
/// any cleanup.
pub fn expected_token(session: &tower_sessions::Session, key: &[u8]) -> Option<String> {
    expected_tag(session, key).map(|tag| super::security_headers::hex(&tag))
}

/// The HMAC-SHA256 tag bound to the session id.
fn expected_tag(session: &tower_sessions::Session, key: &[u8]) -> Option<[u8; 32]> {
    let id = session.id()?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key).ok()?;
    mac.update(id.to_string().as_bytes());
    let mut tag = [0u8; 32];
    tag.copy_from_slice(&mac.finalize().into_bytes());
    Some(tag)
}

/// why: the fold compares every byte before it answers, so the time a refusal
/// takes does not reveal where a wrong token differs.
fn tags_match(supplied: Option<&[u8]>, expected: &[u8]) -> bool {
    let Some(supplied) = supplied else {
        return false;
    };
    supplied.len() == expected.len()
        && supplied
            .iter()
            .zip(expected)
            .fold(0u8, |accumulator, (left, right)| {
                accumulator | (left ^ right)
            })
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::middleware::security_headers;
    use axum::http::HeaderValue;

    fn request(header_name: &str, token: &str) -> Request {
        let mut request = Request::builder()
            .uri("https://fantatt.example.org/auth/session")
            .body(axum::body::Body::empty())
            .expect("build");
        let name = axum::http::HeaderName::try_from(header_name.to_owned())
            .expect("a test name is a valid header name");
        let value = HeaderValue::from_str(token).expect("a token is a header value");
        request.headers_mut().insert(name, value);
        request
    }

    #[test]
    fn a_supplied_token_is_read_from_the_configured_header() {
        let request = request("x-csrf-token", "abc123");
        assert_eq!(
            supplied_token(&request, "x-csrf-token").as_deref(),
            Some("abc123")
        );
    }

    #[test]
    fn an_absent_header_yields_no_token() {
        let request = request("x-other", "abc123");
        assert!(supplied_token(&request, "x-csrf-token").is_none());
    }

    #[test]
    fn a_token_decodes_from_the_configured_header() {
        let request = request(
            "x-csrf-token",
            &security_headers::hex(&[0xde, 0xad, 0xbe, 0xef]),
        );
        assert_eq!(
            supplied_tag(&request, "x-csrf-token").as_deref(),
            Some(&[0xde, 0xad, 0xbe, 0xef][..])
        );
    }

    fn tag_of(bytes: &[u8]) -> Vec<u8> {
        security_headers::decode_hex(&security_headers::hex(bytes)).expect("a tag decodes")
    }

    #[test]
    fn a_matching_tag_is_accepted() {
        let expected = [0x11u8; 32];
        assert!(tags_match(Some(&tag_of(&expected)), &expected));
    }

    #[test]
    fn a_tag_that_differs_in_one_byte_is_refused() {
        let mut wrong = [0x11u8; 32];
        wrong[31] ^= 0x01;
        let expected = [0x11u8; 32];
        assert!(!tags_match(Some(&tag_of(&wrong)), &expected));
    }

    #[test]
    fn a_tag_of_the_wrong_length_is_refused() {
        assert!(!tags_match(Some(&tag_of(&[0xab, 0xcd])), &[0u8; 32]));
    }

    #[test]
    fn an_absent_tag_is_refused() {
        assert!(!tags_match(None, &[0u8; 32]));
    }

    #[test]
    fn a_token_that_is_not_hexadecimal_yields_no_tag() {
        let request = request("x-csrf-token", "not-a-token");
        assert!(supplied_tag(&request, "x-csrf-token").is_none());
    }
}
