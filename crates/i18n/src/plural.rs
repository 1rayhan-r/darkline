//! CLDR's cardinal plural rules for the shipped languages, for whole numbers (counts of pages,
//! matches, changes): <https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html>.

/// A language's rule. Each gives a category index: 0 zero, 1 one, 2 two, 3 few, 4 many, 5 other.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Rule {
    /// 1 is one (English, German, Turkish).
    One,
    /// 0 and 1 are one (Hindi).
    ZeroOne,
    /// 1 is one, a whole number of millions many (Spanish, Italian).
    OneMany,
    /// 0 and 1 are one, a whole number of millions many (French, Brazilian Portuguese).
    ZeroOneMany,
    /// Russian: 1, 21, 31… one; 2–4, 22–24… few; the rest many.
    Russian,
    /// Arabic: zero, one, two; 3–10 few and 11–99 many (by the last two digits); the rest other.
    Arabic,
    /// One form for every number (Chinese, Japanese, Korean, Indonesian).
    Other,
}

const ZERO: usize = 0;
const ONE: usize = 1;
const TWO: usize = 2;
const FEW: usize = 3;
const MANY: usize = 4;
const OTHER: usize = 5;

impl Rule {
    pub(crate) fn category(self, n: u64) -> usize {
        let millions = n != 0 && n.is_multiple_of(1_000_000);
        match self {
            Rule::One => if n == 1 { ONE } else { OTHER },
            Rule::ZeroOne => if n <= 1 { ONE } else { OTHER },
            Rule::OneMany => match n {
                1 => ONE,
                _ if millions => MANY,
                _ => OTHER,
            },
            Rule::ZeroOneMany => match n {
                0 | 1 => ONE,
                _ if millions => MANY,
                _ => OTHER,
            },
            Rule::Russian => match (n % 10, n % 100) {
                (1, r) if r != 11 => ONE,
                (2..=4, r) if !(12..=14).contains(&r) => FEW,
                _ => MANY,
            },
            Rule::Arabic => match (n, n % 100) {
                (0, _) => ZERO,
                (1, _) => ONE,
                (2, _) => TWO,
                (_, 3..=10) => FEW,
                (_, 11..=99) => MANY,
                _ => OTHER,
            },
            Rule::Other => OTHER,
        }
    }
}
