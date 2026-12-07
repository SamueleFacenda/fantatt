//! Database-backed discovery read tests (goal G1.12): one derived matchday
//! seeds every read row, re-seeding upserts one row set, the lists page with a
//! cursor without loss or duplication, and the recorded fixtures seed a
//! readable instance whose rows agree with the canonical records.

use fantatt_fixtures::FixtureSet;
use fantatt_fixtures::capture::Surface;
use fantatt_ingest::uri::Uri;
use fantatt_ingest::{
    CalendarCoordinates, CalendarRound, ClassificationCoordinates, GiornataCoordinates,
    RawGiornata, parse_calendar, parse_classification, parse_giornata,
};
use fantatt_jobs::discovery::{
    AppearanceRow, CompetitionRow, CompetitionSeed, DiscoveryStore, MatchRow, MatchdayDetail,
    MatchdayRecord, MatchdayRow, MatchdaySeed, Page, PlayerRow, PlayerSeed, RatingSeed, SeedStore,
};
use fantatt_test_support::TestDatabase;
use sqlx::Row;
use time::Date;

/// The season the recorded Sardinian calendar states (ANNO=41). why: a
/// championship the recorded set opens only through its referti carries no
/// season of its own, so the seed carries the one the recorded calendar of the
/// same set names rather than inventing a second one.
const SEED_SEASON: i32 = 41;

const REGION: &str = "FITET";
const TIER: &str = "C1";
const UNKNOWN_COMPETITION: &str = "cmp_01ARZ3XK7M0C4V6B8N2QWE9RTA";
const UNKNOWN_MATCHDAY: &str = "md_01ARZ3XK7M0C4V6B8N2QWE9RTA";
const UNKNOWN_PLAYER: &str = "plr_01ARZ3XK7M0C4V6B8N2QWE9RTA";
const GIORNATA_SURFACE: &str = "giornata.php";
const CALENDAR_SURFACE: &str = "Calendario.asp";
const RANKING_SURFACE: &str = "ranking_unica";

fn competition(name: &str) -> CompetitionSeed {
    CompetitionSeed {
        kind: "CHAMPIONSHIP".to_owned(),
        region: REGION.to_owned(),
        season_year: SEED_SEASON,
        division_tier: TIER.to_owned(),
        name: name.to_owned(),
        gender_band: "MIXED".to_owned(),
        source_uri: None,
    }
}

fn player(name: &str, gender: Option<&str>) -> PlayerSeed {
    PlayerSeed {
        name: name.to_owned(),
        fitet_person_id: None,
        gender: gender.map(str::to_owned),
    }
}

fn players() -> Vec<PlayerSeed> {
    vec![
        player("Puppo Andrea", Some("MALE")),
        player("Kozul Deni", Some("MALE")),
        player("Motta Lodovica", Some("FEMALE")),
        player("Rizzo Alessandro", Some("MALE")),
        player("Gacina Andrej", Some("MALE")),
        player("Abusev Artur", Some("MALE")),
    ]
}

fn calendar_day() -> Option<Date> {
    Date::from_calendar_date(2026, time::Month::September, 26).ok()
}

fn matchday(number: i32, date: Option<Date>) -> MatchdaySeed {
    MatchdaySeed {
        number,
        scheduled_date: date,
        status: "COMPLETE".to_owned(),
        source_uri: None,
    }
}

/// The three ties one synthetic referto prints.
fn rows() -> Vec<MatchRow> {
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
        MatchRow {
            ordinal: 3,
            home_players: vec!["Gacina Andrej".to_owned()],
            away_players: vec!["Abusev Artur".to_owned()],
            sets: vec![(11, 6), (5, 11), (9, 11)],
        },
    ]
}

/// One synthetic referto: the Sassari matchday of the corpus.
fn record(number: i32, team_score: Option<(u32, u32)>) -> MatchdayRecord {
    MatchdayRecord {
        competition: competition("Serie A/1 Gir.U"),
        home_team: "TENNISTAVOLO SASSARI".to_owned(),
        away_team: "ASD MURAVERA TT".to_owned(),
        matchday: matchday(number, calendar_day()),
        team_score,
        rows: rows(),
        players: players(),
    }
}

async fn seed_one(store: &SeedStore, number: i32, team_score: Option<(u32, u32)>) {
    let derived = fantatt_jobs::discovery::derive::derive_matchday(&record(number, team_score));
    store
        .seed_matchday(&derived)
        .await
        .expect("seed the matchday");
}

async fn seed_further(store: &SeedStore, numbers: &[i32]) {
    for number in numbers {
        seed_one(store, *number, Some((2, 1))).await;
    }
}

async fn seeded() -> (TestDatabase, SeedStore, DiscoveryStore) {
    let database = TestDatabase::new().await.expect("boot");
    let pool = database.pool().clone();
    let store = SeedStore::new(pool.clone());
    let reads = DiscoveryStore::new(pool);
    seed_one(&store, 3, Some((2, 1))).await;
    (database, store, reads)
}

async fn competitions(pool: &sqlx::PgPool) -> i64 {
    count(pool, "competitions").await
}

async fn teams(pool: &sqlx::PgPool) -> i64 {
    count(pool, "teams").await
}

async fn matchdays(pool: &sqlx::PgPool) -> i64 {
    count(pool, "matchdays").await
}

async fn ties(pool: &sqlx::PgPool) -> i64 {
    count(pool, "ties").await
}

async fn appearances(pool: &sqlx::PgPool) -> i64 {
    count(pool, "appearances").await
}

async fn count(pool: &sqlx::PgPool, table: &str) -> i64 {
    let row = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) AS n FROM fantatt.{table}"
    )))
    .fetch_one(pool)
    .await
    .expect("count rows");
    row.get("n")
}

/// why: the clauses this helper counts are literal at every call site, never
/// caller input, so the assembled statement is audited here.
async fn flags(pool: &sqlx::PgPool, clause: &str) -> i64 {
    let statement = format!("SELECT count(*) AS n FROM fantatt.appearances WHERE {clause}");
    let row = sqlx::query(sqlx::AssertSqlSafe(statement))
        .fetch_one(pool)
        .await
        .expect("count the flags");
    row.get("n")
}

async fn assert_seeded_counts(pool: &sqlx::PgPool) {
    assert_eq!(competitions(pool).await, 1);
    assert_eq!(teams(pool).await, 2);
    assert_eq!(matchdays(pool).await, 1);
    assert_eq!(ties(pool).await, 3);
    assert_eq!(appearances(pool).await, 6);
}

async fn assert_decider_flags(pool: &sqlx::PgPool) {
    assert_eq!(flags(pool, "is_decider").await, 2);
    assert_eq!(flags(pool, "is_comeback AND is_team_win").await, 1);
    assert_eq!(flags(pool, "is_away").await, 3);
    assert_eq!(flags(pool, "is_team_win").await, 3);
}

#[tokio::test]
async fn seeding_a_matchday_writes_the_read_rows() {
    let (database, _store, _reads) = seeded().await;
    assert_seeded_counts(database.pool()).await;
}

#[tokio::test]
async fn the_last_tie_of_a_one_set_team_score_is_the_decider() {
    let (database, _store, _reads) = seeded().await;
    assert_decider_flags(database.pool()).await;
}

#[tokio::test]
async fn re_seeding_the_same_matchday_upserts_one_row_set() {
    let (database, store, _reads) = seeded().await;
    seed_one(&store, 3, Some((2, 1))).await;
    assert_seeded_counts(database.pool()).await;
}

#[tokio::test]
async fn the_competition_list_pages_with_a_cursor() {
    let (_database, store, reads) = seeded().await;
    seed_three_competitions(&store).await;
    let pages = walk_competitions(&reads, 1).await;
    assert_eq!(pages.len(), 3, "every competition served once");
    let mut ids = pages
        .iter()
        .map(|row| row.competition_id.clone())
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3, "no competition served twice");
}

/// Three competitions: the seeded one beside two further championships.
async fn seed_three_competitions(store: &SeedStore) {
    seed_further(store, &[4, 5]).await;
    let second = MatchdayRecord {
        competition: competition("Serie B/2 Gir.A"),
        ..record(1, Some((2, 1)))
    };
    let third = MatchdayRecord {
        competition: competition("Serie C/1 Gir.B"),
        ..record(2, Some((2, 1)))
    };
    for further in [second, third] {
        let derived = fantatt_jobs::discovery::derive::derive_matchday(&further);
        store
            .seed_matchday(&derived)
            .await
            .expect("seed a competition");
    }
}

/// Every competition the list serves, walked page by page until the cursor
/// closes it.
async fn walk_competitions(reads: &DiscoveryStore, limit: i64) -> Vec<CompetitionRow> {
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = reads
            .list_competitions(
                &Default::default(),
                Page::parse(Some(&limit.to_string()), cursor.as_deref()).expect("a page"),
            )
            .await
            .expect("the page");
        pages.extend(page.items);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return pages,
        }
    }
}

async fn walk_matchdays(
    reads: &DiscoveryStore,
    competition_id: &str,
    limit: i64,
) -> Vec<MatchdayRow> {
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = reads
            .list_matchdays(
                competition_id,
                Page::parse(Some(&limit.to_string()), cursor.as_deref()).expect("a page"),
            )
            .await
            .expect("the page");
        pages.extend(page.items);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return pages,
        }
    }
}

#[tokio::test]
async fn the_matchday_list_pages_with_a_cursor() {
    let (_database, store, reads) = seeded().await;
    seed_further(&store, &[4, 5]).await;
    let competition = first_competition(&reads).await;
    let pages = walk_matchdays(&reads, &competition.competition_id, 2).await;
    assert_eq!(numbers(&pages), vec![3, 4, 5]);
}

fn numbers(matchdays: &[MatchdayRow]) -> Vec<i32> {
    matchdays.iter().map(|row| row.number).collect()
}

#[tokio::test]
async fn a_competition_detail_lists_every_matchday() {
    let (_database, store, reads) = seeded().await;
    seed_further(&store, &[4, 5]).await;
    let competition = first_competition(&reads).await;
    let detail = reads
        .competition_detail(&competition.competition_id)
        .await
        .expect("read the detail")
        .expect("the competition exists");
    assert_eq!(numbers(&detail.matchdays), vec![3, 4, 5]);
    assert!(
        reads
            .competition_detail(UNKNOWN_COMPETITION)
            .await
            .expect("read an unknown competition")
            .is_none()
    );
}

#[tokio::test]
async fn a_matchday_detail_groups_the_appearances_under_their_ties() {
    let (_database, _store, reads) = seeded().await;
    let listed = first_matchday(&reads).await;
    let detail = reads
        .matchday_detail(&listed.matchday_id)
        .await
        .expect("read the detail")
        .expect("the matchday exists");
    assert_eq!(detail.ties.len(), 3);
    assert_tie_shape(&detail);
    assert_named_players(&detail);
    assert_first_tie_result(&detail);
    assert!(
        reads
            .matchday_detail(UNKNOWN_MATCHDAY)
            .await
            .expect("read an unknown matchday")
            .is_none()
    );
}

fn assert_tie_shape(detail: &MatchdayDetail) {
    for tie in &detail.ties {
        assert_eq!(tie.appearances.len(), 2, "one appearance per side");
        assert!(tie.home_team.is_some());
        assert!(tie.away_team.is_some());
    }
}

fn assert_named_players(detail: &MatchdayDetail) {
    let names = detail
        .ties
        .iter()
        .flat_map(|tie| tie.appearances.iter())
        .map(|row| row.player_name.as_str())
        .collect::<Vec<_>>();
    for player in ["Puppo Andrea", "Kozul Deni", "Gacina Andrej"] {
        assert!(names.contains(&player), "{names:?}");
    }
}

fn assert_first_tie_result(detail: &MatchdayDetail) {
    let appearances = detail
        .ties
        .iter()
        .flat_map(|tie| tie.appearances.iter())
        .collect::<Vec<_>>();
    let puppet = appearances
        .iter()
        .find(|row| row.player_name == "Puppo Andrea")
        .expect("the first tie");
    assert_eq!(puppet.sets_won, Some(3));
    assert_eq!(puppet.sets_lost, Some(2));
}

async fn first_competition(reads: &DiscoveryStore) -> CompetitionRow {
    reads
        .list_competitions(
            &Default::default(),
            Page::parse(Some("10"), None).expect("a page"),
        )
        .await
        .expect("the competitions")
        .items
        .remove(0)
}

async fn first_matchday(reads: &DiscoveryStore) -> MatchdayRow {
    let competition = first_competition(reads).await;
    reads
        .list_matchdays(
            &competition.competition_id,
            Page::parse(Some("10"), None).expect("a page"),
        )
        .await
        .expect("the matchdays")
        .items
        .remove(0)
}

#[tokio::test]
async fn the_player_search_matches_a_name_substring() {
    let (_database, _store, reads) = seeded().await;
    let page = reads
        .list_players(
            &Default::default(),
            Page::parse(Some("10"), None).expect("a page"),
        )
        .await
        .expect("the players");
    assert_eq!(page.items.len(), 6);
    let found = search_players(&reads, "pupp").await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].full_name, "Puppo Andrea");
}

/// Every player the search matches, walked page by page until the cursor
/// closes it.
async fn search_players(reads: &DiscoveryStore, term: &str) -> Vec<PlayerRow> {
    let filter = fantatt_jobs::discovery::PlayerFilter {
        search: Some(term.to_owned()),
    };
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = player_page(reads, &filter, cursor.as_deref()).await;
        pages.extend(page.items);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return pages,
        }
    }
}

/// One page of the search the filter states.
async fn player_page(
    reads: &DiscoveryStore,
    filter: &fantatt_jobs::discovery::PlayerFilter,
    cursor: Option<&str>,
) -> fantatt_jobs::discovery::PlayerPage {
    reads
        .list_players(filter, Page::parse(Some("50"), cursor).expect("a page"))
        .await
        .expect("the search")
}

async fn seed_rating(store: &SeedStore) {
    store
        .record_ratings(&[RatingSeed {
            player: "Puppo Andrea".to_owned(),
            value: 16716,
            as_of: Date::from_calendar_date(2026, time::Month::November, 20).expect("a day"),
            source: "classifica:248".to_owned(),
            confidence: "HIGH".to_owned(),
        }])
        .await
        .expect("record the rating");
}

#[tokio::test]
async fn a_player_detail_carries_the_rating_and_the_recent_appearances() {
    let (database, store, reads) = seeded().await;
    seed_rating(&store).await;
    let listed = search_players(&reads, "puppo").await.remove(0);
    let detail = reads
        .player_detail(&listed.player_id)
        .await
        .expect("read the detail")
        .expect("the player exists");
    assert_eq!(detail.rating.expect("a rating").value, 16716);
    assert_eq!(detail.recent.len(), 1);
    assert_eq!(detail.recent[0].outcome.as_deref(), Some("WIN"));
    assert!(
        reads
            .player_detail(UNKNOWN_PLAYER)
            .await
            .expect("read an unknown player")
            .is_none()
    );
    assert_one_rating(database.pool(), &listed.player_id).await;
}

async fn assert_one_rating(pool: &sqlx::PgPool, player_id: &str) {
    let rows = sqlx::query!(
        "SELECT count(*) AS n FROM fantatt.player_ratings WHERE player_id = $1",
        player_id
    )
    .fetch_one(pool)
    .await
    .expect("count ratings");
    assert_eq!(rows.n, Some(1));
}

#[tokio::test]
async fn the_appearance_list_pages_for_one_player() {
    let (_database, store, reads) = seeded().await;
    seed_further(&store, &[4, 5, 6]).await;
    assert!(search_players(&reads, "kozy").await.is_empty());
    let opponent = search_players(&reads, "kozu").await.remove(0);
    let pages = walk_appearances(&reads, &opponent.player_id, 2).await;
    assert_eq!(pages.len(), 4, "four matchdays, two pages of two");
    let ids = pages
        .iter()
        .map(|row| row.appearance_id.as_str())
        .collect::<Vec<_>>();
    let unique = ids.iter().collect::<std::collections::HashSet<_>>();
    assert_eq!(unique.len(), ids.len(), "no row is served twice");
}

/// Every appearance one player holds, walked page by page.
async fn walk_appearances(
    reads: &DiscoveryStore,
    player_id: &str,
    limit: i64,
) -> Vec<AppearanceRow> {
    let mut pages = Vec::new();
    let mut cursor = None;
    loop {
        let page = reads
            .list_appearances(
                player_id,
                Page::parse(Some(&limit.to_string()), cursor.as_deref()).expect("a page"),
            )
            .await
            .expect("the page");
        pages.extend(page.items);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return pages,
        }
    }
}

#[tokio::test]
async fn a_page_request_outside_the_grammar_is_refused() {
    for limit in ["0", "101", "abc"] {
        assert!(Page::parse(Some(limit), None).is_err(), "the limit {limit}");
    }
    for cursor in ["not-a-cursor!", "bm90LWpzb24"] {
        assert!(Page::parse(Some("10"), Some(cursor)).is_err(), "{cursor}");
    }
    let (_database, _store, reads) = seeded().await;
    let page = Page::parse(Some("10"), Some("e30")).expect("an empty cursor parses");
    assert!(
        reads.list_players(&Default::default(), page).await.is_err(),
        "the keyset cannot read an empty object"
    );
}

/// A tier the read tables do not carry.
fn undeclared_filter() -> fantatt_jobs::discovery::CompetitionFilter {
    fantatt_jobs::discovery::CompetitionFilter {
        division_tier: Some("Z1".to_owned()),
        ..Default::default()
    }
}

/// The region the seeded competition carries.
fn declared_filter() -> fantatt_jobs::discovery::CompetitionFilter {
    fantatt_jobs::discovery::CompetitionFilter {
        region: Some("FITET".to_owned()),
        ..Default::default()
    }
}

/// One page of competitions the filters state, as the list answers it.
async fn listed(
    reads: &DiscoveryStore,
    filter: &fantatt_jobs::discovery::CompetitionFilter,
) -> Result<Vec<CompetitionRow>, fantatt_jobs::discovery::DiscoveryError> {
    reads
        .list_competitions(filter, Page::parse(Some("10"), None).expect("a page"))
        .await
        .map(|page| page.items)
}

#[tokio::test]
async fn a_filter_outside_the_declared_values_is_refused() {
    let (_database, _store, reads) = seeded().await;
    assert!(listed(&reads, &undeclared_filter()).await.is_err());
    let items = listed(&reads, &declared_filter())
        .await
        .expect("the declared region");
    assert_eq!(
        items.len(),
        1,
        "the declared region matches the competition"
    );
}

/// The recorded fixtures as one walk: the calendar, the genders its ranking
/// pages state, and the referti the sweep seeds.
struct FixtureWalk<'a> {
    set: &'a FixtureSet,
    calendar: Vec<RecordedLeg>,
    genders: std::collections::BTreeMap<String, String>,
}

/// One instance the recorded fixtures seed, beside what the seed wrote.
struct Instance {
    /// The ephemeral database the reads live on; held so it outlives them.
    #[allow(dead_code)]
    database: TestDatabase,
    reads: DiscoveryStore,
    matchdays: usize,
    ties: usize,
}

impl<'a> FixtureWalk<'a> {
    fn discover(set: &'a FixtureSet) -> Self {
        Self {
            set,
            calendar: recorded_calendar(set),
            genders: recorded_genders(set),
        }
    }

    /// The recorded referti the set holds, as records the seed reads.
    fn giornate(&self) -> Vec<MatchdayRecord> {
        self.set
            .html_surfaces()
            .expect("recorded surfaces")
            .iter()
            .filter(|surface| surface.url.contains(GIORNATA_SURFACE))
            .map(|surface| {
                let bytes = std::fs::read(self.set.file_path(&surface.file)).expect("page bytes");
                let uri = Uri::parse(&surface.url).expect("page uri");
                let coordinates = GiornataCoordinates::from_uri(&uri).expect("coordinates");
                let parsed = parse_giornata(&bytes, &coordinates).expect("page parses");
                recorded_record(&parsed.giornata, &self.calendar, &self.genders)
            })
            .collect()
    }
}

/// One instance the recorded referti and rankings seed.
async fn seed_recorded(set: &FixtureSet) -> Instance {
    let walk = FixtureWalk::discover(set);
    let database = TestDatabase::new().await.expect("boot");
    let pool = database.pool().clone();
    let store = SeedStore::new(pool.clone());
    let reads = DiscoveryStore::new(pool);
    let giornate = walk.giornate();
    let ties = seed_giornate(&store, &giornate).await;
    store
        .record_ratings(&recorded_ratings(set))
        .await
        .expect("the recorded ratings");
    Instance {
        database,
        reads,
        matchdays: giornate.len(),
        ties,
    }
}

/// Every tie the recorded referti carry, seeded one matchday at a time.
async fn seed_giornate(store: &SeedStore, giornate: &[MatchdayRecord]) -> usize {
    let mut ties = 0;
    for record in giornate {
        let derived = fantatt_jobs::discovery::derive::derive_matchday(record);
        ties += store.seed_matchday(&derived).await.expect("seed").ties;
    }
    ties
}

#[tokio::test]
async fn the_recorded_giornate_seed_a_readable_instance() {
    let set = FixtureSet::discover().expect("fixture set");
    let instance = seed_recorded(&set).await;
    assert_eq!(instance.matchdays, 12, "every recorded referto seeded");
    assert!(
        instance.ties > 24,
        "the referti carry {} ties",
        instance.ties
    );
    let competitions = walk_competitions(&instance.reads, 10).await;
    assert_eq!(competitions.len(), 3, "CAM=1, CAM=201 and CAM=202");
    let total = search_players(&instance.reads, "").await;
    assert!(total.len() > 20, "{} players named", total.len());
    let gendered = total.iter().filter(|row| row.gender.is_some()).count();
    assert!(gendered > 0, "a ranking page states some genders");
    assert!(total.iter().any(|row| row.gender.is_none()));
}

#[tokio::test]
async fn the_recorded_rankings_rate_the_players_they_name() {
    let set = FixtureSet::discover().expect("fixture set");
    let instance = seed_recorded(&set).await;
    let ranked = search_players(&instance.reads, "Puppo").await.remove(0);
    let detail = instance
        .reads
        .player_detail(&ranked.player_id)
        .await
        .expect("read the player")
        .expect("the rated player");
    assert!(detail.rating.is_some(), "a ranking page stated the rating");
}

/// One leg of the recorded calendar as the seed reads it.
struct RecordedLeg {
    contest_id: String,
    number: i32,
    date: Option<Date>,
    score: Option<(u32, u32)>,
}

/// The recorded calendar: the matchday number, day, and team score each leg
/// of the recorded championship states.
fn recorded_calendar(set: &FixtureSet) -> Vec<RecordedLeg> {
    let surface = set
        .html_surfaces()
        .expect("recorded surfaces")
        .into_iter()
        .find(|surface| surface.url.contains(CALENDAR_SURFACE))
        .expect("the recorded calendar");
    let bytes = std::fs::read(set.file_path(&surface.file)).expect("page bytes");
    let uri = Uri::parse(&surface.url).expect("page uri");
    let coordinates = CalendarCoordinates::from_uri(&uri).expect("coordinates");
    let parsed = parse_calendar(&bytes, &coordinates).expect("page parses");
    parsed.rounds.iter().flat_map(calendar_legs).collect()
}

/// The legs one round of the recorded calendar states.
fn calendar_legs(round: &CalendarRound) -> Vec<RecordedLeg> {
    round
        .matches
        .iter()
        .flat_map(|match_| [&match_.home, &match_.away])
        .map(|leg| RecordedLeg {
            contest_id: leg.contest_id.clone(),
            number: round.number as i32,
            date: leg.date,
            score: leg.score.map(|(home, away)| (home as u32, away as u32)),
        })
        .collect()
}

/// One recorded referto as the seed reads it: the calendar's facts where the
/// recorded calendar names the matchday, the referto's own orientation
/// otherwise, and the players its cells name.
fn recorded_record(
    giornata: &RawGiornata,
    calendar: &[RecordedLeg],
    genders: &std::collections::BTreeMap<String, String>,
) -> MatchdayRecord {
    let leg = calendar
        .iter()
        .find(|leg| leg.contest_id == giornata.contest_id);
    let rows = referto_rows(giornata);
    let team_score = leg.and_then(|leg| leg.score);
    MatchdayRecord {
        competition: CompetitionSeed {
            name: format!("CAM={}", giornata.championship_id),
            ..competition("CAM")
        },
        home_team: giornata.home_team.clone(),
        away_team: giornata.away_team.clone(),
        matchday: referto_matchday(giornata, leg, rows.len()),
        team_score,
        players: named_players(&rows, genders),
        rows,
    }
}

/// The matchday row one referto states: the calendar's number and day where
/// the recorded calendar names it, the referto's own day otherwise.
fn referto_matchday(
    giornata: &RawGiornata,
    leg: Option<&RecordedLeg>,
    rows: usize,
) -> MatchdaySeed {
    let team_score = leg.and_then(|leg| leg.score);
    MatchdaySeed {
        number: leg.map(|leg| leg.number).unwrap_or(1),
        scheduled_date: giornata.date.or_else(|| leg.and_then(|leg| leg.date)),
        status: fantatt_jobs::discovery::derive::matchday_status(rows, team_score),
        source_uri: None,
    }
}

/// The ties one referto keeps, in the order it prints them.
fn referto_rows(giornata: &RawGiornata) -> Vec<MatchRow> {
    giornata
        .rows
        .iter()
        .map(|row| MatchRow {
            ordinal: row.match_number,
            home_players: split_pair(&row.player_a),
            away_players: split_pair(&row.player_b),
            sets: row.sets.clone(),
        })
        .collect()
}

/// Every player the rows name, each with the gender a ranking page states.
fn named_players(
    rows: &[MatchRow],
    genders: &std::collections::BTreeMap<String, String>,
) -> Vec<PlayerSeed> {
    let mut names = rows
        .iter()
        .flat_map(|row| row.home_players.iter().chain(row.away_players.iter()))
        .cloned()
        .collect::<Vec<_>>();
    names.sort();
    names.dedup();
    names
        .iter()
        .map(|name| player(name, genders.get(name).map(String::as_str)))
        .collect()
}

/// The players one referto cell names: the pair a doubles cell carries, split
/// on the portal's ` - ` separator.
fn split_pair(cell: &str) -> Vec<String> {
    fantatt_ingest::names::normalize_name(cell)
        .split(" - ")
        .map(str::to_owned)
        .collect()
}

/// The recorded surfaces a ranking page names.
fn ranking_surfaces(set: &FixtureSet) -> Vec<Surface> {
    set.html_surfaces()
        .expect("recorded surfaces")
        .into_iter()
        .filter(|surface| surface.url.contains(RANKING_SURFACE))
        .collect()
}

/// The gender each recorded ranking page states, by normalised name.
fn recorded_genders(set: &FixtureSet) -> std::collections::BTreeMap<String, String> {
    let mut genders = std::collections::BTreeMap::new();
    for surface in ranking_surfaces(set) {
        let coordinates = ranking_coordinates(&surface);
        let parsed = ranking_page(set, &surface, &coordinates);
        let gender = stated_gender(&coordinates.gender);
        for row in &parsed.rows {
            genders.insert(
                fantatt_ingest::names::normalize_name(&row.name),
                gender.to_owned(),
            );
        }
    }
    genders
}

/// The rating every recorded ranking row states, keyed by the player its
/// normalised name addresses and the value its points string carries.
fn recorded_ratings(set: &FixtureSet) -> Vec<RatingSeed> {
    let mut ratings = Vec::new();
    for surface in ranking_surfaces(set) {
        let coordinates = ranking_coordinates(&surface);
        let parsed = ranking_page(set, &surface, &coordinates);
        for row in &parsed.rows {
            let digits = row.points.trim_end_matches(|c: char| !c.is_ascii_digit());
            if let Ok(value) = digits.parse::<i32>() {
                ratings.push(RatingSeed {
                    player: fantatt_ingest::names::normalize_name(&row.name),
                    value,
                    as_of: parsed.snapshot_date,
                    source: format!("classifica:{}", coordinates.classifica_id),
                    confidence: "HIGH".to_owned(),
                });
            }
        }
    }
    ratings
}

fn ranking_coordinates(surface: &Surface) -> ClassificationCoordinates {
    let uri = Uri::parse(&surface.url).expect("page uri");
    ClassificationCoordinates::from_uri(&uri).expect("coordinates")
}

fn ranking_page(
    set: &FixtureSet,
    surface: &Surface,
    coordinates: &ClassificationCoordinates,
) -> fantatt_ingest::ParsedClassification {
    let bytes = std::fs::read(set.file_path(&surface.file)).expect("page bytes");
    parse_classification(&bytes, coordinates).expect("page parses")
}

/// The gender the ranking page's own query states.
fn stated_gender(code: &str) -> &'static str {
    match code {
        "M" => "MALE",
        "F" => "FEMALE",
        other => panic!("a ranking page states M or F, not {other}"),
    }
}

/// why: a page walk over a store is asynchronous, so the property runs on a
/// runtime of its own instead of the one a `#[tokio::test]` already holds.
#[test]
fn a_matchday_walk_serves_every_row_once() {
    proptest::proptest!(|(matchdays in 1usize..=7, limit in 1i64..=3)| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let served = runtime.block_on(async {
            let database = TestDatabase::new().await.expect("boot");
            let store = SeedStore::new(database.pool().clone());
            let reads = DiscoveryStore::new(database.pool().clone());
            for number in 1..=matchdays {
                seed_one(&store, number as i32, Some((2, 1))).await;
            }
            let competition = first_competition(&reads).await;
            walk_matchday_pages(&reads, &competition.competition_id, limit).await
        });
        proptest::prop_assert_eq!(served.len(), matchdays, "every matchday served once");
        let unique = unique_numbers(&served);
        proptest::prop_assert_eq!(served.len(), unique, "no matchday served twice");
    });
}

/// Every matchday the list serves, walked page by page until the cursor
/// closes it.
async fn walk_matchday_pages(
    reads: &DiscoveryStore,
    competition_id: &str,
    limit: i64,
) -> Vec<MatchdayRow> {
    let mut served = Vec::new();
    let mut cursor = None;
    loop {
        let page = reads
            .list_matchdays(
                competition_id,
                Page::parse(Some(&limit.to_string()), cursor.as_deref()).expect("a page"),
            )
            .await
            .expect("the page");
        served.extend(page.items);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return served,
        }
    }
}

/// How many distinct matchday numbers the walk served.
fn unique_numbers(served: &[MatchdayRow]) -> usize {
    let mut numbers = served
        .iter()
        .map(|row| row.number as usize)
        .collect::<Vec<_>>();
    numbers.sort();
    numbers.dedup();
    numbers.len()
}
