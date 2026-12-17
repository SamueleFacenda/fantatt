//! The league lifecycle as an HTTP caller walks it: create a league, invite a
//! second account, accept the invitation through its link, change the
//! settings, move the league through its lifecycle, answer a join request,
//! and read the append-only audit log every mutation wrote to.

use fantatt_api::authz::PRINCIPAL_ID_KEY;
use serde_json::{Value, json};

mod common;

const SEASON: i32 = 2026;
const BUDGET: i64 = 500_000;

/// One request a caller sends: its method, its path, and its body.
struct Call {
    method: reqwest::Method,
    path: String,
    body: Value,
}

impl Call {
    /// One GET against a league path.
    fn read(path: &str) -> Self {
        Self {
            method: reqwest::Method::GET,
            path: path.to_owned(),
            body: json!({}),
        }
    }

    /// One write with a JSON body.
    fn write(method: reqwest::Method, path: String, body: Value) -> Self {
        Self { method, path, body }
    }
}

/// One seeded account beside its session, ready to call the API.
struct Account {
    cookie: String,
    token: String,
    user_id: String,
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

    /// Sends one request with the owner's session.
    async fn send(&self, call: Call) -> reqwest::Response {
        self.deliver(&self.owner, call).await
    }

    /// Sends one request as the named account.
    async fn deliver(&self, actor: &Account, call: Call) -> reqwest::Response {
        let url = format!("{}{}", self.shell.base_url, call.path);
        reqwest::Client::new()
            .request(call.method, url)
            .header("x-csrf-token", &actor.token)
            .header(reqwest::header::COOKIE, &actor.cookie)
            .json(&call.body)
            .send()
            .await
            .expect("the request is answered")
    }

    /// Reads one response body as JSON.
    async fn body(response: reqwest::Response) -> Value {
        response.json().await.expect("the json body")
    }

    /// Sends one request as the owner and reads its body.
    async fn sent(&self, call: Call) -> (reqwest::StatusCode, Value) {
        let response = self.send(call).await;
        let status = response.status();
        (status, Self::body(response).await)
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

/// The request one league creation carries.
fn creation_call() -> Call {
    Call::write(
        reqwest::Method::POST,
        "/api/v1/leagues".to_owned(),
        creation(),
    )
}

/// The request one lifecycle move carries.
fn state_call(league_id: &str, body: Value) -> Call {
    Call::write(
        reqwest::Method::POST,
        format!("/api/v1/leagues/{league_id}/state"),
        body,
    )
}

/// The request one league deletion carries.
fn delete_call(league_id: &str) -> Call {
    Call::write(
        reqwest::Method::DELETE,
        format!("/api/v1/leagues/{league_id}"),
        json!({}),
    )
}

/// The request one league rewrite carries.
fn rewrite_call(league_id: &str, settings: Value) -> Call {
    let body = json!({
        "name": "Trentino Masters",
        "slug": "trentino-masters",
        "seasonYear": SEASON,
        "competitions": [],
        "settings": settings
    });
    Call::write(
        reqwest::Method::PATCH,
        format!("/api/v1/leagues/{league_id}"),
        body,
    )
}

/// The documented settings with one value replaced.
fn settings_with(resell_day: u8) -> Value {
    json!({
        "resellDayOfMonth": resell_day,
        "rosterLockMode": "submit-or-deadline",
        "lockDeadlineHour": 20,
        "allowWeekOne": false,
        "benchSubstitution": "automatic"
    })
}

/// The request one invitation offer carries.
fn offer_call(league_id: &str, email: &str, role: &str) -> Call {
    Call::write(
        reqwest::Method::POST,
        format!("/api/v1/leagues/{league_id}/invitations"),
        json!({ "email": email, "role": role }),
    )
}

/// The request one invitation link carries.
fn accept_call(league_id: &str, token: &str) -> Call {
    Call::write(
        reqwest::Method::POST,
        format!("/api/v1/leagues/{league_id}/invitations/{token}/accept"),
        json!({}),
    )
}

/// The request one membership write carries.
fn member_call(league_id: &str, user_id: &str, method: reqwest::Method) -> Call {
    Call::write(
        method,
        format!("/api/v1/leagues/{league_id}/members/{user_id}"),
        json!({}),
    )
}

/// The request one join request carries.
fn ask_call(league_id: &str, role: &str) -> Call {
    Call::write(
        reqwest::Method::POST,
        format!("/api/v1/leagues/{league_id}/join-requests"),
        json!({ "requestedRole": role, "message": "count me in" }),
    )
}

/// The request one organizer answer carries.
fn answer_call(league_id: &str, request_id: &str, approved: bool) -> Call {
    Call::write(
        reqwest::Method::POST,
        format!("/api/v1/leagues/{league_id}/join-requests/{request_id}"),
        json!({ "approved": approved }),
    )
}

/// Creates one league and hands back its id.
async fn created_league(world: &World) -> String {
    let (_, league) = world.sent(creation_call()).await;
    league["leagueId"].as_str().expect("a league id").to_owned()
}

/// Offers one account a role and hands back the league id and its token.
async fn invited(world: &World, email: &str, role: &str) -> (String, String) {
    let league_id = created_league(world).await;
    let (status, invitation) = world.sent(offer_call(&league_id, email, role)).await;
    assert_eq!(status, 201, "the invitation is offered");
    let link = invitation["inviteLink"].as_str().expect("an invite link");
    let token = link.rsplit('/').next().expect("the link carries a token");
    (league_id, token.to_owned())
}

/// One world whose guest already joined the league through its invitation.
async fn world_with_member() -> (World, String) {
    let world = World::boot().await;
    let (league_id, token) = invited(&world, "guest@example.org", "MANAGER").await;
    let accepted = world
        .deliver(&world.guest, accept_call(&league_id, &token))
        .await;
    assert_eq!(accepted.status(), 200, "the guest joins through the link");
    (world, league_id)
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

#[tokio::test]
async fn a_league_is_created_with_its_documented_settings() {
    let world = World::boot().await;
    let (status, league) = world.sent(creation_call()).await;
    assert_eq!(status, 201, "the league is created");
    assert_eq!(league["state"], "DRAFT");
    assert_eq!(league["slug"], "trentino-masters");
    assert_eq!(league["ownerId"], world.owner.user_id);
    assert_eq!(league["settings"]["resellDayOfMonth"], 7);
    assert_eq!(league["startingBudget"]["amount"], BUDGET);
}

#[tokio::test]
async fn a_taken_slug_is_refused() {
    let world = World::boot().await;
    created_league(&world).await;
    let (status, failed) = world.sent(creation_call()).await;
    assert_eq!(status, 409, "the slug is taken");
    assert_eq!(failed["code"], "E_SlugTaken");
}

#[tokio::test]
async fn a_mutation_without_a_csrf_token_is_refused() {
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

#[tokio::test]
async fn an_invitation_joins_the_address_that_carries_it() {
    let world = World::boot().await;
    let (league_id, token) = invited(&world, "guest@example.org", "MANAGER").await;
    let accepted = world
        .deliver(&world.guest, accept_call(&league_id, &token))
        .await;
    assert_eq!(accepted.status(), 200, "the guest joins through the link");
    let (_, members) = world
        .sent(Call::read(&format!("/api/v1/leagues/{league_id}/members")))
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
async fn an_invitation_accepts_no_other_address() {
    let world = World::boot().await;
    let (league_id, token) = invited(&world, "other@example.org", "MEMBER").await;
    let wrong = world
        .deliver(&world.guest, accept_call(&league_id, &token))
        .await;
    assert_eq!(wrong.status(), 409, "the link carries another address");
}

#[tokio::test]
async fn a_revoked_invitation_accepts_nothing() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    let (_, invitation) = world
        .sent(offer_call(&league_id, "guest@example.org", "MANAGER"))
        .await;
    let link = invitation["inviteLink"].as_str().expect("an invite link");
    let token = link.rsplit('/').next().expect("the link carries a token");
    let invitation_id = invitation["invitationId"].as_str().expect("an id");
    let close = Call::write(
        reqwest::Method::POST,
        format!("/api/v1/leagues/{league_id}/invitations/{invitation_id}/revoke"),
        json!({}),
    );
    assert_eq!(world.send(close).await.status(), 204, "it is revoked");
    let accepted = world
        .deliver(&world.guest, accept_call(&league_id, token))
        .await;
    assert_eq!(accepted.status(), 409, "a revoked link answers nothing");
}

#[tokio::test]
async fn a_league_moves_forward_and_refuses_backwards() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    for state in ["OPEN", "AUCTION", "ROSTERING", "ACTIVE", "ARCHIVED"] {
        let (status, _) = world
            .sent(state_call(&league_id, json!({ "to": state })))
            .await;
        assert_eq!(status, 200, "the league moves to {state}");
    }
    let (status, _) = world
        .sent(state_call(&league_id, json!({ "to": "OPEN" })))
        .await;
    assert_eq!(status, 409, "an archived league never reopens");
    let (_, archived) = world
        .sent(Call::read(&format!("/api/v1/leagues/{league_id}")))
        .await;
    assert_eq!(archived["state"], "ARCHIVED");
}

#[tokio::test]
async fn a_draft_league_is_deleted() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    assert_eq!(
        world.send(delete_call(&league_id)).await.status(),
        204,
        "a draft league is deleted"
    );
}

#[tokio::test]
async fn a_running_league_is_archived_and_never_deleted() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    assert_eq!(
        world
            .send(state_call(&league_id, json!({ "to": "OPEN" })))
            .await
            .status(),
        200,
        "the league opens"
    );
    assert_eq!(
        world.send(delete_call(&league_id)).await.status(),
        409,
        "a running league is archived instead"
    );
}

#[tokio::test]
async fn settings_are_rewritten() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    let (status, league) = world
        .sent(rewrite_call(&league_id, settings_with(21)))
        .await;
    assert_eq!(status, 200, "the league is rewritten");
    assert_eq!(league["settings"]["resellDayOfMonth"], 21);
}

#[tokio::test]
async fn a_resell_day_outside_the_month_is_refused() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    let (status, _) = world
        .sent(rewrite_call(&league_id, settings_with(31)))
        .await;
    assert_eq!(status, 422, "day 31 leaves the month");
    let (_, unchanged) = world
        .sent(Call::read(&format!("/api/v1/leagues/{league_id}")))
        .await;
    assert_eq!(unchanged["settings"]["resellDayOfMonth"], 7);
}

#[tokio::test]
async fn a_member_role_is_assigned() {
    let (world, league_id) = world_with_member().await;
    let assign = member_call(&league_id, &world.guest.user_id, reqwest::Method::PUT);
    let assign = Call::write(
        assign.method,
        assign.path,
        json!({ "role": "COLLABORATOR" }),
    );
    let (status, member) = world.sent(assign).await;
    assert_eq!(status, 200, "the role is assigned");
    assert_eq!(member["role"], "COLLABORATOR");
}

#[tokio::test]
async fn a_member_leaves_and_the_row_stays() {
    let (world, league_id) = world_with_member().await;
    let remove = member_call(&league_id, &world.guest.user_id, reqwest::Method::DELETE);
    assert_eq!(world.send(remove).await.status(), 204, "the member leaves");
    let (_, members) = world
        .sent(Call::read(&format!("/api/v1/leagues/{league_id}/members")))
        .await;
    let listed = members.as_array().expect("a member list");
    assert_eq!(listed.len(), 2, "the row stays, marked REMOVED");
    let gone = listed
        .iter()
        .find(|member| member["userId"] == world.guest.user_id)
        .expect("the removed row stays");
    assert_eq!(gone["state"], "REMOVED");
}

#[tokio::test]
async fn the_owner_is_never_demoted_or_removed() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    let owner = world.owner.user_id.clone();
    let demote = member_call(&league_id, &owner, reqwest::Method::PUT);
    let demote = Call::write(demote.method, demote.path, json!({ "role": "MANAGER" }));
    assert_eq!(
        world.send(demote).await.status(),
        422,
        "the owner keeps their role"
    );
    let remove = member_call(&league_id, &owner, reqwest::Method::DELETE);
    assert_eq!(world.send(remove).await.status(), 422, "the owner stays");
}

/// One open league the guest already asked to join.
async fn world_with_request() -> (World, String, String) {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    let opened = state_call(&league_id, json!({ "to": "OPEN" }));
    assert_eq!(world.send(opened).await.status(), 200, "the league opens");
    let asked = world
        .deliver(&world.guest, ask_call(&league_id, "MANAGER"))
        .await;
    assert_eq!(asked.status(), 201, "the request is recorded");
    let request = World::body(asked).await;
    let request_id = request["requestId"].as_str().expect("a request id");
    (world, league_id, request_id.to_owned())
}

#[tokio::test]
async fn a_join_request_is_answered_and_a_second_answer_refused() {
    let (world, league_id, request_id) = world_with_request().await;
    let (status, decided) = world.sent(answer_call(&league_id, &request_id, true)).await;
    assert_eq!(status, 200, "the request is approved");
    assert_eq!(decided["state"], "APPROVED");
    let twice = answer_call(&league_id, &request_id, true);
    assert_eq!(
        world.send(twice).await.status(),
        409,
        "an answered request is final"
    );
    let (_, members) = world
        .sent(Call::read(&format!("/api/v1/leagues/{league_id}/members")))
        .await;
    let listed = members.as_array().expect("a member list");
    let joined = listed
        .iter()
        .find(|member| member["userId"] == world.guest.user_id)
        .expect("the guest holds a membership");
    assert_eq!(joined["role"], "MANAGER");
    assert_eq!(joined["state"], "ACTIVE");
}

#[tokio::test]
async fn a_draft_league_takes_no_join_requests() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    let asked = world
        .deliver(&world.guest, ask_call(&league_id, "MANAGER"))
        .await;
    assert_eq!(asked.status(), 409, "the league is still in draft");
}

#[tokio::test]
async fn every_mutation_appends_one_audit_entry() {
    let world = World::boot().await;
    let (league_id, token) = invited(&world, "guest@example.org", "MANAGER").await;
    let accepted = world
        .deliver(&world.guest, accept_call(&league_id, &token))
        .await;
    assert_eq!(accepted.status(), 200, "the guest joins through the link");
    let (_, audit) = world
        .sent(Call::read(&format!(
            "/api/v1/leagues/{league_id}/audit-log?limit=50"
        )))
        .await;
    let actions = audit_actions(&audit);
    assert!(actions.contains(&"league.created"), "{actions:?}");
    assert!(actions.contains(&"invitation.created"), "{actions:?}");
    assert!(actions.contains(&"invitation.accepted"), "{actions:?}");
}

/// Rewrites one audit entry with the append-only guard lifted, the way a
/// database operator with elevated rights would.
async fn tamper_with_the_log(pool: &sqlx::PgPool) {
    for statement in [
        "ALTER TABLE fantatt.audit_log DISABLE TRIGGER audit_log_append_only",
        "UPDATE fantatt.audit_log SET action = 'tampered' WHERE entry_id = 1",
        "ALTER TABLE fantatt.audit_log ENABLE TRIGGER audit_log_append_only",
    ] {
        sqlx::query(statement)
            .execute(pool)
            .await
            .expect("the statement runs");
    }
}

#[tokio::test]
async fn the_audit_chain_verifies_and_a_tampered_row_breaks_it() {
    let world = World::boot().await;
    let league_id = created_league(&world).await;
    let (_, audit) = world
        .sent(Call::read(&format!(
            "/api/v1/leagues/{league_id}/audit-log?limit=50"
        )))
        .await;
    let entries = audit["items"].as_array().expect("an audit list");
    let first = &entries[entries.len() - 1];
    assert_eq!(first["prevHash"], "GENESIS");

    let refused = sqlx::query("UPDATE fantatt.audit_log SET action = 'x' WHERE entry_id = 1")
        .execute(&world.shell.pool)
        .await
        .expect_err("the log is append-only");
    assert!(refused.to_string().contains("append-only"), "{refused}");

    tamper_with_the_log(&world.shell.pool).await;
    let store = fantatt_jobs::leagues::LeagueStore::new(world.shell.pool.clone());
    let report = store.verify_audit_chain().await.expect("the chain is read");
    assert_eq!(report.broken.map(|breakage| breakage.entry_id), Some(1));
}
