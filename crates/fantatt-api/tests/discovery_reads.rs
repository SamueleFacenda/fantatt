//! Contract tests for the discovery reads (goal G1.12): the endpoints answer
//! the seeded read model with the documented shapes, page with a cursor
//! without loss or duplication, and refuse a request outside the grammar in
//! the problem+json envelope.

use fantatt_jobs::discovery::{
    CompetitionSeed, MatchRow, MatchdayRecord, MatchdaySeed, PlayerSeed, SeedStore,
};
use serde_json::Value;

mod common;

use common::{header, read_json, spawn_shell};

/// The synthetic matchday the seeds share: the Sassari matchday of the corpus.
/// The championship the synthetic referti belong to.
fn competition(name: &str) -> CompetitionSeed {
    CompetitionSeed {
        kind: "CHAMPIONSHIP".to_owned(),
        region: "FITET".to_owned(),
        season_year: 41,
        division_tier: "C1".to_owned(),
        name: name.to_owned(),
        gender_band: "MIXED".to_owned(),
        source_uri: None,
    }
}

fn record(number: i32, name: &str, team_score: Option<(u32, u32)>) -> MatchdayRecord {
    MatchdayRecord {
        competition: competition(name),
        home_team: "TENNISTAVOLO SASSARI".to_owned(),
        away_team: "ASD MURAVERA TT".to_owned(),
        matchday: MatchdaySeed {
            number,
            scheduled_date: time::Date::from_calendar_date(2026, time::Month::September, 26).ok(),
            status: "COMPLETE".to_owned(),
            source_uri: None,
        },
        team_score,
        rows: ties(),
        players: players(),
    }
}

/// The two ties one synthetic referto prints.
fn ties() -> Vec<MatchRow> {
    vec![
        MatchRow {
            ordinal: 1,
            home_players: vec!["Puppo Andrea".to_owned()],
            away_players: vec!["Kozul Deni".to_owned()],
            sets: vec![(5, 11), (11, 9), (11, 7), (9, 11), (11, 8)],
        },
        MatchRow {
            ordinal: 2,
            home_players: vec!["Motta Lodovica".to_owned()],
            away_players: vec!["Rizzo Alessandro".to_owned()],
            sets: vec![(11, 6), (11, 8)],
        },
    ]
}

/// The players the referto names.
fn players() -> Vec<PlayerSeed> {
    vec![
        player("Puppo Andrea", Some("MALE")),
        player("Kozul Deni", Some("MALE")),
        player("Motta Lodovica", Some("FEMALE")),
        player("Rizzo Alessandro", Some("MALE")),
    ]
}

fn player(name: &str, gender: Option<&str>) -> PlayerSeed {
    PlayerSeed {
        name: name.to_owned(),
        fitet_person_id: None,
        gender: gender.map(str::to_owned),
    }
}

/// One shell beside the seeded matchday the reads answer from.
async fn seeded(number: i32) -> (common::Shell, fantatt_jobs::discovery::SeededMatchday) {
    let shell = spawn_shell().await;
    let store = SeedStore::new(shell.pool.clone());
    let seeded = seed_record(&store, &record(number, "Serie A/1 Gir.U", Some((2, 1)))).await;
    (shell, seeded)
}

async fn seed_record(
    store: &SeedStore,
    record: &MatchdayRecord,
) -> fantatt_jobs::discovery::SeededMatchday {
    let derived = fantatt_jobs::discovery::derive::derive_matchday(record);
    store
        .seed_matchday(&derived)
        .await
        .expect("seed the matchday")
}

/// One shell beside one competition holding three matchdays, for the
/// multi-page walks.
async fn three_matchdays() -> common::Shell {
    let shell = spawn_shell().await;
    let store = SeedStore::new(shell.pool.clone());
    for number in 1..=3 {
        seed_record(&store, &record(number, "Serie A/1 Gir.U", Some((2, 1)))).await;
    }
    shell
}

/// One shell beside three competitions, for the multi-page walks.
async fn three_competitions() -> common::Shell {
    let shell = spawn_shell().await;
    let store = SeedStore::new(shell.pool.clone());
    for name in ["Serie A/1 Gir.U", "Serie B/2 Gir.A", "Serie C/1 Gir.B"] {
        seed_record(&store, &record(1, name, Some((2, 1)))).await;
    }
    shell
}

async fn first_competition_id(shell: &common::Shell) -> String {
    let body = read_json(shell, "/api/v1/competitions").await;
    body["items"][0]["competition_id"]
        .as_str()
        .expect("a competition id")
        .to_owned()
}

async fn first_matchday_id(shell: &common::Shell, competition_id: &str) -> String {
    let body = read_json(
        shell,
        &format!("/api/v1/competitions/{competition_id}/matchdays"),
    )
    .await;
    body["items"][0]["matchday_id"]
        .as_str()
        .expect("a matchday id")
        .to_owned()
}

#[tokio::test]
async fn the_competition_list_answers_the_seeded_page() {
    let (shell, _seeded) = seeded(3).await;
    let body = read_json(&shell, "/api/v1/competitions").await;
    let items = body["items"].as_array().expect("the items");
    assert_eq!(items.len(), 1);
    let competition = &items[0];
    assert_eq!(competition["kind"], "CHAMPIONSHIP");
    assert_eq!(competition["region"], "FITET");
    assert_eq!(competition["season_year"], 41);
    assert_eq!(competition["division_tier"], "C1");
    assert_eq!(competition["name"], "Serie A/1 Gir.U");
    assert_eq!(competition["gender_band"], "MIXED");
    assert!(body["next_cursor"].is_null(), "one page closed the list");
}

#[tokio::test]
async fn a_competition_detail_lists_every_matchday() {
    let (shell, _seeded) = seeded(3).await;
    let competition_id = first_competition_id(&shell).await;
    let body = read_json(&shell, &format!("/api/v1/competitions/{competition_id}")).await;
    let matchdays = body["matchdays"].as_array().expect("the matchdays");
    assert_eq!(matchdays.len(), 1);
    assert_eq!(matchdays[0]["number"], 3);
    assert_eq!(matchdays[0]["status"], "COMPLETE");
    assert_eq!(matchdays[0]["scheduled_date"], "2026-09-26");
    assert_eq!(body["competition"]["name"], "Serie A/1 Gir.U");
}

#[tokio::test]
async fn an_unknown_competition_answers_the_named_problem() {
    let (shell, _seeded) = seeded(3).await;
    let response = reqwest::get(format!(
        "{}/api/v1/competitions/cmp_01ARZ3XK7M0C4V6B8N2QWE9RTA",
        shell.base_url
    ))
    .await
    .expect("the request is answered");
    assert_eq!(response.status(), 404);
    assert_eq!(
        header(&response, "content-type"),
        "application/problem+json"
    );
    let body: Value = response.json().await.expect("the problem body");
    assert_eq!(
        body["type"],
        "https://fantatt.org/problems/resource-not-found"
    );
    assert_eq!(body["status"], 404);
}

#[tokio::test]
async fn a_matchday_detail_carries_the_ties_and_the_inputs() {
    let (shell, _seeded) = seeded(3).await;
    let competition_id = first_competition_id(&shell).await;
    let matchday_id = first_matchday_id(&shell, &competition_id).await;
    let body = read_json(&shell, &format!("/api/v1/matchdays/{matchday_id}")).await;
    let ties = body["ties"].as_array().expect("the ties");
    assert_eq!(ties.len(), 2);
    assert_tie_shape(&ties[0]);
    let puppet = appearance_of(ties, "Puppo Andrea");
    assert_appearance_inputs(puppet);
    assert_rule_citation(puppet);
}

fn assert_tie_shape(tie: &Value) {
    assert_eq!(tie["home_score"], 2);
    assert_eq!(tie["away_score"], 1);
    assert_eq!(tie["format"], "SWAYTHLING");
    assert!(tie["home_team"]["name"].is_string());
}

/// One appearance the ties carry, by the player it names.
fn appearance_of<'a>(ties: &'a [Value], name: &str) -> &'a Value {
    let appearances = ties
        .iter()
        .flat_map(|tie| tie["appearances"].as_array().expect("the appearances"))
        .collect::<Vec<_>>();
    appearances
        .iter()
        .find(|appearance| appearance["player"]["full_name"] == name)
        .expect("the named player")
}

fn assert_appearance_inputs(puppet: &Value) {
    assert_eq!(puppet["kind"], "SINGLES");
    assert_eq!(puppet["outcome"], "WIN");
    assert_eq!(puppet["sets"][0]["home"], 5);
    assert_eq!(puppet["sets"][0]["away"], 11);
    assert_eq!(puppet["sets_won"], 3);
    assert_eq!(puppet["sets_lost"], 2);
    assert_eq!(puppet["inputs"]["is_comeback"], true);
    assert_eq!(puppet["inputs"]["is_team_win"], true);
    assert_eq!(puppet["inputs"]["is_away"], false);
    assert!(puppet["score"].is_null(), "the engine has not run yet");
}

fn assert_rule_citation(puppet: &Value) {
    assert!(puppet["rule"]["spec"].is_string());
    assert!(puppet["rule"]["section"].is_string());
    let version = puppet["rule"]["ruleset_version"]
        .as_str()
        .expect("the version");
    assert_eq!(version.len(), 64, "a content address, not a label");
    assert!(version.chars().all(|c| c.is_ascii_hexdigit()), "{version}");
}

#[tokio::test]
async fn an_unknown_matchday_answers_the_named_problem() {
    let (shell, _seeded) = seeded(3).await;
    let response = reqwest::get(format!(
        "{}/api/v1/matchdays/md_01ARZ3XK7M0C4V6B8N2QWE9RTA",
        shell.base_url
    ))
    .await
    .expect("the request is answered");
    assert_eq!(response.status(), 404);
    let body: Value = response.json().await.expect("the problem body");
    assert_eq!(
        body["type"],
        "https://fantatt.org/problems/resource-not-found"
    );
}

#[tokio::test]
async fn the_player_search_matches_a_name_substring() {
    let (shell, _seeded) = seeded(3).await;
    let body = read_json(&shell, "/api/v1/players?search=pupp").await;
    let items = body["items"].as_array().expect("the items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["full_name"], "Puppo Andrea");
    let empty = read_json(&shell, "/api/v1/players?search=zzz").await;
    assert!(empty["items"].as_array().expect("the items").is_empty());
}

#[tokio::test]
async fn a_player_detail_carries_the_recent_appearances() {
    let (shell, seeded) = seeded(3).await;
    let body = read_json(&shell, "/api/v1/players?search=puppo").await;
    let player_id = body["items"][0]["player_id"].as_str().expect("a player id");
    let detail = read_json(&shell, &format!("/api/v1/players/{player_id}")).await;
    assert_eq!(detail["player"]["full_name"], "Puppo Andrea");
    let recent = detail["recent"].as_array().expect("the recent appearances");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0]["outcome"], "WIN");
    assert!(
        detail["rating"].is_null(),
        "no classification stated a rating"
    );
    assert_eq!(seeded.appearances, 4, "the seed wrote one row per side");
}

#[tokio::test]
async fn an_unknown_player_answers_the_named_problem() {
    let (shell, _seeded) = seeded(3).await;
    let response = reqwest::get(format!(
        "{}/api/v1/players/plr_01ARZ3XK7M0C4V6B8N2QWE9RTA",
        shell.base_url
    ))
    .await
    .expect("the request is answered");
    assert_eq!(response.status(), 404);
    let body: Value = response.json().await.expect("the problem body");
    assert_eq!(
        body["type"],
        "https://fantatt.org/problems/resource-not-found"
    );
}

#[tokio::test]
async fn the_competition_list_pages_with_a_cursor() {
    let shell = three_competitions().await;
    let response = competition_request(&shell, None).await;
    let link = header(&response, "link");
    assert!(
        link.contains("rel=\"next\""),
        "the link names the next page"
    );
    let first: Value = response.json().await.expect("the first body");
    assert_eq!(first["items"].as_array().expect("the items").len(), 1);
    let cursor = first["next_cursor"].as_str().expect("a second page");
    assert!(link.contains(cursor), "the link opens the body's cursor");
    let second = page(&shell, Some(cursor)).await;
    assert_distinct(&first, &second, "no competition served twice");
    let cursor = second["next_cursor"].as_str().expect("a third page");
    let third = page(&shell, Some(cursor)).await;
    assert_eq!(third["items"].as_array().expect("the items").len(), 1);
    assert!(
        third["next_cursor"].is_null(),
        "the third page closed the list"
    );
}

/// The first ids two pages carry, which must differ.
fn assert_distinct(first: &Value, second: &Value, message: &str) {
    let first_id = first["items"][0]["competition_id"].as_str().expect("an id");
    let second_id = second["items"][0]["competition_id"]
        .as_str()
        .expect("an id");
    assert_ne!(first_id, second_id, "{message}");
}

/// One page of the competition list, beside its headers.
async fn competition_request(shell: &common::Shell, cursor: Option<&str>) -> reqwest::Response {
    let location = match cursor {
        Some(cursor) => format!(
            "{}/api/v1/competitions?limit=1&cursor={cursor}",
            shell.base_url
        ),
        None => format!("{}/api/v1/competitions?limit=1", shell.base_url),
    };
    reqwest::get(location).await.expect("the page")
}

/// One page of the competition list.
async fn page(shell: &common::Shell, cursor: Option<&str>) -> Value {
    competition_request(shell, cursor)
        .await
        .json()
        .await
        .expect("the page body")
}

#[tokio::test]
async fn the_matchday_list_pages_with_a_cursor() {
    let shell = three_matchdays().await;
    let competition_id = first_competition_id(&shell).await;
    let first = read_json(&shell, &matchdays_path(&competition_id, None)).await;
    let cursor = first["next_cursor"].as_str().expect("a second page");
    let second = read_json(&shell, &matchdays_path(&competition_id, Some(cursor))).await;
    assert_eq!(
        numbers(&second),
        vec![2],
        "the first page served number one"
    );
    let cursor = second["next_cursor"].as_str().expect("a third page");
    let third = read_json(&shell, &matchdays_path(&competition_id, Some(cursor))).await;
    assert_eq!(
        numbers(&third),
        vec![3],
        "the second page served number two"
    );
    assert!(third["next_cursor"].is_null(), "the third page closed it");
}

/// One page of the competition's matchdays.
fn matchdays_path(competition_id: &str, cursor: Option<&str>) -> String {
    let base = format!("/api/v1/competitions/{competition_id}/matchdays?limit=1");
    match cursor {
        Some(cursor) => format!("{base}&cursor={cursor}"),
        None => base,
    }
}

/// The numbers one page of matchdays carries.
fn numbers(page: &Value) -> Vec<i64> {
    page["items"]
        .as_array()
        .expect("the items")
        .iter()
        .map(|row| row["number"].as_i64().expect("a number"))
        .collect()
}

#[tokio::test]
async fn a_cursor_keeps_the_filters_that_asked_for_it() {
    let shell = three_competitions().await;
    let first = read_json(&shell, "/api/v1/competitions?region=FITET&limit=1").await;
    let cursor = first["next_cursor"].as_str().expect("a second page");
    let response = reqwest::get(format!(
        "{}/api/v1/competitions?region=FITET&limit=1&cursor={cursor}",
        shell.base_url
    ))
    .await
    .expect("the second page");
    let link = header(&response, "link");
    assert!(link.contains("region=FITET"), "{link}");
    let body: Value = response.json().await.expect("the second body");
    assert_eq!(body["items"][0]["region"], "FITET");
}

#[tokio::test]
async fn the_appearance_list_pages_for_one_player() {
    let (shell, _seeded) = seeded(3).await;
    let body = read_json(&shell, "/api/v1/players?search=kozu").await;
    let player_id = body["items"][0]["player_id"].as_str().expect("a player id");
    let first = read_json(
        &shell,
        &format!("/api/v1/players/{player_id}/appearances?limit=1"),
    )
    .await;
    assert_eq!(first["items"].as_array().expect("the items").len(), 1);
    assert!(
        first["next_cursor"].is_null(),
        "one appearance closed the list"
    );
}

#[tokio::test]
async fn a_page_request_outside_the_grammar_is_refused() {
    let (shell, _seeded) = seeded(3).await;
    let response = reqwest::get(format!("{}/api/v1/competitions?limit=0", shell.base_url))
        .await
        .expect("the request is answered");
    assert_eq!(response.status(), 400);
    let body: Value = response.json().await.expect("the problem body");
    assert_eq!(body["code"], "E_LimitInvalid");
    assert_eq!(body["type"], "https://fantatt.org/problems/invalid-request");
    let response = reqwest::get(format!(
        "{}/api/v1/competitions?cursor=not-a-cursor!",
        shell.base_url
    ))
    .await
    .expect("the request is answered");
    assert_eq!(response.status(), 400);
    let body: Value = response.json().await.expect("the problem body");
    assert_eq!(body["code"], "E_CursorInvalid");
}

#[tokio::test]
async fn a_filter_outside_the_declared_values_is_refused() {
    let (shell, _seeded) = seeded(3).await;
    let response = reqwest::get(format!(
        "{}/api/v1/competitions?division_tier=Z1",
        shell.base_url
    ))
    .await
    .expect("the request is answered");
    assert_eq!(response.status(), 400);
    let body: Value = response.json().await.expect("the problem body");
    assert_eq!(body["code"], "E_FilterInvalid");
    assert_eq!(body["details"]["column"], "division_tier");
}

#[tokio::test]
async fn an_anonymous_caller_reads_the_discovery_surface() {
    let (shell, seeded) = seeded(3).await;
    let matchday = format!("/api/v1/matchdays/{}", seeded.matchday_id);
    for path in [
        "/api/v1/competitions".to_owned(),
        "/api/v1/players".to_owned(),
        matchday,
        "/openapi.json".to_owned(),
    ] {
        let response = reqwest::get(format!("{}{path}", shell.base_url))
            .await
            .expect("the request is answered");
        assert_eq!(response.status(), 200, "{path}");
    }
}
