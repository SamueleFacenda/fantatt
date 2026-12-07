//! The bracket parsers: a tabellone home and the section pages it links
//! become the canonical records of the model module. A section whose page
//! reports the completeness marker is refused with its counts, the way a
//! giornata referto is, so a partial bracket is never partially ingested
//! (docs/06-data-pipeline.md §3.4).

use scraper::ElementRef;
use scraper::node::Node;
use scraper::{Html, Selector};
use time::{Date, Month};

use super::error::BracketParseError;
use super::grid::{self, WideCell};
use super::model::{
    BracketPhase, BracketSet, Completeness, EliminationBracket, EliminationMatch, Entrant,
    FinalRow, Girone, GironeMatch, ParsedBracketSection, ParsedTabelloneHome, PlacementBranch,
    StandingRow, TabelloneEntry,
};
use crate::html::parse_page;
use crate::names::{collapse_whitespace, normalize_name};
use crate::uri::Uri;

/// The selector naming the tournament title of a tabellone home.
const TITLE: &str = "h1";

/// The selector naming the place and day line of a tabellone home.
const PLACE: &str = "h2";

/// The selector naming the gara and phase line of a section page.
const GARA: &str = "h3";

/// The selector naming the completeness marker a partial section prints.
const MARKER: &str = "h4";

/// The selector naming the section links of a tabellone home.
const SECTION_LINK: &str = "a";

/// The coordinates one section page carries in its file name:
/// `{idt}_{com}_home-{section}.html`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BracketCoordinates {
    /// The `{idt}_{com}` stem of the tabellone the section belongs to.
    pub tournament: String,
    /// The section code, e.g. `SXO51-0000` or `SMO56-0011-final`.
    pub section: String,
}

impl BracketCoordinates {
    /// Read the coordinates off a section page URI; none when the file name
    /// does not spell the tabellone layout.
    pub fn from_uri(uri: &Uri) -> Option<Self> {
        let file = uri.path().rsplit('/').next()?;
        let stem = file.strip_suffix(".html")?;
        let (tournament, rest) = stem.split_once("-S")?;
        Some(Self {
            tournament: tournament
                .strip_suffix("_home")
                .unwrap_or(tournament)
                .to_string(),
            section: format!("S{rest}"),
        })
    }
}

/// Parse one tabellone home: the tournament, its place and day, and every
/// section page it links, each with the completeness marker printed beside
/// it.
pub fn parse_tabellone_home(page: &[u8]) -> Result<ParsedTabelloneHome, BracketParseError> {
    let document = parse_page(page);
    let tournament = single_line(&document, TITLE, "the tournament title")?;
    let place_day = single_line(&document, PLACE, "the place and the day")?;
    let (place, day) = place_day
        .split_once(" - ")
        .ok_or(BracketParseError::MissingSelector {
            selector: PLACE,
            purpose: "the place and the day of the tournament",
        })?;
    Ok(ParsedTabelloneHome {
        tournament,
        place: place.to_string(),
        date: parse_day(day).ok_or_else(|| BracketParseError::MalformedDate {
            row: 0,
            text: day.to_string(),
        })?,
        sections: sections(&document)?,
    })
}

/// Parse one section page into its phase records. A page reporting the
/// completeness marker is refused with its counts.
pub fn parse_bracket_section(
    page: &[u8],
    coordinates: &BracketCoordinates,
) -> Result<ParsedBracketSection, BracketParseError> {
    let document = parse_page(page);
    refuse_partial(&document)?;
    let heading = single_line(&document, GARA, "the gara and its phase")?;
    let phase = phase_of(&heading, &grid::tables(&document))?;
    Ok(ParsedBracketSection {
        tournament: coordinates.tournament.clone(),
        section: coordinates.section.clone(),
        phase,
    })
}

/// The phase the heading names: `fase gironi`, `fase eliminatoria`, or a Top
/// AB page, which the first table's shape decides between the placement
/// bracket and the final classification.
fn phase_of(heading: &str, tables: &[grid::Table]) -> Result<BracketPhase, BracketParseError> {
    if heading.contains("gironi") {
        return Ok(BracketPhase::Gironi {
            gironi: gironi(tables)?,
        });
    }
    if heading.contains("eliminatoria") {
        return Ok(BracketPhase::Eliminatorie {
            brackets: eliminatorie(tables)?,
        });
    }
    if is_final_classification(tables) {
        return Ok(BracketPhase::FinalClassification {
            rows: final_rows(tables.first().map_or(&[][..], |table| &table.rows[..]))?,
        });
    }
    Ok(BracketPhase::Placement {
        branches: placement(tables)?,
    })
}

/// One girone under assembly: its number, the ties and the classification
/// the two tables of the page print.
type GironeSlot = (u32, Vec<GironeMatch>, Vec<StandingRow>);

/// The round-robin groups of a gironi page: one match table and one
/// classification table per girone, joined by the number they name.
fn gironi(tables: &[grid::Table]) -> Result<Vec<Girone>, BracketParseError> {
    let mut found: Vec<GironeSlot> = Vec::new();
    for table in tables {
        let header = table
            .rows
            .first()
            .map(|row| joined(row))
            .unwrap_or_default();
        let Some(number) = girone_number(&header) else {
            continue;
        };
        if header.contains("Incontri") {
            slot(&mut found, number).1 = girone_matches(&table.rows, number)?;
        } else {
            slot(&mut found, number).2 = standings(&table.rows, number)?;
        }
    }
    Ok(found.into_iter().map(Girone::from).collect())
}

impl Girone {
    fn from((number, matches, standings): GironeSlot) -> Self {
        Self {
            number,
            matches,
            standings,
        }
    }
}

fn slot(found: &mut Vec<GironeSlot>, number: u32) -> &mut GironeSlot {
    if let Some(index) = found
        .iter()
        .position(|(existing, _, _)| *existing == number)
    {
        return &mut found[index];
    }
    found.push((number, Vec::new(), Vec::new()));
    let last = found.len() - 1;
    &mut found[last]
}

/// The ties of one girone, in the order the page prints them.
fn girone_matches(
    rows: &[grid::GridRow],
    number: u32,
) -> Result<Vec<GironeMatch>, BracketParseError> {
    rows.iter()
        .skip(1)
        .enumerate()
        .map(|(index, row)| girone_match(row, GironeRow { number, index }))
        .collect()
}

fn girone_match(
    row: &[grid::GridCell],
    place: GironeRow,
) -> Result<GironeMatch, BracketParseError> {
    let cells: Vec<&str> = row.iter().map(|cell| cell.text.as_str()).collect();
    let [player_a, player_b, score, sets] = cells.as_slice() else {
        return Err(BracketParseError::MissingSelector {
            selector: "td",
            purpose: "the two players, the score, and the sets of a girone tie",
        });
    };
    Ok(GironeMatch {
        player_a: named(place, player_a, "home")?,
        player_b: named(place, player_b, "away")?,
        sets_won: parse_score(score),
        sets: parse_set_pairs(sets, place)?,
    })
}

/// Where one row of a girone table sits: the group and the row.
#[derive(Clone, Copy)]
struct GironeRow {
    number: u32,
    index: usize,
}

fn named(place: GironeRow, text: &str, side: &'static str) -> Result<String, BracketParseError> {
    let collapsed = collapse_whitespace(text);
    if collapsed.is_empty() {
        return Err(BracketParseError::EmptyPlayer {
            girone: place.number,
            row: place.index,
            side,
        });
    }
    Ok(normalize_name(&collapsed))
}

/// The classification rows of one girone.
fn standings(
    rows: &[Vec<grid::GridCell>],
    number: u32,
) -> Result<Vec<StandingRow>, BracketParseError> {
    rows.iter()
        .skip(1)
        .enumerate()
        .map(|(index, row)| standing(row, number, index))
        .collect()
}

fn standing(
    row: &[grid::GridCell],
    number: u32,
    index: usize,
) -> Result<StandingRow, BracketParseError> {
    let cells: Vec<&str> = row.iter().map(|cell| cell.text.as_str()).collect();
    let [rank, player, points, played, wins, losses] = cells.as_slice() else {
        return Err(BracketParseError::MalformedStanding {
            girone: number,
            row: index,
            text: joined(row),
        });
    };
    Ok(StandingRow {
        rank: number_of(rank, number, index)?,
        player: normalize_name(collapse_whitespace(player).as_str()),
        points: number_of(points, number, index)?,
        played: number_of(played, number, index)?,
        wins: number_of(wins, number, index)?,
        losses: number_of(losses, number, index)?,
    })
}

fn number_of(text: &str, number: u32, index: usize) -> Result<u32, BracketParseError> {
    text.trim()
        .parse()
        .map_err(|_| BracketParseError::MalformedStanding {
            girone: number,
            row: index,
            text: text.to_string(),
        })
}

/// The elimination tables of a section page, each with its ties.
fn eliminatorie(tables: &[grid::Table]) -> Result<Vec<EliminationBracket>, BracketParseError> {
    tables.iter().map(elimination_bracket).collect()
}

fn elimination_bracket(table: &grid::Table) -> Result<EliminationBracket, BracketParseError> {
    let label = table
        .blocks()
        .into_iter()
        .next()
        .map(|block| block.label)
        .unwrap_or_default();
    Ok(EliminationBracket {
        label,
        matches: row_matches(&table.rows)?,
    })
}

/// The Top AB placement branches of a section page.
fn placement(tables: &[grid::Table]) -> Result<Vec<PlacementBranch>, BracketParseError> {
    let table = tables.first().ok_or(BracketParseError::MissingSelector {
        selector: "table",
        purpose: "the placement bracket",
    })?;
    table
        .blocks()
        .iter()
        .map(|block| {
            Ok(PlacementBranch {
                label: block.label.clone(),
                matches: row_matches(&block.rows)?,
            })
        })
        .collect()
}

/// Every tie one set of grid rows decides, read round by round: the two
/// entrants of a wide cell are the winners of the two halves of its span in
/// the round before, which for the first round are the entrants themselves.
fn row_matches(rows: &[grid::GridRow]) -> Result<Vec<EliminationMatch>, BracketParseError> {
    let mut wide = grid::matches(rows);
    // why: the page prints one row per seed, so the round a tie belongs to
    // reads in row order only after a sort by round
    wide.sort_by_key(|cell| (cell.round, cell.first_row));
    wide.iter().map(|cell| tie(rows, cell)).collect()
}

fn tie(rows: &[grid::GridRow], wide: &WideCell) -> Result<EliminationMatch, BracketParseError> {
    let half = wide.entrants / 2;
    let previous = grid::previous_column(rows, wide.column);
    let player_a = previous.and_then(|column| grid::cell_at(rows, column, wide.first_row));
    let player_b = previous.and_then(|column| grid::cell_at(rows, column, wide.first_row + half));
    let (winner_text, sets_text) = split_wide(wide);
    Ok(EliminationMatch {
        round: wide.round,
        player_a: player_a.as_ref().and_then(|cell| entrant(&cell.text)),
        player_b: player_b.as_ref().and_then(|cell| entrant(&cell.text)),
        winner: entrant(winner_text),
        sets: parse_bracket_sets(sets_text),
        retired: sets_text.contains("(R)"),
    })
}

/// A wide cell runs the winner and the set points together after the code,
/// so the split is the last parenthesis group that holds the code the
/// portal prints in digits; a trailing `(R)` marker stays in the set points.
fn split_wide(wide: &WideCell) -> (&str, &str) {
    let text = wide.text.as_str();
    let mut close = text.rfind(')');
    while let Some(found) = close {
        let open = text[..found].rfind('(');
        let code = open.map(|open| &text[open + 1..found]).unwrap_or("");
        if !code.is_empty() && code.bytes().all(|byte| byte.is_ascii_digit()) {
            return (&text[..=found], &text[found + 1..]);
        }
        close = open.and_then(|open| text[..open].rfind(')'));
    }
    (text, "")
}

/// An entrant the page names: `Name (code)`, a bye marker, or an unplayed
/// place. The code the parenthesis carries closes the name, so the set
/// points a winner cell prints after it are discarded.
fn entrant(text: &str) -> Option<Entrant> {
    let text = collapse_whitespace(text);
    if text == "< X >" || text == "-" || text.is_empty() {
        return None;
    }
    let open = text.rfind('(')?;
    let close = text.rfind(')')?;
    let name = normalize_name(text[..open].trim());
    let code = text[open + 1..close].trim();
    Some(Entrant {
        name,
        code: (!code.is_empty()).then(|| code.to_string()),
    })
}

/// The set points a wide cell prints: the winner's points per set, a minus
/// prefix marking a set the winner lost, and `(R)` the retired marker.
fn parse_bracket_sets(text: &str) -> Vec<BracketSet> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    text.split(',')
        .filter(|token| !token.trim().is_empty())
        .map(parse_bracket_set)
        .collect()
}

fn parse_bracket_set(token: &str) -> BracketSet {
    let points = token
        .trim()
        .strip_suffix("(R)")
        .unwrap_or(token.trim())
        .trim();
    if points.is_empty() {
        return BracketSet {
            points: 0,
            won: false,
        };
    }
    let won = !points.starts_with('-');
    BracketSet {
        points: points.trim_start_matches('-').parse().unwrap_or(0),
        won,
    }
}

/// The score cell of a girone tie: `N-M`, or none when the tie is unplayed.
fn parse_score(text: &str) -> Option<(u8, u8)> {
    let collapsed = collapse_whitespace(text);
    let (home, away) = collapsed.split_once('-')?;
    Some((home.trim().parse().ok()?, away.trim().parse().ok()?))
}

/// The set pairs a girone tie prints: `11-13, 10-12, …`. A marker the page
/// prints instead of the sets — `[gioc.2 assente]`, `[gioc.1 ritirato]` — is
/// a walkover to the other side, recorded as three sets to love.
fn parse_set_pairs(text: &str, place: GironeRow) -> Result<Vec<(u8, u8)>, BracketParseError> {
    let text = collapse_whitespace(text);
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(sets) = walkover_sets(&text, place)? {
        return Ok(sets);
    }
    text.split(',')
        .map(|pair| {
            let (home, away) = pair.split_once('-').ok_or_else(|| malformed(place, pair))?;
            Ok((
                home.trim().parse().map_err(|_| malformed(place, pair))?,
                away.trim().parse().map_err(|_| malformed(place, pair))?,
            ))
        })
        .collect()
}

/// The walkover a marker records: the side it names scores nothing.
fn walkover_sets(text: &str, place: GironeRow) -> Result<Option<Vec<(u8, u8)>>, BracketParseError> {
    let inner = match text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        Some(inner) => inner,
        None => return Ok(None),
    };
    let mut fields = inner.split_whitespace();
    let (Some(player), Some(marker)) = (fields.next(), fields.next()) else {
        return Err(malformed(place, text));
    };
    let side: Option<u8> = player
        .strip_prefix("gioc.")
        .and_then(|number| number.parse().ok());
    match (side, marker) {
        (Some(1), "assente" | "ritirato") => Ok(Some(vec![(0, 11), (0, 11), (0, 11)])),
        (Some(2), "assente" | "ritirato") => Ok(Some(vec![(11, 0), (11, 0), (11, 0)])),
        _ => Err(malformed(place, text)),
    }
}

fn malformed(place: GironeRow, text: &str) -> BracketParseError {
    BracketParseError::MalformedScore {
        girone: place.number,
        row: place.index,
        text: text.to_string(),
    }
}

/// The final classification rows of a Top AB page.
fn final_rows(rows: &[Vec<grid::GridCell>]) -> Result<Vec<FinalRow>, BracketParseError> {
    rows.iter().skip(1).map(|row| final_row(row)).collect()
}

fn final_row(row: &[grid::GridCell]) -> Result<FinalRow, BracketParseError> {
    let cells: Vec<&str> = row.iter().map(|cell| cell.text.as_str()).collect();
    let [rank, player] = cells.as_slice() else {
        return Err(BracketParseError::MalformedStanding {
            girone: 0,
            row: 0,
            text: joined(row),
        });
    };
    Ok(FinalRow {
        rank: rank.trim().parse().unwrap_or(0),
        player: normalize_name(collapse_whitespace(player).as_str()),
    })
}

/// The sections a tabellone home links, in the order it prints them.
fn sections(document: &Html) -> Result<Vec<TabelloneEntry>, BracketParseError> {
    let selector = Selector::parse(SECTION_LINK).expect("link selector");
    document
        .select(&selector)
        .filter(|link| {
            link.value()
                .attr("href")
                .is_some_and(|href| href.contains("_home-S"))
        })
        .enumerate()
        .map(|(position, link)| section(position, link))
        .collect()
}

fn section(position: usize, link: ElementRef<'_>) -> Result<TabelloneEntry, BracketParseError> {
    let href = link
        .value()
        .attr("href")
        .ok_or(BracketParseError::MissingHref { position })?;
    Ok(TabelloneEntry {
        href: href.to_string(),
        label: collapse_whitespace(&link.text().collect::<String>()),
        completeness: completeness_of(&following_text(link)),
    })
}

/// The text between one section link and the line break after it: the portal
/// prints the completeness marker there.
fn following_text(link: ElementRef<'_>) -> String {
    let mut text = String::new();
    for sibling in link.next_siblings() {
        match sibling.value() {
            Node::Text(text_node) => text.push_str(text_node),
            Node::Element(element) if element.name.local.to_string() == "br" => break,
            Node::Element(_) => {
                if let Some(element) = ElementRef::wrap(sibling) {
                    text.push_str(&element.text().collect::<String>());
                }
            }
            _ => {}
        }
    }
    text
}

/// The completeness a text carries, when it prints the marker.
fn completeness_of(text: &str) -> Option<Completeness> {
    let (_, rest) = text.split_once("disputati")?;
    let counts = rest.split(',').next()?;
    let counts = counts
        .trim()
        .trim_matches(|c: char| c == '(' || c == ')' || c == ' ');
    let (played, total) = counts.split_once('/')?;
    Some(Completeness {
        played: played.trim().parse().ok()?,
        total: total.trim().parse().ok()?,
    })
}

/// True when the page reports itself incomplete: a partial bracket is
/// refused rather than partially ingested.
fn refuse_partial(document: &Html) -> Result<(), BracketParseError> {
    let selector = Selector::parse(MARKER).expect("marker selector");
    let marker = document
        .select(&selector)
        .map(|element| collapse_whitespace(&element.text().collect::<String>()))
        .find(|text| completeness_of(text).is_some());
    match marker.and_then(|text| completeness_of(&text)) {
        Some(completeness) => Err(BracketParseError::PartialBracket {
            played: completeness.played,
            total: completeness.total,
        }),
        None => Ok(()),
    }
}

/// True when the first table of the page prints a final classification
/// rather than a placement bracket.
fn is_final_classification(tables: &[grid::Table]) -> bool {
    tables
        .first()
        .and_then(|table| table.rows.first())
        .map(|row| joined(row).contains("Classifica finale"))
        .unwrap_or(false)
}

/// The single line one selected element prints, collapsed.
fn single_line(
    document: &Html,
    selector: &'static str,
    purpose: &'static str,
) -> Result<String, BracketParseError> {
    let parsed = Selector::parse(selector).expect("static selector");
    document
        .select(&parsed)
        .map(|element| collapse_whitespace(&element.text().collect::<String>()))
        .find(|text| !text.is_empty())
        .ok_or(BracketParseError::MissingSelector { selector, purpose })
}

/// The text of one grid row, joined the way the page reads.
fn joined(row: &[grid::GridCell]) -> String {
    row.iter()
        .map(|cell| cell.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The girone number a table header names.
fn girone_number(header: &str) -> Option<u32> {
    let (_, rest) = header.split_once("girone ")?;
    let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
    number.parse().ok()
}

/// One day as the portal prints it: `dd/mm/yyyy`, or the range
/// `dd-dd/mm/yyyy`, whose first day is the day of record.
fn parse_day(text: &str) -> Option<Date> {
    let mut fields = text.trim().split('/');
    let (Some(day), Some(month), Some(year)) = (fields.next(), fields.next(), fields.next()) else {
        return None;
    };
    let day = day.split('-').next()?;
    let (Ok(day), Ok(month), Ok(year)) =
        (day.parse::<u8>(), month.parse::<u8>(), year.parse::<i32>())
    else {
        return None;
    };
    Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()
}
#[cfg(test)]
mod tests {
    use super::*;
    use time::Month;

    fn day() -> Date {
        Date::from_calendar_date(2026, Month::September, 19).expect("a calendar day")
    }

    fn section() -> BracketCoordinates {
        BracketCoordinates {
            tournament: "1_6".to_string(),
            section: "SXO51-0000".to_string(),
        }
    }

    fn uri(input: &str) -> Uri {
        Uri::parse(input).expect("url")
    }

    /// A tabellone home as the portal prints it: one complete section and one
    /// partial, the marker the page prints beside the partial link.
    const HOME: &[u8] = br#"<html><body>
    <h1><font face="Arial">Torneo Open Trentino</font></h1>
    <h2><font face="Arial">Trento - 19/09/2026</font></h2>
    <h3><font face="Arial">Lista gare</font></h3>
    <a href="1_6_home-SXO51-0000.html">Singolo M/F Open2 - gironi</a><br>
    <a href="1_6_home-SXO51-0001.html">Singolo M/F Open2 - eliminatoria diretta</a>&nbsp&nbsp&nbsp(incontri disputati <font color='red'>31/46</font>, completezza: <font color='red'>67.4%</font>)<br>
    </body></html>"#;

    /// A gironi section: one girone's ties and its classification, with a
    /// walkover marker in the sets cell.
    const GIRONI: &[u8] = br#"<html><body>
    <h3>Singolo M/F Open2 - fase gironi</h3>
    <table border='black'><tr bgcolor='silver'>
    <td colspan='2' align='center'>Incontri girone 1</td>
    <td colspan='2' align='center'>Risultati</td></tr>
    <tr><td>&nbsp;Rossi Mario</td><td>&nbsp;Bianchi Luca</td>
    <td align='center'>3-0</td><td>&nbsp;11-9, 11-8, 11-6</td></tr>
    <tr><td>&nbsp;Verdi Anna</td><td>&nbsp;Neri Paola</td>
    <td align='center'>3-0</td><td>&nbsp;[gioc.2 assente]</td></tr>
    </table><br>
    <table border='black'><tr bgcolor='silver'>
    <td colspan='2' align='center'>Classifica girone 1</td>
    <td align='center'>PTS</td><td align='center'>G</td>
    <td align='center'>V</td><td align='center'>P</td></tr>
    <tr><td align='center'>1</td><td>&nbsp;Rossi Mario</td>
    <td align='center'>2</td><td align='center'>1</td>
    <td align='center'>1</td><td align='center'>0</td></tr>
    </table>
    </body></html>"#;

    /// An eliminatoria section: a bye, a decided tie, and the marker that
    /// refuses the page.
    const ELIMINATORIE: &[u8] = br#"<html><body>
    <h3>Singolo M/F Open2 - fase eliminatoria</h3>
    <table border="1"><tbody>
    <tr><td width="100">Rossi Mario (1)</td>
    <td rowspan="2" width="100">Rossi Mario (1)<br>11,9</td></tr>
    <tr><td width="100">< X ></td></tr>
    <tr><td width="100">Bianchi Luca (2)</td>
    <td rowspan="2" width="100">Bianchi Luca (2)<br>6,-11,7,5</td></tr>
    <tr><td width="100">Verdi Anna (3)</td></tr>
    </tbody></table>
    </body></html>"#;

    #[test]
    fn a_tabellone_home_parses_its_identity_and_sections() {
        let parsed = parse_tabellone_home(HOME).expect("home parses");
        assert_eq!(parsed.tournament, "Torneo Open Trentino");
        assert_eq!(parsed.place, "Trento");
        assert_eq!(parsed.date, day());
        assert_eq!(parsed.sections.len(), 2);
        let first = &parsed.sections[0];
        assert_eq!(first.href, "1_6_home-SXO51-0000.html");
        assert_eq!(first.label, "Singolo M/F Open2 - gironi");
        assert_eq!(first.completeness, None);
        let partial = &parsed.sections[1];
        let completeness = partial.completeness.expect("marker");
        assert!(completeness.is_partial());
        assert_eq!(completeness.played, 31);
        assert_eq!(completeness.total, 46);
    }

    #[test]
    fn a_gironi_page_parses_its_ties_and_its_classification() {
        let parsed = parse_bracket_section(GIRONI, &section()).expect("gironi parse");
        let BracketPhase::Gironi { gironi } = parsed.phase else {
            panic!("a gironi page carries its groups");
        };
        assert_eq!(gironi.len(), 1);
        let girone = &gironi[0];
        assert_eq!(girone.number, 1);
        assert_eq!(girone.matches.len(), 2);
        let decided = &girone.matches[0];
        assert_eq!(decided.player_a, "Rossi Mario");
        assert_eq!(decided.sets_won, Some((3, 0)));
        assert_eq!(decided.sets, vec![(11, 9), (11, 8), (11, 6)]);
        let walkover = &girone.matches[1];
        assert_eq!(walkover.sets_won, Some((3, 0)));
        assert_eq!(walkover.sets, vec![(11, 0), (11, 0), (11, 0)]);
        assert_eq!(girone.standings.len(), 1);
        let row = &girone.standings[0];
        assert_eq!(row.rank, 1);
        assert_eq!(row.player, "Rossi Mario");
        assert_eq!(row.points, 2);
    }

    #[test]
    fn an_eliminatoria_page_parses_one_tie_per_wide_cell() {
        let parsed = parse_bracket_section(ELIMINATORIE, &section()).expect("eliminatoria parse");
        let BracketPhase::Eliminatorie { brackets } = parsed.phase else {
            panic!("an eliminatoria page carries its brackets");
        };
        assert_eq!(brackets.len(), 1);
        let matches = &brackets[0].matches;
        assert_eq!(matches.len(), 2);
        assert_bye_tie(&matches[0]);
        assert_decided_tie(&matches[1]);
    }

    /// A first-round tie a bye advances: the bye is no entrant, and the
    /// winner the cell names carries the points beside its name.
    fn assert_bye_tie(tie: &EliminationMatch) {
        assert_eq!(tie.round, 1);
        let player_a = tie.player_a.as_ref().expect("the seed");
        assert_eq!(player_a.name, "Rossi Mario");
        assert_eq!(player_a.code.as_deref(), Some("1"));
        assert!(tie.player_b.is_none(), "a bye is no entrant");
        let winner = tie.winner.as_ref().expect("the winner");
        assert_eq!(winner.name, "Rossi Mario");
        assert_eq!(tie.sets.len(), 2);
        assert!(tie.sets.iter().all(|set| set.won));
    }

    /// A decided tie: both entrants the two halves of its span point at, the
    /// winner it names, and the sets a minus prefix marks lost.
    fn assert_decided_tie(tie: &EliminationMatch) {
        let player_a = tie.player_a.as_ref().expect("the first seed");
        let player_b = tie.player_b.as_ref().expect("the second seed");
        assert_eq!(player_a.name, "Bianchi Luca");
        assert_eq!(player_b.name, "Verdi Anna");
        let winner = tie.winner.as_ref().expect("the winner");
        assert_eq!(winner.name, "Bianchi Luca");
        assert_eq!(tie.sets.len(), 4);
        assert_eq!(tie.sets[1].points, 11);
        assert!(!tie.sets[1].won);
    }

    #[test]
    fn a_section_that_reports_its_marker_is_refused() {
        let text = String::from_utf8_lossy(ELIMINATORIE).replace(
            "fase eliminatoria",
            "fase eliminatoria</h3><h4>(incontri disputati 31/46, completezza: 67.4%)",
        );
        let error =
            parse_bracket_section(text.as_bytes(), &section()).expect_err("partial bracket");
        assert!(
            matches!(
                error,
                BracketParseError::PartialBracket {
                    played: 31,
                    total: 46
                }
            ),
            "{error}"
        );
    }

    #[test]
    fn a_day_range_parses_its_first_day() {
        let first = Date::from_calendar_date(2026, Month::September, 4).expect("a calendar day");
        assert_eq!(parse_day("04-05/09/2026"), Some(first));
        assert_eq!(parse_day("19/09/2026"), Some(day()));
        assert_eq!(parse_day("19 settembre"), None);
    }

    #[test]
    fn the_coordinates_read_the_tournament_and_section_off_the_uri() {
        let coordinates = BracketCoordinates::from_uri(&uri(
            "https://portale.fitet.org/risultati/tornei/tabelloni/935_30_home-SMO56-0011-final.html",
        ))
        .expect("coordinates");
        assert_eq!(coordinates.tournament, "935_30");
        assert_eq!(coordinates.section, "SMO56-0011-final");
        assert!(
            BracketCoordinates::from_uri(&uri(
                "https://portale.fitet.org/risultati/tornei/elenco_gare.php?IDT=1&COM=6"
            ))
            .is_none()
        );
    }
}
