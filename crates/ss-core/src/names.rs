//! Safe file and folder names (1.1.1 `core/fileutil.py`).
//!
//! [`safe_name`] follows 1.1.1 step for step, then closes three gaps where
//! 1.1.1 can still produce a name Windows treats as a device (see
//! `fixtures/golden/DIFFERENCES.md`):
//!
//! - `CONIN$`, `CONOUT$`, `COM0`, `LPT0` and the superscript forms
//!   `COM¹`–`COM³`, `LPT¹`–`LPT³` are reserved too;
//! - spaces before the extension do not hide a device (`PRN .mp3`);
//! - a name cut to length is checked again (`AUX_1` cut to 3 is `AUX`).
//!
//! Existing 1.1.1 folders keep their names: the importer reads folder paths
//! from 1.1.1 data and never recomputes them.

use std::io;
use std::path::{Path, PathBuf};

/// Audio types 1.1.1 accepts.
pub const SUPPORTED_AUDIO: [&str; 4] = [".mp3", ".m4a", ".wav", ".flac"];
/// Video types 1.1.1 accepts.
pub const SUPPORTED_VIDEO: [&str; 3] = [".mp4", ".mov", ".mkv"];

/// The longest name 1.1.1 gives a project folder, in characters.
pub const DEFAULT_MAX_LENGTH: usize = 80;

/// The name used when nothing usable is left.
pub const FALLBACK_NAME: &str = "recording";

/// Python's `str.isspace()`, which `re`'s `\s` and `str.strip()` use.
fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn is_bad_char(c: char) -> bool {
    matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || u32::from(c) < 0x20
}

/// Whether Windows treats `name` as a device rather than a file: `CON`,
/// `PRN`, `AUX`, `NUL`, `CONIN$`, `CONOUT$`, `COM0`–`COM9`, `LPT0`–`LPT9`
/// and `COM¹²³`/`LPT¹²³`, in any case, alone or followed by an extension,
/// with any spaces before the first dot.
#[must_use]
pub fn is_windows_reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ');
    let upper = stem.to_uppercase();
    match upper.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        _ => {
            let mut chars = upper.chars();
            let prefix: String = chars.by_ref().take(3).collect();
            let rest: Vec<char> = chars.collect();
            (prefix == "COM" || prefix == "LPT")
                && matches!(rest.as_slice(), ['0'..='9' | '¹' | '²' | '³'])
        }
    }
}

fn first_chars(text: &str, count: usize) -> &str {
    match text.char_indices().nth(count) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

fn strip_dots_and_spaces(text: &str) -> &str {
    text.trim_end_matches(['.', ' '])
}

/// Makes `name` safe as a Windows file or folder name of at most
/// `max_length` characters (1.1.1 `safe_name`; see the module notes for the
/// three cases where it adds a `_` that 1.1.1 does not).
///
/// Bad characters (`<>:"/\|?*` and control characters) become `_`, runs of
/// white space become one space, the ends are trimmed of spaces and dots, a
/// reserved device name gets a leading `_`, and an empty result is
/// `recording`. A `max_length` of 0 gives `recording`, as in 1.1.1.
#[must_use]
pub fn safe_name(name: &str, max_length: usize) -> String {
    let replaced: String = name
        .chars()
        .map(|c| if is_bad_char(c) { '_' } else { c })
        .collect();
    let mut collapsed = String::with_capacity(replaced.len());
    let mut in_space = false;
    for c in replaced.chars() {
        if is_py_space(c) {
            if !in_space {
                collapsed.push(' ');
            }
            in_space = true;
        } else {
            collapsed.push(c);
            in_space = false;
        }
    }
    let mut cleaned = strip_dots_and_spaces(collapsed.trim_matches(is_py_space)).to_owned();
    if cleaned.is_empty() {
        cleaned = FALLBACK_NAME.to_owned();
    }
    if is_windows_reserved(&cleaned) {
        cleaned.insert(0, '_');
    }
    let mut result = strip_dots_and_spaces(first_chars(&cleaned, max_length)).to_owned();
    if is_windows_reserved(&result) {
        // Cutting to length made a device name: mark it and cut again.
        result.insert(0, '_');
        result = strip_dots_and_spaces(first_chars(&result, max_length)).to_owned();
    }
    if result.is_empty() {
        FALLBACK_NAME.to_owned()
    } else {
        result
    }
}

/// Python 3.11 `PurePath.suffix` and `stem` for a final path component:
/// the last dot starts the suffix unless it is the first or last character.
pub(crate) fn split_suffix(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => (&name[..at], &name[at..]),
        _ => (name, ""),
    }
}

/// The project folder name for a recording called `file_name` (the last
/// path component): `<stem>_<extension in lower case>`, made safe
/// (1.1.1 `job_folder_name`). `Sunday Service.MP3` gives `Sunday Service_mp3`.
#[must_use]
pub fn job_folder_name_for(file_name: &str) -> String {
    let (stem, suffix) = split_suffix(file_name);
    let extension = suffix.get(1..).unwrap_or("").to_lowercase();
    safe_name(&format!("{stem}_{extension}"), DEFAULT_MAX_LENGTH)
}

/// [`job_folder_name_for`] the file name of `source`. On Windows both `\`
/// and `/` separate folders; elsewhere only `/` does.
#[must_use]
pub fn job_folder_name(source: &Path) -> String {
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    job_folder_name_for(&name)
}

/// Whether a file name has an extension 1.1.1 accepts, in any case.
#[must_use]
pub fn is_supported_name(file_name: &str) -> bool {
    let (_, suffix) = split_suffix(file_name);
    let suffix = suffix.to_lowercase();
    SUPPORTED_AUDIO
        .iter()
        .chain(SUPPORTED_VIDEO.iter())
        .any(|s| *s == suffix)
}

/// [`is_supported_name`] for the file name of `path`.
#[must_use]
pub fn is_supported(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| is_supported_name(&n.to_string_lossy()))
}

/// `base`, or `base_2`, `base_3`, ... : the first that `taken` says is free
/// (1.1.1 `unique_folder`).
pub fn unique_name(base: &str, mut taken: impl FnMut(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_owned();
    }
    let mut n: u64 = 2;
    loop {
        let candidate = format!("{base}_{n}");
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// The first of `parent/base`, `parent/base_2`, ... that does not exist
/// (1.1.1 `unique_folder`). Another program can take the name before it is
/// used; [`create_unique_folder`] cannot be raced.
#[must_use]
pub fn unique_folder(parent: &Path, base: &str) -> PathBuf {
    parent.join(unique_name(base, |name| parent.join(name).exists()))
}

/// Creates and returns the first free folder of `parent/base`,
/// `parent/base_2`, ... . `parent` must exist.
///
/// # Errors
///
/// Any error from creating the folder other than "already exists".
pub fn create_unique_folder(parent: &Path, base: &str) -> io::Result<PathBuf> {
    let mut error = None;
    let name = unique_name(base, |name| match std::fs::create_dir(parent.join(name)) {
        Ok(()) => false,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => true,
        Err(e) => {
            error = Some(e);
            false
        }
    });
    match error {
        Some(e) => Err(e),
        None => Ok(parent.join(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_unit_tests() {
        // tests/test_fileutil.py
        assert_eq!(
            safe_name("Sunday Service (Morning) - 2026/10/26.mp3", 80),
            "Sunday Service (Morning) - 2026_10_26.mp3"
        );
        assert_eq!(safe_name("Invalid:*?\"<>|Name", 80), "Invalid_______Name");
        assert_eq!(safe_name("CON", 80), "_CON");
        assert_eq!(safe_name("   ", 80), "recording");
    }

    #[test]
    fn reserved_names() {
        for name in [
            "CON",
            "con",
            "Con",
            "PRN",
            "AUX",
            "NUL",
            "nul.txt",
            "NUL.tar.gz",
            "COM1",
            "com9.mp3",
            "LPT1",
            "lpt9.wav",
            "COM0",
            "LPT0",
            "COM¹",
            "lpt³.x",
            "CONIN$",
            "conout$.log",
            "PRN .mp3",
            "NUL  ",
        ] {
            assert!(is_windows_reserved(name), "{name} is reserved");
            assert!(safe_name(name, 80).starts_with('_'), "{name}");
            assert!(!is_windows_reserved(&safe_name(name, 80)), "{name}");
        }
        for name in [
            "COM10", "LPT", "CONSOLE", "AUX_1", "NULL", "xCON", " CON", "COM1x", "COM⁴",
        ] {
            assert!(!is_windows_reserved(name), "{name} is not reserved");
        }
    }

    #[test]
    fn trailing_dots_and_spaces() {
        assert_eq!(safe_name("name. . .", 80), "name");
        assert_eq!(safe_name("CON. . .", 80), "_CON");
        assert_eq!(safe_name(&("x".repeat(79) + " y"), 80), "x".repeat(79));
    }

    #[test]
    fn cutting_never_makes_a_device_name() {
        assert_eq!(safe_name("AUX_1", 3), "_AU");
        assert_eq!(safe_name("CONSOLE", 3), "_CO");
        assert_eq!(safe_name("Nul.txt", 4), "_Nul");
        assert_eq!(safe_name("CONIN$", 3), "_CO");
        assert_eq!(safe_name("COM1", 1), "_");
    }

    #[test]
    fn suffixes_follow_python() {
        assert_eq!(split_suffix(".mp3"), (".mp3", ""));
        assert_eq!(split_suffix("a."), ("a.", ""));
        assert_eq!(split_suffix("dots...wav"), ("dots..", ".wav"));
        // Python's lower() maps the Kelvin sign to k, so .MKV in that form passes.
        assert!(is_supported_name("a.M\u{212a}V"));
    }

    #[test]
    fn unique_folders_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_folder(dir.path(), "x"), dir.path().join("x"));
        let first = create_unique_folder(dir.path(), "x").unwrap();
        let second = create_unique_folder(dir.path(), "x").unwrap();
        assert_eq!(first, dir.path().join("x"));
        assert_eq!(second, dir.path().join("x_2"));
        assert_eq!(unique_folder(dir.path(), "x"), dir.path().join("x_3"));
        assert!(create_unique_folder(&dir.path().join("missing"), "x").is_err());
    }
}
