//! Points as unrounded f64 arithmetic, rounded once where storage and
//! presentation take them (docs/05-scoring-spec.md §9).

use serde::{Deserialize, Serialize};

/// The scale storage keeps a score at: ten-thousandths.
const STORED_SCALE: f64 = 10_000.0;

/// The ten-thousandths one tenth carries.
const TEN_THOUSANDTHS_PER_TENTH: i64 = 1_000;

/// One match score as an unrounded f64: the only arithmetic currency the
/// engine has.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Score(f64);

impl Score {
    /// Points from a finite value.
    pub fn points(value: f64) -> Option<Self> {
        value.is_finite().then_some(Self(value))
    }

    /// No points at all.
    pub fn zero() -> Self {
        Self(0.0)
    }

    /// The unrounded value.
    pub fn raw(self) -> f64 {
        self.0
    }

    /// Adds two scores, failing when the sum leaves the finite f64 range.
    pub fn checked_add(self, other: Self) -> Option<Self> {
        Self::points(self.0 + other.0)
    }

    /// The score storage keeps: four decimal places (spec §9).
    pub fn stored(self) -> StoredScore {
        StoredScore {
            ten_thousandths: rounded_units(self.0, STORED_SCALE),
        }
    }

    /// The score a client reads: storage's value rounded to one decimal
    /// place, half away from zero (spec §9).
    pub fn display(self) -> String {
        let tenths = rounded_quotient(self.stored().ten_thousandths(), TEN_THOUSANDTHS_PER_TENTH);
        format!("{}.{}", tenths / 10, (tenths % 10).abs())
    }
}

/// Points from a value the engine itself constructed, which cannot be
/// non-finite.
// why: the base-point tables are compile-time constants, so a score built from
// one never fails while the caller still reads as an exact value.
pub(crate) fn points(value: f64) -> Score {
    Score::points(value).expect("finite score")
}

/// A score the four decimal places storage keeps, as scaled integer units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StoredScore {
    ten_thousandths: i64,
}

impl StoredScore {
    /// The scaled integer units the score carries.
    pub fn ten_thousandths(self) -> i64 {
        self.ten_thousandths
    }
}

/// The exact four decimal places storage keeps, e.g. `33.2480`.
impl std::fmt::Display for StoredScore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}.{:04}",
            self.ten_thousandths / STORED_SCALE as i64,
            (self.ten_thousandths % STORED_SCALE as i64).abs()
        )
    }
}

/// Rounds a score to whole units of its scale, breaking a half away from zero.
// why: f64::round breaks a half away from zero, the tie rule the spec names, and
// scaling first keeps that rule exact at every place count.
fn rounded_units(value: f64, scale: f64) -> i64 {
    (value * scale).round() as i64
}

/// Divides two integers, breaking a half away from zero.
fn rounded_quotient(value: i64, divisor: i64) -> i64 {
    let (magnitude, sign) = if value < 0 {
        (value.unsigned_abs(), -1)
    } else {
        (value.unsigned_abs(), 1)
    };
    sign * ((magnitude + divisor.unsigned_abs() / 2) / divisor.unsigned_abs()) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_score_starts_unrounded() {
        let score = Score::points(33.248).expect("finite");
        assert_eq!(score.raw(), 33.248);
    }

    #[test]
    fn a_non_finite_value_is_not_points() {
        assert!(Score::points(f64::NAN).is_none());
        assert!(Score::points(f64::INFINITY).is_none());
        assert!(Score::points(f64::NEG_INFINITY).is_none());
    }

    #[test]
    fn adding_finite_scores_adds_and_reports_a_non_finite_sum() {
        let left = Score::points(9.5).expect("finite");
        let right = Score::points(18.625).expect("finite");
        assert_eq!(left.checked_add(right), Score::points(28.125));

        let largest = Score::points(f64::MAX).expect("finite");
        let half_of_largest = Score::points(f64::MAX / 2.0).expect("finite");
        assert!(largest.checked_add(half_of_largest).is_none());
    }

    #[test]
    fn storage_keeps_four_decimal_places() {
        assert_eq!(
            Score::points(33.248)
                .expect("finite")
                .stored()
                .ten_thousandths(),
            332_480
        );
        assert_eq!(
            Score::points(9.6)
                .expect("finite")
                .stored()
                .ten_thousandths(),
            96_000
        );
        assert_eq!(Score::zero().stored().ten_thousandths(), 0);
    }

    #[test]
    fn display_breaks_a_half_away_from_zero() {
        assert_eq!(Score::points(33.248).expect("finite").display(), "33.2");
        assert_eq!(Score::points(33.25).expect("finite").display(), "33.3");
        assert_eq!(Score::points(33.35).expect("finite").display(), "33.4");
        assert_eq!(Score::points(9.6).expect("finite").display(), "9.6");
        assert_eq!(Score::points(0.05).expect("finite").display(), "0.1");
        assert_eq!(Score::points(-9.65).expect("finite").display(), "-9.7");
    }

    #[test]
    fn a_stored_score_displays_the_same_value_it_was_rounded_from() {
        let score = Score::points(33.35).expect("finite");
        assert_eq!(score.stored().to_string(), "33.3500");
        assert_eq!(score.display(), "33.4");
        assert_eq!(
            Score::points(9.6).expect("finite").stored().to_string(),
            "9.6000"
        );
        assert_eq!(
            Score::points(-9.65).expect("finite").stored().to_string(),
            "-9.6500"
        );
        assert_eq!(Score::zero().stored().to_string(), "0.0000");
    }

    #[test]
    fn stored_scores_serialise_as_scaled_integers() {
        let stored = Score::points(33.248).expect("finite").stored();
        let json = serde_json::to_string(&stored).expect("serialize");
        assert_eq!(json, "332480");
        let back: StoredScore = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, stored);
    }

    #[test]
    fn stored_scores_order_by_their_value() {
        let low = Score::points(9.6).expect("finite").stored();
        let high = Score::points(33.2).expect("finite").stored();
        assert!(low < high);
        assert!(high > low);
    }
}
