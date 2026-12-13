//! The first matchday of each calendar year contributes nothing
//! (docs/05-scoring-spec.md §7).

use time::Date;

/// Whether a matchday's date is the first one played in its calendar year.
///
/// The dates the season already played decide it, so a matchday is the first
/// of its year when no earlier date shares that calendar year.
// why: the spec excludes the year's opening week league assignment is unknown
// for, which the calendar expresses as the first matchday the season played
// rather than a numbered ISO week.
pub fn is_first_matchday_of_year(matchday: Date, played_before: &[Date]) -> bool {
    !played_before
        .iter()
        .any(|day| day.year() == matchday.year() && *day < matchday)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Month;

    fn day(year: i32, month: Month, day: u8) -> Date {
        Date::from_calendar_date(year, month, day).expect("valid date")
    }

    #[test]
    fn the_earliest_matchday_of_a_year_is_its_first() {
        assert!(is_first_matchday_of_year(
            day(2026, Month::September, 26),
            &[]
        ));
        assert!(is_first_matchday_of_year(
            day(2026, Month::September, 26),
            &[day(2027, Month::January, 10)]
        ));
        assert!(!is_first_matchday_of_year(
            day(2026, Month::September, 26),
            &[day(2026, Month::January, 10)]
        ));
    }

    #[test]
    fn a_mid_year_matchday_is_not_the_first_of_its_year() {
        assert!(!is_first_matchday_of_year(
            day(2026, Month::September, 26),
            &[day(2026, Month::January, 10), day(2026, Month::May, 2)]
        ));
    }

    #[test]
    fn a_new_years_matchday_is_the_first_of_its_own_year() {
        assert!(is_first_matchday_of_year(
            day(2027, Month::January, 10),
            &[day(2026, Month::January, 10), day(2026, Month::May, 2)]
        ));
    }

    #[test]
    fn two_matchdays_on_the_same_day_are_both_the_first() {
        assert!(is_first_matchday_of_year(
            day(2026, Month::September, 26),
            &[day(2026, Month::September, 26)]
        ));
    }
}
