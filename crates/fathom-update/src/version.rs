//! Version numbers as Semantic Versioning 2.0.0 orders them (semver.org).

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

/// `1.4.0` or `1.4.0-test.2`. Build metadata after `+` is dropped, since it
/// does not count for the order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    numbers: [u64; 3],
    /// The parts after `-`. Empty for a finished version.
    pre: Vec<String>,
}

impl Version {
    /// Made for testing: it comes before the finished version of its number.
    #[must_use]
    pub fn is_test(&self) -> bool {
        !self.pre.is_empty()
    }
}

/// No leading zeros, as the specification asks.
fn number(text: &str) -> Option<u64> {
    let fine = text.bytes().all(|b| b.is_ascii_digit()) && (text == "0" || !text.starts_with('0'));
    if fine {
        text.parse().ok()
    } else {
        None
    }
}

impl FromStr for Version {
    type Err = String;

    /// A leading `v`, as in a tag, is allowed.
    fn from_str(text: &str) -> Result<Self, String> {
        let bad = || format!("{text} is not a version");
        let rest = text.strip_prefix('v').unwrap_or(text);
        let rest = rest.split_once('+').map_or(rest, |(before, _)| before);
        let (main, pre) = match rest.split_once('-') {
            Some((main, pre)) => (main, pre.split('.').map(String::from).collect()),
            None => (rest, Vec::new()),
        };
        let word = |p: &String| {
            let digits = p.bytes().all(|b| b.is_ascii_digit());
            !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && (!digits || number(p).is_some())
        };
        if text.len() > 100 || !pre.iter().all(word) {
            return Err(bad());
        }
        let numbers: Option<Vec<u64>> = main.split('.').map(number).collect();
        let numbers = numbers.and_then(|n| n.try_into().ok()).ok_or_else(bad)?;
        Ok(Self { numbers, pre })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(f, "{major}.{minor}.{patch}")?;
        if self.is_test() {
            write!(f, "-{}", self.pre.join("."))?;
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let parts = || {
            let mut pairs = self.pre.iter().zip(&other.pre);
            let first = pairs.find_map(|(a, b)| {
                let order = match (number(a), number(b)) {
                    (Some(a), Some(b)) => a.cmp(&b),
                    // Numbers come before words.
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => a.cmp(b),
                };
                (order != Ordering::Equal).then_some(order)
            });
            first.unwrap_or_else(|| self.pre.len().cmp(&other.pre.len()))
        };
        self.numbers
            .cmp(&other.numbers)
            .then_with(|| match (self.is_test(), other.is_test()) {
                (true, true) => parts(),
                // A finished version comes after its test versions.
                (mine, theirs) => theirs.cmp(&mine),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn the_order_is_the_one_of_the_specification() {
        // The example in section 11.
        let all = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "2.0.0",
            "2.1.0",
            "2.1.1",
        ];
        for pair in all.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{pair:?}");
        }
        assert_eq!(v("v1.2.3+build.5"), v("1.2.3"));
    }

    #[test]
    fn what_is_no_version_is_refused() {
        for bad in [
            "",
            "v",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.2.x",
            "1.2.3-",
            "1.2.3-a..b",
            "1.2.3-01",
            "nightly",
        ] {
            assert!(bad.parse::<Version>().is_err(), "{bad}");
        }
        assert_eq!(v("v1.2.3-test.4").to_string(), "1.2.3-test.4");
        assert!(v("1.2.3-test.4").is_test() && !v("1.2.3").is_test());
    }
}
