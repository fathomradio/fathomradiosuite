//! Catalog numbers above 99,999, which TLE lines write with a letter.

use fathomsatellite_core::import_tle;

/// The ISS lines of 2008 with another catalog number. A letter counts as
/// nothing in the check digit at the end.
fn lines(number: &str) -> String {
    let with_check = |line: &str| {
        let line = line.replace("25544", number);
        let sum: u32 = line
            .chars()
            .map(|c| {
                if c == '-' {
                    1
                } else {
                    c.to_digit(10).unwrap_or(0)
                }
            })
            .sum();
        format!("{line}{}", sum % 10)
    };
    [
        with_check("1 25544U 98067A   08264.51782528 -.00002182  00000-0 -11606-4 0  292"),
        with_check("2 25544  51.6416 247.4627 0006703 130.5360 325.0288 15.7212539156353"),
    ]
    .join("\n")
}

#[test]
fn a_letter_stands_for_the_first_two_digits() {
    for (written, number) in [
        ("25544", 25_544),
        ("A0000", 100_000),
        ("H9999", 179_999),
        ("J0000", 180_000),
        ("P0000", 230_000),
        ("Z9999", 339_999),
    ] {
        let import = import_tle(&lines(written), "test", 0);
        assert!(
            import.rejected.is_empty(),
            "{written}: {:?}",
            import.rejected
        );
        assert_eq!(import.sets[0].catalog_id(), number, "{written}");
    }
}

#[test]
fn letters_that_look_like_digits_are_refused() {
    for written in ["I0000", "O0000", "a0000"] {
        let import = import_tle(&lines(written), "test", 0);
        assert!(import.sets.is_empty(), "{written}");
        assert_eq!(import.rejected.len(), 1);
    }
}
