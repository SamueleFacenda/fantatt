//! Rate limits: the auth budget exhausts per key and answers 429 with a
//! problem body and a Retry-After header, and an anonymous caller spends the
//! general budget of its own address.

mod common;

use common::{header, spawn_shell};

#[tokio::test]
async fn the_auth_budget_exhausts_after_ten_requests_per_key() {
    let shell = spawn_shell().await;
    let client = reqwest::Client::new();
    exhaust(&client, &shell.base_url).await;
    assert_limited(&client, &shell.base_url).await;
}

#[tokio::test]
async fn an_anonymous_csp_report_spends_the_budget_of_its_address() {
    let shell = spawn_shell().await;
    let client = reqwest::Client::new();
    for _ in 0..300 {
        let response = client
            .post(format!("{}/api/v1/csp-report", shell.base_url))
            .json(&report())
            .send()
            .await
            .expect("post");
        assert_eq!(response.status(), 204);
    }
    let limited = client
        .post(format!("{}/api/v1/csp-report", shell.base_url))
        .json(&report())
        .send()
        .await
        .expect("post");
    assert_eq!(limited.status(), 429);
    assert!(!header(&limited, "retry-after").is_empty());
}

fn report() -> serde_json::Value {
    serde_json::json!({ "csp-report": { "blocked-uri": "https://evil.example.org/", "effective-directive": "script-src" } })
}

async fn exhaust(client: &reqwest::Client, base_url: &str) {
    for attempt in 0..10 {
        let response = client
            .get(format!("{base_url}/auth/csrf"))
            .send()
            .await
            .expect("get");
        assert_eq!(response.status(), 200, "attempt {attempt} must pass");
    }
}

async fn assert_limited(client: &reqwest::Client, base_url: &str) {
    let limited = client
        .get(format!("{base_url}/auth/csrf"))
        .send()
        .await
        .expect("get");
    assert_eq!(limited.status(), 429);
    assert!(header(&limited, "content-type").starts_with("application/problem+json"));
    let retry_after: u64 = header(&limited, "retry-after")
        .parse()
        .expect("retry after is seconds");
    assert!((1..=60).contains(&retry_after));
}
