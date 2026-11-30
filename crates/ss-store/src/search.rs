//! Library search: the rows the Library shows for a filter, a sort order and
//! the words in the search box, with the line of the transcript a search
//! found, so the interface can open the sermon at that line.
//!
//! Titles and details are found through `fts_projects`, transcript lines
//! through `fts_cues` (both kept up to date by triggers, see
//! [`crate::schema`]). Each word in the search box matches the start of a
//! word, and every word must be found: all in the title and details, or all
//! in one line of the transcript.
//!
//! Ordering happens here rather than in SQL, because the title a row shows
//! (the recording's file name when there is no title) and whether a service
//! date is a real date are worked out the same way as the Library row's
//! words. A library holds a few thousand projects at most, so reading every
//! candidate's summary costs a few milliseconds.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use rusqlite::OptionalExtension;
use ss_core::Stage;

use crate::error::Result;
use crate::read::{ProjectSummary, Reader, SUMMARY, fts_query, summary};

/// Most rows one [`Reader::search`] page may hold.
pub const MAX_SEARCH_PAGE: u32 = 500;

/// Most characters of a transcript line sent with a search result.
pub const LINE_CHARS: usize = 160;

/// A word in more transcript lines than this is in nearly every sermon, like
/// "the": it is left out of the transcript search, as it would not narrow
/// the list and finding every line with it would take longer than a
/// keystroke. If every word is that common, the transcripts are not searched
/// at all ([`SearchPage::lines_skipped`]).
pub const MAX_LINES: i64 = 20_000;

/// Words shorter than this match only whole words in transcripts. Looking
/// for every word that starts with one or two letters would read most of
/// the index on each keystroke.
pub const MIN_PREFIX_CHARS: usize = 3;

/// Characters kept before the first found word when a line is shortened.
const LEAD_CHARS: usize = 40;

/// How the Library list is ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum SortOrder {
    /// Service date, newest first; sermons with no date last.
    #[default]
    Newest,
    /// Service date, oldest first; sermons with no date last.
    Oldest,
    /// Most recently changed first, as 1.1.1 lists them.
    Changed,
    /// Title, A to Z.
    Title,
}

/// What [`Reader::search`] reads.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchQuery {
    /// The words in the search box. Empty for no search.
    pub text: String,
    /// Only projects at one of these stages; `None` for every stage. A
    /// stage the app does not know reads as [`Stage::Queued`], as in 1.1.1.
    pub stages: Option<Vec<Stage>>,
    /// Projects removed from the Library (hidden) instead of those in it.
    /// They are listed most recently removed first, and `sort` is not used.
    pub removed: bool,
    pub sort: SortOrder,
    /// Rows to skip.
    pub offset: u32,
    /// Rows to return (at most [`MAX_SEARCH_PAGE`]).
    pub limit: u32,
}

/// A piece of a transcript line: found words are `marked`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LinePart {
    pub text: String,
    pub marked: bool,
}

/// The transcript line a search found in a project: the first one, in
/// sermon order.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LineMatch {
    /// The cue's row id.
    pub cue: i64,
    /// The cut (sermon section) the cue belongs to.
    pub cut: String,
    /// When the line starts, in milliseconds from the start of the cut.
    pub start_ms: i64,
    /// The line, shortened around the found words, with them marked.
    pub parts: Vec<LinePart>,
}

/// One row of a search.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SearchRow {
    pub project: ProjectSummary,
    /// Set when the words were found in the transcript and not in the title
    /// or details.
    pub line: Option<LineMatch>,
}

/// A page of a search.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SearchPage {
    pub rows: Vec<SearchRow>,
    /// Rows the whole search found, on every page.
    pub total: u32,
    /// Every word is in too many transcript lines to search them (more than
    /// [`MAX_LINES`] each), so only titles and details were searched.
    pub lines_skipped: bool,
}

/// The first transcript line found in each project.
struct CueHit {
    cue: i64,
    cut: String,
    start_ms: i64,
    text: String,
}

/// `(year, month, day)` of an ISO date such as `2026-11-29`, read as 1.1.1
/// reads service dates (`date.fromisoformat`).
fn iso_date(text: &str) -> Option<(u32, u32, u32)> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    let (y, m, d) = (text.get(0..4)?, text.get(5..7)?, text.get(8..10)?);
    if !(digits(y) && digits(m) && digits(d)) {
        return None;
    }
    let (year, month, day): (u32, u32, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (year >= 1 && (1..=days).contains(&day)).then_some((year, month, day))
}

/// The title a row shows: the title, or the recording's file name.
fn shown_title(p: &ProjectSummary) -> &str {
    if p.title.is_empty() {
        &p.source_name
    } else {
        &p.title
    }
}

/// Lower case, with the accents of common Latin letters taken off, as the
/// `unicode61 remove_diacritics 2` tokenizer compares words.
fn fold(word: &str) -> String {
    word.chars()
        .flat_map(char::to_lowercase)
        .map(plain)
        .collect()
}

fn plain(c: char) -> char {
    const TABLE: [(&str, char); 17] = [
        ("àáâãäåāăą", 'a'),
        ("çćĉċč", 'c'),
        ("ďđ", 'd'),
        ("èéêëēĕėęě", 'e'),
        ("ĝğġģ", 'g'),
        ("ĥħ", 'h'),
        ("ìíîïĩīĭįı", 'i'),
        ("ĵ", 'j'),
        ("ķ", 'k'),
        ("ĺļľŀł", 'l'),
        ("ñńņňŉ", 'n'),
        ("òóôõöøōŏő", 'o'),
        ("ŕŗř", 'r'),
        ("śŝşš", 's'),
        ("ţťŧ", 't'),
        ("ùúûüũūŭůűų", 'u'),
        ("ýÿŷ", 'y'),
    ];
    if c.is_ascii() {
        return c;
    }
    if "źżž".contains(c) {
        return 'z';
    }
    TABLE
        .iter()
        .find(|(from, _)| from.contains(c))
        .map_or(c, |(_, to)| *to)
}

/// The words a search looks for, folded, split as the tokenizer splits them.
fn search_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(fold)
        .collect()
}

/// Splits `line` into parts, marking each word that starts with one of
/// `words`, and shortens it to about [`LINE_CHARS`] around the first mark.
fn mark_line(line: &str, words: &[String]) -> Vec<LinePart> {
    let chars: Vec<char> = line.trim().chars().collect();
    // Where each word starts and ends, in characters, and whether it is found.
    let mut spans: Vec<(usize, usize, bool)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_alphanumeric() {
            let start = i;
            while i < chars.len() && chars[i].is_alphanumeric() {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let word = fold(&word);
            let found = words.iter().any(|w| {
                *w == word
                    || (w.chars().count() >= MIN_PREFIX_CHARS && word.starts_with(w.as_str()))
            });
            spans.push((start, i, found));
        } else {
            i += 1;
        }
    }
    let first = spans.iter().find(|s| s.2).map_or(0, |s| s.0);
    let mut from = 0;
    let mut lead = false;
    if chars.len() > LINE_CHARS && first > LEAD_CHARS {
        // Start at a word, a little before the first found one.
        let want = first - LEAD_CHARS;
        from = spans
            .iter()
            .map(|s| s.0)
            .find(|&s| s >= want)
            .unwrap_or(first);
        lead = true;
    }
    let to = (from + LINE_CHARS).min(chars.len());
    let mut parts: Vec<LinePart> = Vec::new();
    let mut push = |text: String, marked: bool| {
        if text.is_empty() {
            return;
        }
        match parts.last_mut() {
            Some(last) if last.marked == marked => last.text.push_str(&text),
            _ => parts.push(LinePart { text, marked }),
        }
    };
    if lead {
        push("…".to_owned(), false);
    }
    let mut at = from;
    for &(start, end, found) in &spans {
        if !found || end <= from || start >= to {
            continue;
        }
        let (start, end) = (start.max(from), end.min(to));
        push(chars[at..start].iter().collect(), false);
        push(chars[start..end].iter().collect(), true);
        at = end;
    }
    push(chars[at..to].iter().collect(), false);
    if to < chars.len() {
        push("…".to_owned(), false);
    }
    parts
}

/// A `WHERE` condition for `stages`, made only of the fixed stage strings.
fn stage_condition(stages: Option<&[Stage]>) -> String {
    let Some(stages) = stages else {
        return "1".to_owned();
    };
    let list = |stages: &mut dyn Iterator<Item = Stage>| {
        stages
            .map(|s| format!("'{}'", s.as_str()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let wanted = list(&mut stages.iter().copied());
    let wanted = if wanted.is_empty() {
        "0".to_owned()
    } else {
        format!("p.stage IN ({wanted})")
    };
    if stages.contains(&Stage::Queued) {
        // Anything unknown reads as queued.
        let known = list(&mut Stage::ALL.into_iter());
        format!("({wanted} OR p.stage NOT IN ({known}))")
    } else {
        wanted
    }
}

fn compare(sort: SortOrder, a: &ProjectSummary, b: &ProjectSummary) -> Ordering {
    let dated = |p: &ProjectSummary| iso_date(&p.service_date).is_some();
    let changed = b
        .updated_at_ms
        .cmp(&a.updated_at_ms)
        .then_with(|| a.id.cmp(&b.id));
    // Dated rows first; between two dated rows, by date.
    let by_date = |newest: bool| {
        let (da, db) = (dated(a), dated(b));
        db.cmp(&da).then_with(|| match (da && db, newest) {
            (false, _) => Ordering::Equal,
            (true, true) => b.service_date.cmp(&a.service_date),
            (true, false) => a.service_date.cmp(&b.service_date),
        })
    };
    match sort {
        SortOrder::Newest => by_date(true).then(changed),
        SortOrder::Oldest => by_date(false).then(changed),
        SortOrder::Changed => changed,
        SortOrder::Title => fold(shown_title(a))
            .cmp(&fold(shown_title(b)))
            .then_with(|| shown_title(a).cmp(shown_title(b)))
            .then(changed),
    }
}

/// Recently removed: the most recently removed first, whatever the sort
/// order. Projects 1.1.1 had hidden have no removal time and go last, most
/// recently changed first.
fn removed_first(a: &ProjectSummary, b: &ProjectSummary) -> Ordering {
    // `Some` sorts after `None`, so compare b with a for newest first.
    b.removed_at_ms
        .cmp(&a.removed_at_ms)
        .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
        .then_with(|| a.id.cmp(&b.id))
}

impl Reader {
    /// One page of the Library for `query`: its rows in order, and how many
    /// the whole search found.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn search(&self, query: &SearchQuery) -> Result<SearchPage> {
        let fts = fts_query(&query.text);
        let columns = SUMMARY.trim_end_matches(" FROM projects p");
        let sql = format!(
            "{columns}, p.rowid FROM projects p WHERE p.hidden = ?1 AND {}",
            stage_condition(query.stages.as_deref())
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map([query.removed], |r| Ok((summary(r)?, r.get::<_, i64>(16)?)))?;
        let mut candidates: Vec<(ProjectSummary, i64)> = rows.collect::<rusqlite::Result<_>>()?;

        let mut lines: HashMap<String, CueHit> = HashMap::new();
        let mut lines_skipped = false;
        if let Some(fts) = &fts {
            let details = self.detail_hits(fts)?;
            match self.cue_hits(&query.text)? {
                Some(hits) => lines = hits,
                None => lines_skipped = true,
            }
            candidates.retain(|(p, rowid)| details.contains(rowid) || lines.contains_key(&p.id));
            // A sermon found by its title or details needs no line.
            for (p, rowid) in &candidates {
                if details.contains(rowid) {
                    lines.remove(&p.id);
                }
            }
        }
        let mut found: Vec<ProjectSummary> = candidates.into_iter().map(|(p, _)| p).collect();
        if query.removed {
            found.sort_by(removed_first);
        } else {
            found.sort_by(|a, b| compare(query.sort, a, b));
        }

        let total = u32::try_from(found.len()).unwrap_or(u32::MAX);
        let offset = usize::try_from(query.offset).unwrap_or(usize::MAX);
        let limit = usize::try_from(query.limit.clamp(1, MAX_SEARCH_PAGE)).unwrap_or(1);
        let words = search_words(&query.text);
        let rows = found
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|project| {
                let line = lines.remove(&project.id).map(|hit| LineMatch {
                    cue: hit.cue,
                    cut: hit.cut,
                    start_ms: hit.start_ms,
                    parts: mark_line(&hit.text, &words),
                });
                SearchRow { project, line }
            })
            .collect();
        Ok(SearchPage {
            rows,
            total,
            lines_skipped,
        })
    }

    /// Row ids of projects whose title or details hold every word.
    fn detail_hits(&self, fts: &str) -> Result<HashSet<i64>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT rowid FROM fts_projects WHERE fts_projects MATCH ?1")?;
        let rows = stmt.query_map([fts], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// How many transcript lines hold `word`, or a word starting with it.
    fn lines_with(&self, word: &str, prefix: bool) -> Result<i64> {
        let exists: Option<i64> = self
            .conn
            .prepare_cached("SELECT 1 FROM temp.sqlite_master WHERE name = 'ss_cue_words'")?
            .query_row([], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            // A table of the index's words and their counts, in this
            // connection's own temporary space: the library file is opened
            // read-only, so it is still never written.
            self.conn.execute_batch(
                "PRAGMA query_only = 0;
                 CREATE VIRTUAL TABLE IF NOT EXISTS temp.ss_cue_words USING fts5vocab(main, 'fts_cues', 'row');
                 PRAGMA query_only = 1;",
            )?;
        }
        let count: Option<i64> = if prefix {
            self.conn
                .prepare_cached(
                    "SELECT SUM(doc) FROM temp.ss_cue_words WHERE term >= ?1 AND term < ?1 || char(1114111)",
                )?
                .query_row([word], |r| r.get(0))?
        } else {
            self.conn
                .prepare_cached("SELECT doc FROM temp.ss_cue_words WHERE term = ?1")?
                .query_row([word], |r| r.get(0))
                .optional()?
        };
        Ok(count.unwrap_or(0))
    }

    /// For each project with a transcript line holding every word of `text`,
    /// the first such line in sermon order; `None` when every word is in more
    /// than [`MAX_LINES`] lines. A word under [`MIN_PREFIX_CHARS`] matches
    /// only that whole word; a longer one, any word starting with it.
    fn cue_hits(&self, text: &str) -> Result<Option<HashMap<String, CueHit>>> {
        let mut terms = Vec::new();
        let mut common = false;
        for word in search_words(text) {
            let prefix = word.chars().count() >= MIN_PREFIX_CHARS;
            if self.lines_with(&word, prefix)? > MAX_LINES {
                common = true;
                continue;
            }
            // Only letters and digits are left, so quoting is enough.
            terms.push(format!("\"{word}\"{}", if prefix { "*" } else { "" }));
        }
        if terms.is_empty() {
            return Ok(if common { None } else { Some(HashMap::new()) });
        }
        let fts = terms.join(" ");
        // With one MIN(), SQLite takes the other columns from the row that
        // has the minimum.
        let mut stmt = self.conn.prepare_cached(
            "SELECT k.project, c.id, k.id, c.start_ms, c.text, MIN(k.position * 4294967296 + c.ord)
             FROM fts_cues f JOIN cues c ON c.id = f.rowid JOIN cuts k ON k.key = c.cut
             WHERE fts_cues MATCH ?1 AND c.outside IS NULL GROUP BY k.project",
        )?;
        let rows = stmt.query_map([&fts], |r| {
            Ok((
                r.get::<_, String>(0)?,
                CueHit {
                    cue: r.get(1)?,
                    cut: r.get(2)?,
                    start_ms: r.get(3)?,
                    text: r.get(4)?,
                },
            ))
        })?;
        Ok(Some(rows.collect::<rusqlite::Result<_>>()?))
    }

    /// The sermon most recently changed that waits for a person: boundaries
    /// to check or a transcript to review. Removed sermons are left out.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn next_up(&self) -> Result<Option<ProjectSummary>> {
        let sql = format!(
            "{SUMMARY} WHERE p.hidden = 0 AND p.stage IN ('{}', '{}')
             ORDER BY p.updated_at_ms DESC, p.id LIMIT 1",
            Stage::AwaitingCutApproval.as_str(),
            Stage::AwaitingTextReview.as_str()
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let mut rows = stmt.query_map([], summary)?;
        Ok(rows.next().transpose()?)
    }

    /// How many projects have been removed from the Library.
    ///
    /// # Errors
    ///
    /// SQLite errors.
    pub fn removed_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .prepare_cached("SELECT COUNT(*) FROM projects WHERE hidden = 1")?
            .query_row([], |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use rusqlite::{Connection, params};

    use super::*;
    use crate::Store;

    /// A made-up project.
    struct Fake<'a> {
        id: &'a str,
        title: &'a str,
        preacher: &'a str,
        date: &'a str,
        stage: &'a str,
        updated: i64,
        hidden: bool,
        lines: &'a [&'a str],
    }

    fn insert(conn: &Connection, p: &Fake<'_>) {
        conn.execute(
            "INSERT INTO projects (id, folder, source_path, stage, title, preacher, service_date,
                created_at_ms, updated_at_ms, hidden)
             VALUES (?1, '/out', ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8)",
            params![
                p.id,
                format!("C:\\services\\{}.mp4", p.id),
                p.stage,
                p.title,
                p.preacher,
                p.date,
                p.updated,
                p.hidden
            ],
        )
        .unwrap();
        if p.lines.is_empty() {
            return;
        }
        conn.execute(
            "INSERT INTO cuts (project, position, id, name) VALUES (?1, 0, 'cut-1', 'Sermon')",
            [p.id],
        )
        .unwrap();
        let cut = conn.last_insert_rowid();
        for (i, text) in p.lines.iter().enumerate() {
            let i = i64::try_from(i).unwrap();
            conn.execute(
                "INSERT INTO cues (cut, ord, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![cut, i, i * 5_000, i * 5_000 + 4_000, text],
            )
            .unwrap();
        }
    }

    fn library(dir: &Path, projects: &[Fake<'_>]) -> Store {
        let path = dir.join("store.sqlite3");
        Store::open(&path).unwrap().close().unwrap();
        let mut conn = Connection::open(&path).unwrap();
        let tx = conn.transaction().unwrap();
        for p in projects {
            insert(&tx, p);
        }
        tx.commit().unwrap();
        drop(conn);
        Store::open(&path).unwrap()
    }

    fn small(dir: &Path) -> Store {
        library(
            dir,
            &[
                Fake {
                    id: "a",
                    title: "Grace in the storm",
                    preacher: "Preacher One",
                    date: "2026-11-22",
                    stage: "completed",
                    updated: 10,
                    hidden: false,
                    lines: &[
                        "Good morning, church.",
                        "Turn with me to the road to Emmaus.",
                    ],
                },
                Fake {
                    id: "b",
                    title: "",
                    preacher: "",
                    date: "",
                    stage: "awaiting_approval",
                    updated: 30,
                    hidden: false,
                    lines: &[],
                },
                Fake {
                    id: "c",
                    title: "bread for the journey",
                    preacher: "Preacher Two",
                    date: "2026-10-04",
                    stage: "awaiting_text_review",
                    updated: 20,
                    hidden: false,
                    lines: &[
                        "We walk together.",
                        "On the road the stranger broke the bread and they knew him.",
                        "The road home was short that night.",
                    ],
                },
                Fake {
                    id: "d",
                    title: "Removed one",
                    preacher: "Preacher One",
                    date: "2026-11-29",
                    stage: "completed",
                    updated: 40,
                    hidden: true,
                    lines: &["Grace upon grace."],
                },
                Fake {
                    id: "e",
                    title: "Mystery stage",
                    preacher: "",
                    date: "not a date",
                    stage: "something_new",
                    updated: 5,
                    hidden: false,
                    lines: &[],
                },
            ],
        )
    }

    fn ids(page: &SearchPage) -> Vec<&str> {
        page.rows.iter().map(|r| r.project.id.as_str()).collect()
    }

    fn query(text: &str) -> SearchQuery {
        SearchQuery {
            text: text.into(),
            limit: 100,
            ..SearchQuery::default()
        }
    }

    #[test]
    fn every_sort_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = small(dir.path());
        let reader = store.reader().unwrap();
        let sorted =
            |sort| ids(&reader.search(&SearchQuery { sort, ..query("") }).unwrap()).join("");
        // Undated rows go last, most recently changed first among them.
        assert_eq!(sorted(SortOrder::Newest), "acbe");
        assert_eq!(sorted(SortOrder::Oldest), "cabe");
        assert_eq!(sorted(SortOrder::Changed), "bcae");
        // Case does not matter; a row with no title sorts by its file name.
        assert_eq!(sorted(SortOrder::Title), "bcae");
        assert_eq!(fold("Éphèse ÇA"), "ephese ca");
    }

    #[test]
    fn removed_rows_have_their_own_view() {
        let dir = tempfile::tempdir().unwrap();
        let store = small(dir.path());
        let reader = store.reader().unwrap();
        let removed = reader
            .search(&SearchQuery {
                removed: true,
                ..query("")
            })
            .unwrap();
        assert_eq!(ids(&removed), ["d"]);
        assert_eq!(reader.removed_count().unwrap(), 1);
        // A search of the Library never finds a removed sermon.
        assert!(reader.search(&query("upon")).unwrap().rows.is_empty());
    }

    #[test]
    fn recently_removed_lists_the_newest_removal_first_in_every_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = small(dir.path());
        // Remove three more; "d" was hidden by 1.1.1, so it has no time.
        for (id, at) in [("a", 300), ("b", 100), ("c", 200)] {
            store
                .apply(
                    vec![crate::Change::SetHidden {
                        project: id.to_owned(),
                        hidden: true,
                    }],
                    crate::Durability::Normal,
                )
                .unwrap();
            let conn = Connection::open(dir.path().join("store.sqlite3")).unwrap();
            conn.execute(
                "UPDATE projects SET removed_at_ms = ?2 WHERE id = ?1",
                params![id, at],
            )
            .unwrap();
        }
        let reader = store.reader().unwrap();
        for sort in [
            SortOrder::Newest,
            SortOrder::Oldest,
            SortOrder::Changed,
            SortOrder::Title,
        ] {
            let page = reader
                .search(&SearchQuery {
                    removed: true,
                    sort,
                    ..query("")
                })
                .unwrap();
            assert_eq!(ids(&page).join(""), "acbd", "{sort:?}");
        }
        let page = reader
            .search(&SearchQuery {
                removed: true,
                ..query("")
            })
            .unwrap();
        let times: Vec<_> = page.rows.iter().map(|r| r.project.removed_at_ms).collect();
        assert_eq!(times, [Some(300), Some(200), Some(100), None]);
        // The Library itself still follows the chosen order.
        assert_eq!(ids(&reader.search(&query("")).unwrap()), ["e"]);
    }

    #[test]
    fn stages_filter_and_unknown_reads_as_queued() {
        let dir = tempfile::tempdir().unwrap();
        let store = small(dir.path());
        let reader = store.reader().unwrap();
        let at = |stages: Vec<Stage>| {
            ids(&reader
                .search(&SearchQuery {
                    stages: Some(stages),
                    ..query("")
                })
                .unwrap())
            .join("")
        };
        assert_eq!(
            at(vec![Stage::AwaitingCutApproval, Stage::AwaitingTextReview]),
            "cb"
        );
        assert_eq!(at(vec![Stage::Completed]), "a");
        assert_eq!(at(vec![Stage::Queued]), "e");
        assert_eq!(at(vec![]), "");
    }

    #[test]
    fn titles_details_and_lines_are_found() {
        let dir = tempfile::tempdir().unwrap();
        let store = small(dir.path());
        let reader = store.reader().unwrap();

        // In the title: no line needed.
        let page = reader.search(&query("gra")).unwrap();
        assert_eq!(ids(&page), ["a"]);
        assert_eq!(page.rows[0].line, None);

        // In the details (preacher).
        assert_eq!(ids(&reader.search(&query("preacher two")).unwrap()), ["c"]);

        // Only in the transcript: the first line holding every word.
        let page = reader.search(&query("road")).unwrap();
        assert_eq!(page.total, 2);
        let by_id: HashMap<&str, &SearchRow> = page
            .rows
            .iter()
            .map(|r| (r.project.id.as_str(), r))
            .collect();
        let line = by_id["c"].line.as_ref().unwrap();
        assert_eq!(line.cut, "cut-1");
        assert_eq!(line.start_ms, 5_000);
        let part = |text: &str, marked| LinePart {
            text: text.into(),
            marked,
        };
        assert_eq!(
            line.parts,
            [
                part("On the ", false),
                part("road", true),
                part(" the stranger broke the bread and they knew him.", false),
            ]
        );
        let page = reader.search(&query("road home")).unwrap();
        assert_eq!(ids(&page), ["c"]);
        assert_eq!(page.rows[0].line.as_ref().unwrap().start_ms, 10_000);

        // "bread" is in c's title, so no line for it.
        let page = reader.search(&query("bread")).unwrap();
        assert_eq!(ids(&page), ["c"]);
        assert_eq!(page.rows[0].line, None);

        // Every word must be found; quotes and query words are only words.
        assert!(reader.search(&query("road zebra")).unwrap().rows.is_empty());
        assert!(reader.search(&query("\"road* OR")).unwrap().rows.is_empty());
        assert!(reader.search(&query("- ; '")).unwrap().rows.is_empty());
        assert_eq!(reader.search(&query("   ")).unwrap().total, 4);
    }

    #[test]
    fn pages_cover_every_row_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = small(dir.path());
        let reader = store.reader().unwrap();
        let mut seen = Vec::new();
        for offset in 0..4 {
            let page = reader
                .search(&SearchQuery {
                    offset,
                    limit: 1,
                    ..query("")
                })
                .unwrap();
            assert_eq!(page.total, 4);
            seen.extend(ids(&page).into_iter().map(str::to_owned));
        }
        assert_eq!(seen, ["a", "c", "b", "e"]);
    }

    #[test]
    fn next_up_is_the_latest_waiting_for_a_person() {
        let dir = tempfile::tempdir().unwrap();
        let store = small(dir.path());
        let reader = store.reader().unwrap();
        assert_eq!(reader.next_up().unwrap().unwrap().id, "b");
    }

    #[test]
    fn long_lines_are_shortened_around_the_found_word() {
        let words = search_words("emma");
        let start = "word ".repeat(40);
        let line = format!("{start}the road to Emmaus {}", "and more ".repeat(30));
        let parts = mark_line(&line, &words);
        let text: String = parts.iter().map(|p| p.text.as_str()).collect();
        assert!(text.starts_with('…') && text.ends_with('…'), "{text}");
        assert!(text.chars().count() <= LINE_CHARS + 2);
        let marked: Vec<&str> = parts
            .iter()
            .filter(|p| p.marked)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(marked, ["Emmaus"]);
        // Accents and case do not matter.
        let parts = mark_line("À Éphèse, dit-il.", &search_words("ephe"));
        assert!(parts.iter().any(|p| p.marked && p.text == "Éphèse"));
    }

    /// A made-up word list with a long tail, so the index looks like a real
    /// library's: a few words everywhere, most words rare.
    fn vocabulary() -> Vec<String> {
        const COMMON: &str = "the and of to a in that is he for it with as his on be at by \
            this had not are but from or have an they which one you were her all she there \
            would their we him been has when who will more no if out so said what up its \
            about into than them can only";
        const ONSETS: [&str; 16] = [
            "b", "c", "d", "f", "g", "gr", "h", "j", "l", "m", "p", "pr", "r", "s", "st", "t",
        ];
        const VOWELS: [&str; 6] = ["a", "e", "i", "o", "u", "ea"];
        const CODAS: [&str; 8] = ["", "n", "r", "s", "th", "ce", "ll", "nd"];
        const ENDINGS: [&str; 4] = ["", "ing", "er", "ful"];
        let mut words: Vec<String> = COMMON.split_whitespace().map(str::to_owned).collect();
        for a in ONSETS {
            for v in VOWELS {
                for c in CODAS {
                    for e in ENDINGS {
                        words.push(format!("{a}{v}{c}{e}"));
                    }
                }
            }
        }
        words
    }

    /// Builds a library of `projects` recordings, each with a transcript of
    /// `lines` lines of `words` words, straight into the file.
    fn big_library(path: &Path, projects: usize, lines: usize, words: usize) {
        Store::open(path).unwrap().close().unwrap();
        let vocab = vocabulary();
        let mut conn = Connection::open(path).unwrap();
        let tx = conn.transaction().unwrap();
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for p in 0..projects {
            let id = format!("p{p:05}");
            tx.execute(
                "INSERT INTO projects (id, folder, source_path, stage, title, preacher, service_date,
                    created_at_ms, updated_at_ms)
                 VALUES (?1, '/out', ?2, 'completed', ?3, 'Preacher One', '2026-11-29', 0, ?4)",
                params![
                    id,
                    format!("/in/{id}.mp4"),
                    format!("Made-up sermon {p}"),
                    i64::try_from(p).unwrap()
                ],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO cuts (project, position, id) VALUES (?1, 0, 'cut-1')",
                [&id],
            )
            .unwrap();
            let cut = tx.last_insert_rowid();
            let mut stmt = tx
                .prepare_cached(
                    "INSERT INTO cues (cut, ord, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?3, ?4)",
                )
                .unwrap();
            for l in 0..lines {
                let line: Vec<&str> = (0..words)
                    .map(|_| {
                        // Cubing a uniform number favours the common words.
                        let u = (next() % 10_000) as f64 / 10_000.0;
                        let i = (u * u * u * vocab.len() as f64) as usize;
                        vocab[i.min(vocab.len() - 1)].as_str()
                    })
                    .collect();
                let l = i64::try_from(l).unwrap();
                stmt.execute(params![cut, l, l * 4_000, line.join(" ")])
                    .unwrap();
            }
        }
        tx.commit().unwrap();
    }

    /// The speed budget (docs/PLAN.md section 8): a search takes under 30 ms
    /// per keystroke with 1,000 recordings, each with a sermon transcript.
    #[test]
    fn search_is_fast_at_a_thousand_recordings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.sqlite3");
        let built = Instant::now();
        big_library(&path, 1_000, 300, 14);
        println!(
            "built 1,000 recordings, 300,000 lines, in {:?}",
            built.elapsed()
        );

        let store = Store::open(&path).unwrap();
        let reader = store.reader().unwrap();
        let _ = reader.search(&query("")).unwrap();
        let mut worst = Duration::ZERO;
        let mut report = Vec::new();
        for typed in ["grace", "the road", "made-up sermon 99", "strand", "zzzz"] {
            for end in 1..=typed.chars().count() {
                let text: String = typed.chars().take(end).collect();
                // The middle of three runs, so one hiccup on a busy machine
                // does not count as the search's own time.
                let mut times = Vec::new();
                let mut page = None;
                for _ in 0..3 {
                    let started = Instant::now();
                    page = Some(
                        reader
                            .search(&SearchQuery {
                                text: text.clone(),
                                limit: 60,
                                ..SearchQuery::default()
                            })
                            .unwrap(),
                    );
                    times.push(started.elapsed());
                }
                times.sort();
                let took = times[1];
                let page = page.unwrap();
                worst = worst.max(took);
                if text == "the" {
                    assert!(page.lines_skipped, "\"the\" is in nearly every line");
                }
                if text == "grace" {
                    assert!(!page.lines_skipped && page.total > 0);
                    assert!(page.rows.iter().all(|r| r.line.is_some()));
                }
                report.push(format!(
                    "{text:?}: {took:?} ({} found{})",
                    page.total,
                    if page.lines_skipped {
                        ", transcripts skipped"
                    } else {
                        ""
                    }
                ));
            }
        }
        let report = report.join("\n");
        println!("{report}\nslowest keystroke: {worst:?}");
        assert!(
            worst < Duration::from_millis(30),
            "slowest keystroke {worst:?}\n{report}"
        );
    }
}
