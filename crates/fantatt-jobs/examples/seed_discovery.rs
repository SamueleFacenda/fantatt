//! Seeds the read tables the discovery surface serves from the recorded
//! fixtures, for the `just discovery-demo` walkthrough and for a local
//! instance a client can browse (docs/07-api-spec.md §4).
//!
//! The parse runs entirely off the committed fixture tree: every recorded
//! referto becomes one matchday with its ties and the per-player appearances,
//! and every recorded ranking row becomes one rating. Nothing touches the
//! network, and re-running the seed upserts one row set instead of forking
//! the history.

use fantatt_fixtures::FixtureSet;
use fantatt_ingest::uri::Uri;
use fantatt_ingest::{
    CalendarCoordinates, ClassificationCoordinates, GiornataCoordinates, RawGiornata,
    parse_calendar, parse_classification, parse_giornata,
};
use fantatt_jobs::discovery::{
    CompetitionSeed, MatchRow, MatchdayRecord, MatchdaySeed, PlayerSeed, RatingSeed, SeedStore,
};

/// The season the recorded Sardinian calendar states (ANNO=41).
const SEED_SEASON: i32 = 41;

/// The region the seed states where no recorded menu names the championship.
/// why: the recorded set opens CAM=201 and CAM=202 through their referti
/// only, and the region column is not nullable, so the seed states the
/// federation the portal serves rather than inventing a regional one.
const SEED_REGION: &str = "FITET";
const SEED_TIER: &str = "C1";
const GIORNATA_SURFACE: &str = "giornata.php";
const CALENDAR_SURFACE: &str = "Calendario.asp";
const RANKING_SURFACE: &str = "ranking_unica";

/// One leg of the recorded calendar as the seed reads it.
struct RecordedLeg {
    contest_id: String,
    number: i32,
    date: Option<time::Date>,
    score: Option<(u32, u32)>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "set DATABASE_URL to the dev database, as `just db-start` prints")?;
    let set = FixtureSet::discover().map_err(|error| error.to_string())?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .connect(&url)
        .await
        .map_err(|error| format!("connect {url}: {error}"))?;
    let report = seed_fixtures(&set, SeedStore::new(pool)).await?;
    println!("{report}");
    Ok(())
}

/// One seeding run over the recorded fixtures: every referto seeded, every
/// tie it carries, and every rating the ranking pages state.
async fn seed_fixtures(set: &FixtureSet, store: SeedStore) -> Result<String, String> {
    let calendar = recorded_calendar(set);
    let genders = recorded_genders(set);
    let walk = RefertoWalk {
        set,
        calendar: &calendar,
        genders: &genders,
    };
    let giornate = giornata_surfaces(set)?;
    let ties = seed_giornate(&store, &walk, &giornate).await?;
    let ratings = recorded_ratings(set);
    store
        .record_ratings(&ratings)
        .await
        .map_err(|error| error.to_string())?;
    Ok(seed_report(giornate.len(), ties, ratings.len()))
}

/// The line one seeding run answers with.
fn seed_report(matchdays: usize, ties: usize, ratings: usize) -> String {
    format!(
        "seeded {matchdays} matchdays, {ties} ties, and {ratings} ratings from the recorded fixtures"
    )
}

/// Every tie the recorded referti carry, seeded one matchday at a time.
async fn seed_giornate(
    store: &SeedStore,
    walk: &RefertoWalk<'_>,
    giornate: &[fantatt_fixtures::capture::Surface],
) -> Result<usize, String> {
    let mut ties = 0;
    for surface in giornate {
        let record = walk.record(surface);
        let derived = fantatt_jobs::discovery::derive::derive_matchday(&record);
        ties += store
            .seed_matchday(&derived)
            .await
            .map_err(|error| error.to_string())?
            .ties;
    }
    Ok(ties)
}

/// The recorded surfaces a referto names.
fn giornata_surfaces(set: &FixtureSet) -> Result<Vec<fantatt_fixtures::capture::Surface>, String> {
    let surfaces = set
        .html_surfaces()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|surface| surface.url.contains(GIORNATA_SURFACE))
        .collect();
    Ok(surfaces)
}

/// The walk one referto surface seeds in: the calendar facts, the ranking
/// genders, and the fixture tree itself.
struct RefertoWalk<'a> {
    set: &'a FixtureSet,
    calendar: &'a [RecordedLeg],
    genders: &'a std::collections::BTreeMap<String, String>,
}

impl<'a> RefertoWalk<'a> {
    /// One referto surface, as the seed reads it.
    fn record(&self, surface: &fantatt_fixtures::capture::Surface) -> MatchdayRecord {
        let bytes = std::fs::read(self.set.file_path(&surface.file)).expect("page bytes");
        let uri = Uri::parse(&surface.url).expect("page uri");
        let coordinates = GiornataCoordinates::from_uri(&uri).expect("coordinates");
        let parsed = parse_giornata(&bytes, &coordinates).expect("page parses");
        recorded_record(&parsed.giornata, self.calendar, self.genders)
    }
}

/// The recorded calendar: the matchday number, day, and team score each leg
/// of the recorded championship states.
fn recorded_calendar(set: &FixtureSet) -> Vec<RecordedLeg> {
    let Some(surface) = set
        .html_surfaces()
        .expect("recorded surfaces")
        .into_iter()
        .find(|surface| surface.url.contains(CALENDAR_SURFACE))
    else {
        return Vec::new();
    };
    let bytes = std::fs::read(set.file_path(&surface.file)).expect("page bytes");
    let uri = Uri::parse(&surface.url).expect("page uri");
    let coordinates = CalendarCoordinates::from_uri(&uri).expect("coordinates");
    let parsed = parse_calendar(&bytes, &coordinates).expect("page parses");
    parsed.rounds.iter().flat_map(calendar_legs).collect()
}

/// The legs one round of the recorded calendar states.
fn calendar_legs(round: &fantatt_ingest::CalendarRound) -> Vec<RecordedLeg> {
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

/// The recorded surfaces a ranking page names.
fn ranking_surfaces(set: &FixtureSet) -> Vec<fantatt_fixtures::capture::Surface> {
    set.html_surfaces()
        .expect("recorded surfaces")
        .into_iter()
        .filter(|surface| surface.url.contains(RANKING_SURFACE))
        .collect()
}

/// The coordinates one ranking page carries.
fn ranking_coordinates(surface: &fantatt_fixtures::capture::Surface) -> ClassificationCoordinates {
    let uri = Uri::parse(&surface.url).expect("page uri");
    ClassificationCoordinates::from_uri(&uri).expect("coordinates")
}

/// One ranking page, parsed.
fn ranking_page(
    set: &FixtureSet,
    surface: &fantatt_fixtures::capture::Surface,
    coordinates: &ClassificationCoordinates,
) -> fantatt_ingest::ParsedClassification {
    let bytes = std::fs::read(set.file_path(&surface.file)).expect("page bytes");
    parse_classification(&bytes, coordinates).expect("page parses")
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

/// The gender the ranking page's own query states.
fn stated_gender(code: &str) -> &'static str {
    match code {
        "M" => "MALE",
        "F" => "FEMALE",
        other => panic!("a ranking page states M or F, not {other}"),
    }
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
        competition: referto_competition(giornata),
        home_team: giornata.home_team.clone(),
        away_team: giornata.away_team.clone(),
        matchday: referto_matchday(giornata, leg, rows.len()),
        team_score,
        players: named_players(&rows, genders),
        rows,
    }
}

/// The championship one referto names, with the seed's stated defaults where
/// no recorded menu names it.
fn referto_competition(giornata: &RawGiornata) -> CompetitionSeed {
    CompetitionSeed {
        kind: "CHAMPIONSHIP".to_owned(),
        region: SEED_REGION.to_owned(),
        season_year: SEED_SEASON,
        division_tier: SEED_TIER.to_owned(),
        name: format!("CAM={}", giornata.championship_id),
        gender_band: "MIXED".to_owned(),
        source_uri: None,
    }
}

/// The matchday row one referto states: the calendar's number and day where
/// the recorded calendar names it, the referto's own day otherwise.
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
        .map(|name| PlayerSeed {
            name: name.clone(),
            fitet_person_id: None,
            gender: genders.get(name).cloned(),
        })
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
