//! Guesses for a new recording's details, read from its file name (1.1.1
//! `ui/import_sheet.py` `date_in_name` and `ImportSheet.set_path`).
//!
//! The import sheet fills its fields with these and the person can change
//! them before anything is saved.

use crate::metadata::{SermonMetadata, is_iso_date};
use crate::names::split_suffix;

/// The title 1.1.1 suggests for a recording called `file_name` (the last
/// path component): the name without its extension, with underscores as
/// spaces. Cut to the longest title the details allow.
///
/// `Sunday_service.mp4` gives `Sunday service`; `.mp4` gives `.mp4`, as
/// Python's `Path.stem` does.
#[must_use]
pub fn title_from_name(file_name: &str) -> String {
    let (stem, _) = split_suffix(file_name);
    let title = stem.replace('_', " ");
    let title = title.trim();
    title.chars().take(SermonMetadata::MAX_CHARS).collect()
}

/// A service date written in a file name, as `YYYY-MM-DD`: four digits for
/// the year, then two for the month and two for the day, each pair after an
/// optional `-`, `_`, `.` or space, with no digit just before or after.
/// The first such date that is a real day wins; `IMG_2041.MOV` has none.
///
/// This is 1.1.1's pattern,
/// `(?<!\d)(\d{4})[-_. ]?(\d{2})[-_. ]?(\d{2})(?!\d)`, searched left to
/// right without overlaps. Only the digits 0 to 9 count; Python's `\d` also
/// takes digits from other scripts, which no recorder writes.
#[must_use]
pub fn date_in_name(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    let separator = |i: usize| matches!(bytes.get(i), Some(b'-' | b'_' | b'.' | b' '));
    let digits = |from: usize, n: usize| (from..from + n).all(digit);
    let mut i = 0;
    while i + 8 <= bytes.len() {
        if (i > 0 && digit(i - 1)) || !digits(i, 4) {
            i += 1;
            continue;
        }
        let mut at = i + 4;
        if separator(at) {
            at += 1;
        }
        if !digits(at, 2) {
            i += 1;
            continue;
        }
        let month = at;
        at += 2;
        if separator(at) {
            at += 1;
        }
        if !digits(at, 2) || digit(at + 2) {
            i += 1;
            continue;
        }
        let day = at;
        let end = at + 2;
        // Only ASCII digits were matched, so these slices are on character
        // boundaries.
        let text = format!(
            "{}-{}-{}",
            &name[i..i + 4],
            &name[month..month + 2],
            &name[day..day + 2]
        );
        if is_iso_date(&text) {
            return Some(text);
        }
        // Not a real day: carry on after it, as `re.finditer` does.
        i = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 1.1.1 tests (`tests/test_ui_recordings.py`).
    #[test]
    fn dates_as_in_1_1_1() {
        assert_eq!(
            date_in_name("Service_20261025_final.mp4").as_deref(),
            Some("2026-10-25")
        );
        assert_eq!(date_in_name("IMG_2041.MOV"), None);
        assert_eq!(
            date_in_name("Service-2026-10-25.mp4").as_deref(),
            Some("2026-10-25")
        );
    }

    #[test]
    fn every_separator_is_accepted() {
        for name in [
            "2026-11-29 Morning.mp4",
            "2026_11_29.wav",
            "2026.11.29.mp3",
            "2026 11 29.flac",
            "20261129.mkv",
            "2026-1129.mov",
            "202611-29.m4a",
        ] {
            assert_eq!(date_in_name(name).as_deref(), Some("2026-11-29"), "{name}");
        }
    }

    #[test]
    fn digits_either_side_spoil_a_date() {
        assert_eq!(date_in_name("120261129.mp4"), None);
        assert_eq!(date_in_name("202611290.mp4"), None);
        assert_eq!(date_in_name("2026--11-29.mp4"), None);
        assert_eq!(date_in_name("2026-11-2.mp4"), None);
        assert_eq!(date_in_name(""), None);
        assert_eq!(date_in_name("2026112"), None);
    }

    #[test]
    fn the_first_real_day_wins() {
        // 2026-13-01 is no day; the search carries on after it.
        assert_eq!(
            date_in_name("2026-13-01 then 2026-02-03.mp4").as_deref(),
            Some("2026-02-03")
        );
        assert_eq!(date_in_name("2023-02-29.mp4"), None);
        assert_eq!(
            date_in_name("2024-02-29.mp4").as_deref(),
            Some("2024-02-29")
        );
        assert_eq!(date_in_name("0000-01-01.mp4"), None);
        assert_eq!(
            date_in_name("2026-10-25 and 2026-11-01.mp4").as_deref(),
            Some("2026-10-25")
        );
        // Python's finditer starts again after a refused match, so the
        // date hiding in its tail is not found.
        assert_eq!(date_in_name("20261301 01.mp4"), None);
    }

    #[test]
    fn dates_next_to_other_writing() {
        assert_eq!(
            date_in_name("Église 2026-11-29 matin.mp4").as_deref(),
            Some("2026-11-29")
        );
        assert_eq!(
            date_in_name("service2026-11-29.mp4").as_deref(),
            Some("2026-11-29")
        );
    }

    #[test]
    fn titles_as_in_1_1_1() {
        assert_eq!(
            title_from_name("Service-2026-10-25.mp4"),
            "Service-2026-10-25"
        );
        assert_eq!(
            title_from_name("Sunday_morning_service.MP3"),
            "Sunday morning service"
        );
        assert_eq!(title_from_name("archive.tar.mkv"), "archive.tar");
        assert_eq!(title_from_name(".mp4"), ".mp4");
        assert_eq!(title_from_name("no extension"), "no extension");
        assert_eq!(title_from_name("_padded_.wav"), "padded");
    }

    #[test]
    fn titles_fit_the_details() {
        let long = format!("{}.wav", "é".repeat(300));
        let title = title_from_name(&long);
        assert_eq!(title.chars().count(), SermonMetadata::MAX_CHARS);
        let details = SermonMetadata {
            title,
            ..SermonMetadata::default()
        };
        assert!(details.validate().is_ok());
    }
}
