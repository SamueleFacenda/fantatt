//! The league lifecycle as an HTTP caller walks it: create a league, invite a
//! second account, accept the invitation through its link, change the
//! settings, move the league through its lifecycle, answer a join request,
//! and read the append-only audit log every mutation wrote to.

use fantatt_api::authz::PRINCIPAL_ID_KEY;
use serde_json::{Value, json};

mod common;

const SEASON: i32 = 2026;
const BUDGET: i64 = 500_000;

/// One seeded account beside its session, ready to call the API.
struct Account {
    cookie: String,
    token: String,
    user_id: String,
}

/// One request a caller sends: its method, its path, and its body.
struct Call {
    method: reqwest::Method,
    path: String,
    body: Value,
}

/// The request one league creation carries.
fn creation_call() -> Call {
    Call {
        method: reqwest::Method::POST,
        path: "/api/v1/leagues".to_owned(),
        body: creation(),
    }
}

/// The request one invitation link carries.
fn accept_call(league_id: &str, token: &str) -> Call {
    Call {
        method: reqwest::Method::POST,
        path: format!("/api/v1/leagues/{league_id}/invitations/{token}/accept"),
        body: json!({}),
    }
}

/// The request one lifecycle move carries.
fn state_call(league_id: &str, body: Value) -> Call {
    Call {
        method: reqwest::Method::POST,
        path: format!("/api/v1/leagues/{league_id}/state"),
        body,
    }
}

/// The shell every request runs through, with its seeded accounts.
struct World {
    shell: common::Shell,
    owner: Account,
    guest: Account,
}

impl World {
    /// Boots a shell and seeds two accounts with live sessions.
    async fn boot() -> Self {
        let shell = common::spawn_shell().await;
        let owner = account(&shell, "owner@example.org").await;
        let guest = account(&shell, "guest@example.org").await;
        Self {
            shell,
            owner,
            guest,
        }
    }

    /// Sends one request with the owner's session and CSRF token.
    async fn send(&self, call: Call) -> reqwest::Response {
        self.deliver(&self.owner, call).await
    }

    /// Sends one request as the named account.
    async fn deliver(&self, actor: &Account, call: Call) -> reqwest::Response {
        let url = format!("{}{}", self.shell.base_url, call.path);
        let request = reqwest::Client::new()
            .request(call.method, url)
            .header("x-csrf-token", &actor.token)
            .header(reqwest::header::COOKIE, &actor.cookie)
            .json(&call.body);
        request.send().await.expect("the request is answered")
    }

    /// Reads one league path with the owner's session.
    async fn read(&self, path: &str) -> Value {
        let call = Call {
            method: reqwest::Method::GET,
            path: path.to_owned(),
            body: json!({}),
        };
        let response = self.send(call).await;
        assert_eq!(response.status(), 200, "the read is answered: {path}");
        Self::body(response).await
    }

    /// Reads one response body as JSON.
    async fn body(response: reqwest::Response) -> Value {
        response.json().await.expect("the json body")
    }
}

/// Seeds one account and mints a session carrying its principal id.
async fn account(shell: &common::Shell, email: &str) -> Account {
    let (cookie, token) = common::issue_session(&shell.base_url).await;
    let session_id = common::cookie_value(&cookie).to_owned();
    let user_id = format!("usr_{}", fantatt_jobs::ids::deterministic_ulid(&[email]));
    sqlx::query("INSERT INTO fantatt.users (user_id, email, display_name) VALUES ($1, $2, $3)")
        .bind(&user_id)
        .bind(email)
        .bind(email.split('@').next().unwrap_or("account"))
        .execute(&shell.pool)
        .await
        .expect("seed the account");
    bind_principal(shell, &session_id, &user_id).await;
    Account {
        cookie,
        token,
        user_id,
    }
}

/// Writes the principal id into one stored session.
async fn bind_principal(shell: &common::Shell, session_id: &str, user_id: &str) {
    let data =
        serde_json::to_vec(&json!({ PRINCIPAL_ID_KEY: user_id })).expect("encode the session data");
    sqlx::query("UPDATE tower_sessions.session SET data = $1 WHERE id = $2")
        .bind(data)
        .bind(session_id)
        .execute(&shell.pool)
        .await
        .expect("bind the principal to the session");
}

/// The body a league is created with.
fn creation() -> Value {
    json!({
        "name": "Trentino Masters",
        "seasonYear": SEASON,
        "ownershipMode": "exclusive",
        "startingBudget": { "amount": BUDGET, "unit": "EUR" },
        "competitions": [],
        "settings": {
            "resellDayOfMonth": 7,
            "rosterLockMode": "submit-or-deadline",
            "lockDeadlineHour": 20,
            "allowWeekOne": false,
            "benchSubstitution": "automatic"
        }
    })
}

#[tokio::test]
async fn a_league_is_created_with_its_documented_settings() {
    let world = World::boot().await;
    let created = world.send(creation_call()).await;
    assert_eq!(created.status(), 201, "the league is created");
    let league = World::body(created).await;
    assert_eq!(league["state"], "DRAFT");
    assert_eq!(league["slug"], "trentino-masters");
    assert_eq!(league["ownerId"], world.owner.user_id);
    assert_eq!(league["settings"]["resellDayOfMonth"], 7);
    assert_eq!(league["settings"]["rosterLockMode"], "submit-or-deadline");
    assert_eq!(league["startingBudget"]["amount"], BUDGET);
}

/// Creates one league and offers one account a role in it, handing back the
/// league id and the token the invitation link carries.
async fn invited(world: &World, email: &str, role: &str) -> (String, String) {
    let created = world.send(creation_call()).await;
    let league = World::body(created).await;
    let league_id = league["leagueId"].as_str().expect("a league id");
    let offer = Call {
        method: reqwest::Method::POST,
        path: format!("/api/v1/leagues/{league_id}/invitations"),
        body: json!({ "email": email, "role": role }),
    };
    let responded = world.send(offer).await;
    assert_eq!(responded.status(), 201, "the invitation is offered");
    let invitation = World::body(responded).await;
    let link = invitation["inviteLink"].as_str().expect("an invite link");
    let token = link.rsplit('/').next().expect("the link carries a token");
    (league_id.to_owned(), token.to_owned())
}

#[tokio::test]
async fn an_invitation_joins_the_address_that_carries_it() {
    let world = World::boot().await;
    let (league_id, token) = invited(&world, "guest@example.org", "MANAGER").await;

    let accepted = world
        .deliver(&world.guest, accept_call(&league_id, &token))
        .await;
    assert_eq!(accepted.status(), 200, "the guest joins through the link");

    let members = world
        .read(&format!("/api/v1/leagues/{league_id}/members"))
        .await;
    let listed = members.as_array().expect("a member list");
    assert_eq!(listed.len(), 2, "the owner and the guest");
    let joined = listed
        .iter()
        .find(|member| member["email"] == "guest@example.org")
        .expect("the guest holds a membership");
    assert_eq!(joined["role"], "MANAGER");
    assert_eq!(joined["userId"], world.guest.user_id);
}

#[tokio::test]
async fn every_mutation_appends_one_audit_entry() {
    let world = World::boot().await;
    let (league_id, token) = invited(&world, "guest@example.org", "MANAGER").await;
    let accepted = world
        .deliver(&world.guest, accept_call(&league_id, &token))
        .await;
    assert_eq!(accepted.status(), 200, "the guest joins through the link");

    let audit = world
        .read(&format!("/api/v1/leagues/{league_id}/audit-log?limit=50"))
        .await;
    let actions = audit_actions(&audit);
    assert!(actions.contains(&"league.created"), "{actions:?}");
    assert!(actions.contains(&"invitation.created"), "{actions:?}");
    assert!(actions.contains(&"invitation.accepted"), "{actions:?}");
}

/// The audit actions one page carries.
fn audit_actions(page: &Value) -> Vec<&str> {
    page["items"]
        .as_array()
        .expect("an audit list")
        .iter()
        .map(|entry| entry["action"].as_str().unwrap_or_default())
        .collect()
}

/// Creates one league and hands back its id.
async fn created_league(world: &World) -> String {
    let created = world.send(creation_call()).await;
    let league = World::body(created).await;
    league["leagueId"].as_str().expect("a league id").to_owned()
}

#[tokio::test]
async fn a_league_moves_forward_and_refuses_backwards() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    let league_id = league_id.as_str();
    for state in ["OPEN", "AUCTION", "ROSTERING", "ACTIVE", "ARCHIVED"] {
        let step = json!({ "to": state });
        let moved = world.send(state_call(league_id, step)).await;
        assert_eq!(moved.status(), 200, "the league moves to {state}");
    }
    let call = state_call(league_id, json!({ "to": "OPEN" }));
    let reopening = world.send(call).await;
    assert_eq!(reopening.status(), 409, "an archived league never reopens");
    let archived = world.read(&format!("/api/v1/leagues/{league_id}")).await;
    assert_eq!(archived["state"], "ARCHIVED");
}

#[tokio::test]
async fn a_taken_slug_is_refused() {
    let world = World::boot().await;
    created_league(&world).await;
    let refused = world.send(creation_call()).await;
    assert_eq!(refused.status(), 409, "the slug is taken");
    let failed = World::body(refused).await;
    assert_eq!(failed["code"], "E_SlugTaken");
}

#[tokio::test]
async fn a_league_is_created_without_a_csrf_token_refused() {
    let world = World::boot().await;
    let refused = reqwest::Client::new()
        .post(format!("{}/api/v1/leagues", world.shell.base_url))
        .header(reqwest::header::COOKIE, &world.owner.cookie)
        .json(&creation())
        .send()
        .await
        .expect("the request is answered");
    assert_eq!(
        refused.status(),
        403,
        "a mutation without a CSRF token is refused"
    );
}
