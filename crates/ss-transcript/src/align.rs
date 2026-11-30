//! Text rules and word alignment: which words of an edit go to which line.
//!
//! 1.1.1 assigned an edit to its lines with a character diff of the whole
//! transcript (`exporters.edit_timed_segments`, `difflib.SequenceMatcher`),
//! which is quadratic in the worst case. Here the unit is the word, the
//! diff is Myers' with a bound on the number of differences. Past the
//! bound it walks both texts and, at each difference, finds the nearest
//! run of [`RESYNC_RUN`] equal words within [`WINDOW`] words, diffing the
//! small piece before it exactly. The cost is at most proportional to the
//! length times the bound, never to the length squared, and an edit stays
//! where it was made even in very repetitive text.
//!
//! The rules for owners follow 1.1.1: a word kept by the edit stays in its
//! line; new words that replace old ones go to the line of the first word
//! they replace; a line whose words are all deleted becomes empty. One
//! deliberate difference (`fixtures/golden/DIFFERENCES.md`, P3-02): words
//! typed between two lines go to the line before, or to the line after when
//! typed after a line break, instead of always to the line after.

use std::collections::HashMap;
use std::ops::Range;

/// Most differences one Myers pass looks for before working window by
/// window instead.
pub const MAX_DIFFERENCES: usize = 512;

/// How far ahead, in words, the window-by-window walk looks for the texts
/// to agree again.
pub const WINDOW: usize = MAX_DIFFERENCES / 2;

/// How many equal words in a row count as the texts agreeing again.
pub const RESYNC_RUN: usize = 3;

/// Python's `str.isspace()`, which `str.split()` and `re`'s `\s` use: the
/// Unicode white space characters and the separators U+001C to U+001F.
#[must_use]
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// A word character for Whole words only: a letter, a digit or `_`.
///
/// 1.1.1 uses Python's `\w`; this also counts letters' combining marks
/// (Unicode `Alphabetic`), so a word with accents written as marks is one
/// word (`fixtures/golden/DIFFERENCES.md`, P3-02).
#[must_use]
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// 1.1.1 `exporters.clean`: runs of white space become one space, and the
/// ends are trimmed.
#[must_use]
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split(is_space).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The byte ranges of `text`'s words (Python `str.split()`).
#[must_use]
pub fn word_ranges(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        if is_space(c) {
            if let Some(s) = start.take() {
                out.push(s..i);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push(s..text.len());
    }
    out
}

/// `text`'s words (Python `str.split()`).
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_space).filter(|w| !w.is_empty())
}

/// The pairs `(i, j)` with `a[i] == b[j]` that a shortest edit from `a` to
/// `b` keeps, in increasing order of both. Exact up to
/// [`MAX_DIFFERENCES`] differences; beyond that, exact within each piece
/// between places where the texts agree again ([`WINDOW`]).
#[must_use]
pub fn matches<T: Eq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    out.extend((0..prefix).map(|k| (k, k)));
    let (a, b) = (&a[prefix..], &b[prefix..]);
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (am, bm) = (&a[..a.len() - suffix], &b[..b.len() - suffix]);
    if !am.is_empty() && !bm.is_empty() {
        match myers(am, bm, MAX_DIFFERENCES) {
            Some(pairs) => out.extend(pairs.into_iter().map(|(i, j)| (prefix + i, prefix + j))),
            None => windowed(am, bm, prefix, prefix, &mut out),
        }
    }
    let (ae, be) = (prefix + am.len(), prefix + bm.len());
    out.extend((0..suffix).map(|k| (ae + k, be + k)));
    out
}

/// Whether `a` from `i` and `b` from `j` agree for [`RESYNC_RUN`] items,
/// or to the end of either.
fn agree<T: Eq>(a: &[T], i: usize, b: &[T], j: usize) -> bool {
    (0..RESYNC_RUN)
        .take_while(|k| i + k < a.len() && j + k < b.len())
        .all(|k| a[i + k] == b[j + k])
        && i < a.len()
        && j < b.len()
}

/// The walk past the bound: equal items match; at a difference, the
/// nearest place within [`WINDOW`] where the texts agree again ends a piece
/// that Myers diffs exactly. With no such place, a window of each is diffed
/// and the walk goes on. Each step costs at most O(WINDOW² · RESYNC_RUN)
/// and moves on by at least one item, and usually by as many as it looked
/// at, so the whole costs O((n + m) · WINDOW · RESYNC_RUN).
fn windowed<T: Eq>(a: &[T], b: &[T], a0: usize, b0: usize, out: &mut Vec<(usize, usize)>) {
    let (n, m) = (a.len(), b.len());
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((a0 + i, b0 + j));
            i += 1;
            j += 1;
            continue;
        }
        // Nearest agreement, by total distance.
        let mut found = None;
        'search: for s in 1..2 * WINDOW {
            for di in s.saturating_sub(WINDOW - 1)..=s.min(WINDOW - 1) {
                let dj = s - di;
                if agree(a, i + di, b, j + dj) {
                    found = Some((di, dj));
                    break 'search;
                }
            }
        }
        let (di, dj) = found.unwrap_or((WINDOW.min(n - i), WINDOW.min(m - j)));
        let (di, dj) = (di.min(n - i), dj.min(m - j));
        if let Some(pairs) = myers(&a[i..i + di], &b[j..j + dj], 2 * WINDOW) {
            out.extend(pairs.into_iter().map(|(x, y)| (a0 + i + x, b0 + j + y)));
        }
        i += di;
        j += dj;
    }
}

/// Myers' greedy shortest edit, or `None` if it needs more than
/// `max_d` insertions and deletions. Time O((n + m) · d), memory O(d²).
fn myers<T: Eq>(a: &[T], b: &[T], max_d: usize) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len(), b.len());
    let limit = max_d.min(n + m);
    let offset = limit + 1;
    let mut v = vec![0usize; 2 * limit + 3];
    // The furthest x on each diagonal, saved before each round.
    let mut trace: Vec<Vec<usize>> = Vec::new();
    let to_k = |k: isize| -> usize { (k + offset as isize) as usize };
    for d in 0..=limit {
        let di = d as isize;
        trace.push(v[to_k(-di)..=to_k(di)].to_vec());
        let mut k = -di;
        while k <= di {
            let mut x = if k == -di || (k != di && v[to_k(k - 1)] < v[to_k(k + 1)]) {
                v[to_k(k + 1)]
            } else {
                v[to_k(k - 1)] + 1
            };
            let mut y = (x as isize - k) as usize;
            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            v[to_k(k)] = x;
            if x >= n && y >= m {
                return Some(backtrack(&trace, d, n, m));
            }
            k += 2;
        }
    }
    None
}

fn backtrack(trace: &[Vec<usize>], last: usize, n: usize, m: usize) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    let (mut x, mut y) = (n as isize, m as isize);
    for d in (0..=last).rev() {
        let v = &trace[d];
        let di = d as isize;
        let get = |k: isize| v[(k + di) as usize] as isize;
        let k = x - y;
        let prev_k = if d == 0 {
            0
        } else if k == -di || (k != di && get(k - 1) < get(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = if d == 0 { 0 } else { get(prev_k) };
        let prev_y = prev_x - prev_k;
        // The diagonal run (snake) after the move into this round.
        let (start_x, start_y) = if d == 0 {
            (0, 0)
        } else if prev_k == k + 1 {
            (prev_x, prev_y + 1)
        } else {
            (prev_x + 1, prev_y)
        };
        while x > start_x && y > start_y {
            x -= 1;
            y -= 1;
            pairs.push((x as usize, y as usize));
        }
        x = prev_x;
        y = prev_y;
    }
    pairs.reverse();
    pairs
}

/// One token of a stretch of lines: a word, or the break between two lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Token<'a> {
    Word(&'a str),
    Break,
}

/// The new words of each of `old` lines after they were edited into
/// `new_text`, or `None` for a line the edit does not touch.
///
/// With `lines` set, `new_text` is the lines as shown, one to a line: if it
/// still has as many lines, line `i` simply becomes line `i` of the text;
/// otherwise a line break tells where typing at the start of a line
/// belongs. Without it, line breaks are only white space (1.1.1's whole
/// transcript drafts). Words are matched with [`matches`]; a line whose
/// words change is written as its words joined by single spaces (1.1.1
/// `clean`), and a line whose words do not change keeps its text exactly.
#[must_use]
pub fn distribute(old: &[&str], new_text: &str, lines: bool) -> Vec<Option<String>> {
    if old.is_empty() {
        return Vec::new();
    }
    if lines {
        let parts: Vec<&str> = new_text.split('\n').collect();
        if parts.len() == old.len() {
            return old
                .iter()
                .zip(parts)
                .map(|(o, n)| (*o != n).then(|| n.to_owned()))
                .collect();
        }
    }
    // Old tokens with the line each belongs to (a break belongs to the line
    // after it).
    let mut old_tokens = Vec::new();
    let mut owners = Vec::new();
    for (i, line) in old.iter().enumerate() {
        if lines && i > 0 {
            old_tokens.push(Token::Break);
            owners.push(i);
        }
        for w in words(line) {
            old_tokens.push(Token::Word(w));
            owners.push(i);
        }
    }
    let mut new_tokens = Vec::new();
    if lines {
        for (i, part) in new_text.split('\n').enumerate() {
            if i > 0 {
                new_tokens.push(Token::Break);
            }
            new_tokens.extend(words(part).map(Token::Word));
        }
    } else {
        new_tokens.extend(words(new_text).map(Token::Word));
    }
    // Diff on small integers rather than strings.
    let mut ids: HashMap<Token<'_>, u32> = HashMap::new();
    let mut a: Vec<u32> = Vec::with_capacity(old_tokens.len());
    let mut b: Vec<u32> = Vec::with_capacity(new_tokens.len());
    for (tokens, out) in [(&old_tokens, &mut a), (&new_tokens, &mut b)] {
        for &t in tokens {
            let next = u32::try_from(ids.len()).unwrap_or(u32::MAX);
            out.push(*ids.entry(t).or_insert(next));
        }
    }
    let pairs = matches(&a, &b);

    // The line each new token goes to.
    let mut owner_of = vec![0usize; new_tokens.len()];
    let (mut ai, mut bj) = (0usize, 0usize);
    let mut current = 0usize; // the line typing at this point belongs to
    let ends = pairs
        .iter()
        .map(|&(i, j)| (i, j, true))
        .chain(std::iter::once((old_tokens.len(), new_tokens.len(), false)));
    for (i, j, matched) in ends {
        // Unmatched new tokens bj..j replace old tokens ai..i: they go to the
        // line of the first word they replace, else where typing is.
        let replaced = (ai..i).find(|&k| matches!(old_tokens[k], Token::Word(_)));
        let owner = replaced.map_or(current, |k| owners[k]);
        owner_of[bj..j].fill(owner);
        if matched {
            owner_of[j] = owners[i];
            current = owners[i];
            ai = i + 1;
            bj = j + 1;
        }
    }
    let mut pieces: Vec<Vec<&str>> = vec![Vec::new(); old.len()];
    for (token, owner) in new_tokens.iter().zip(owner_of) {
        if let Token::Word(w) = token {
            pieces[owner].push(w);
        }
    }

    old.iter()
        .zip(pieces)
        .map(|(o, piece)| {
            if words(o).eq(piece.iter().copied()) {
                None
            } else {
                Some(piece.join(" "))
            }
        })
        .collect()
}

/// Find and replace, as 1.1.1's `Replacement` (`core/exporters.py`): the
/// text as typed (no patterns), Match capitals, Whole words only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Find {
    pub text: String,
    pub match_case: bool,
    pub whole_word: bool,
}

/// Python `re`'s IGNORECASE equivalences beyond simple lower case
/// (`sre_compile._equivalences`, Python 3.11).
const EQUIVALENT: &[(char, char)] = &[
    ('\u{131}', 'i'),
    ('\u{17f}', 's'),
    ('\u{b5}', '\u{3bc}'),
    ('\u{345}', '\u{3b9}'),
    ('\u{1fbe}', '\u{3b9}'),
    ('\u{1fd3}', '\u{390}'),
    ('\u{1fe3}', '\u{3b0}'),
    ('\u{3d0}', '\u{3b2}'),
    ('\u{3f5}', '\u{3b5}'),
    ('\u{3d1}', '\u{3b8}'),
    ('\u{3f0}', '\u{3ba}'),
    ('\u{3d6}', '\u{3c0}'),
    ('\u{3f1}', '\u{3c1}'),
    ('\u{3c2}', '\u{3c3}'),
    ('\u{3d5}', '\u{3c6}'),
    ('\u{1e9b}', '\u{1e61}'),
    ('\u{fb05}', '\u{fb06}'),
];

/// The character Python's IGNORECASE compares: the simple lower case, then
/// one member of its equivalence class.
#[must_use]
pub fn fold(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    EQUIVALENT
        .iter()
        .find(|(from, _)| *from == lower)
        .map_or(lower, |(_, to)| *to)
}

impl Find {
    /// A search for `text` with 1.1.1's defaults (any capitals, whole
    /// words).
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            match_case: false,
            whole_word: true,
        }
    }

    /// The byte ranges of each match in `text`, left to right, not
    /// overlapping. None for an empty search.
    #[must_use]
    pub fn find_in(&self, text: &str) -> Vec<Range<usize>> {
        let pattern: Vec<char> = if self.match_case {
            self.text.chars().collect()
        } else {
            self.text.chars().map(fold).collect()
        };
        let Some(&first) = pattern.first() else {
            return Vec::new();
        };
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let same = |x: char, p: char| {
            if self.match_case {
                x == p
            } else {
                fold(x) == p
            }
        };
        let mut out = Vec::new();
        let mut i = 0;
        while i + pattern.len() <= chars.len() {
            let hit = same(chars[i].1, first)
                && pattern
                    .iter()
                    .enumerate()
                    .skip(1)
                    .all(|(k, &p)| same(chars[i + k].1, p))
                && (!self.whole_word
                    || ((i == 0 || !is_word_char(chars[i - 1].1))
                        && chars
                            .get(i + pattern.len())
                            .is_none_or(|&(_, c)| !is_word_char(c))));
            if hit {
                let end = chars.get(i + pattern.len()).map_or(text.len(), |&(b, _)| b);
                out.push(chars[i].0..end);
                i += pattern.len();
            } else {
                i += 1;
            }
        }
        out
    }

    /// `text` with every match replaced by `with`, and the number replaced.
    #[must_use]
    pub fn replace_in(&self, text: &str, with: &str) -> (String, usize) {
        let found = self.find_in(text);
        if found.is_empty() {
            return (text.to_owned(), 0);
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for range in &found {
            out.push_str(&text[at..range.start]);
            out.push_str(with);
            at = range.end;
        }
        out.push_str(&text[at..]);
        (out, found.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcs_len(a: &[u8], b: &[u8]) -> usize {
        let mut row = vec![0usize; b.len() + 1];
        for &x in a {
            let mut diag = 0;
            for (j, &y) in b.iter().enumerate() {
                let up = row[j + 1];
                row[j + 1] = if x == y { diag + 1 } else { up.max(row[j]) };
                diag = up;
            }
        }
        row[b.len()]
    }

    #[test]
    fn myers_finds_a_longest_common_run() {
        let cases: &[(&str, &str)] = &[
            ("", ""),
            ("abc", ""),
            ("", "abc"),
            ("abcabba", "cbabac"),
            ("abc", "abc"),
            ("xaxbxc", "abc"),
            ("the lord is my", "lord the is my my"),
        ];
        for (a, b) in cases {
            let pairs = matches(a.as_bytes(), b.as_bytes());
            assert_eq!(pairs.len(), lcs_len(a.as_bytes(), b.as_bytes()), "{a} {b}");
            for w in pairs.windows(2) {
                assert!(w[0].0 < w[1].0 && w[0].1 < w[1].1);
            }
            for &(i, j) in &pairs {
                assert_eq!(a.as_bytes()[i], b.as_bytes()[j]);
            }
        }
    }

    #[test]
    fn past_the_bound_the_walk_still_finds_matches() {
        // Two texts with many differences but shared unique words.
        let a: Vec<u32> = (0..3000)
            .map(|i| if i % 3 == 0 { i } else { 1_000_000 })
            .collect();
        let b: Vec<u32> = (0..3000)
            .map(|i| if i % 3 == 0 { i } else { 2_000_000 })
            .collect();
        let pairs = matches(&a, &b);
        assert_eq!(pairs.len(), 1000);
        for &(i, j) in &pairs {
            assert_eq!(a[i], b[j]);
        }
    }

    #[test]
    fn clean_and_words_follow_python() {
        assert_eq!(clean("  a\u{1c}b\t\nc\u{a0} "), "a b c");
        assert_eq!(
            words(" x  y\u{2003}z ").collect::<Vec<_>>(),
            ["x", "y", "z"]
        );
        assert_eq!(word_ranges(" ab c"), [1..3, 4..5]);
        // U+200B is not white space for Python.
        assert_eq!(clean("a\u{200b}b"), "a\u{200b}b");
    }

    #[test]
    fn distribute_keeps_untouched_lines_exactly() {
        let old = [" Grace and hope.", " Faith remains."];
        assert_eq!(
            distribute(&old, "Grace and peace.\nFaith remains.", true),
            [
                Some("Grace and peace.".to_owned()),
                Some("Faith remains.".to_owned())
            ]
        );
        // Same words, other spacing: nothing changes.
        assert_eq!(
            distribute(&old, "Grace and hope.  Faith remains.", false),
            [None, None]
        );
        // Joining two lines keeps each word with its line.
        assert_eq!(
            distribute(&old, " Grace and hope. Faith stays.", true),
            [None, Some("Faith stays.".to_owned())]
        );
        // Words replacing words across two lines go to the first.
        assert_eq!(
            distribute(&["a b", "c d"], "a X d", false),
            [Some("a X".to_owned()), Some("d".to_owned())]
        );
        // Typed after a line break: the next line; before it: this line.
        assert_eq!(
            distribute(&["a b", "c d"], "a b\n\nnew c d", true),
            [None, Some("new c d".to_owned())]
        );
        assert_eq!(
            distribute(&["a b", "c d"], "a b more\n\nc d", true),
            [Some("a b more".to_owned()), None]
        );
        // Everything deleted.
        assert_eq!(
            distribute(&["a b", "c d"], "", false),
            [Some(String::new()), Some(String::new())]
        );
    }

    #[test]
    fn find_follows_python_replacement() {
        let find = Find::new("yahweh");
        assert_eq!(
            find.replace_in("Praise the name of yahweh today and forever.", "Yahweh")
                .0,
            "Praise the name of Yahweh today and forever."
        );
        let find = Find::new("Habakuk");
        assert_eq!(
            find.replace_in(" HABAKUK, habakuks Habakuk_ x", "Habakkuk"),
            (" Habakkuk, habakuks Habakuk_ x".to_owned(), 1)
        );
        let part = Find {
            text: "ab".into(),
            match_case: true,
            whole_word: false,
        };
        assert_eq!(
            part.replace_in("abab Ab aab", "x"),
            ("xx Ab ax".to_owned(), 3)
        );
        // Not overlapping, left to right.
        let aa = Find {
            text: "aa".into(),
            match_case: false,
            whole_word: false,
        };
        assert_eq!(aa.replace_in("aaaa a", "b").0, "bb a");
        // Python's IGNORECASE equivalences.
        assert_eq!(
            Find::new("psalm").replace_in("Pſalm İsaiah", "x").0,
            "x İsaiah"
        );
        assert_eq!(
            Find::new("isaiah").replace_in("İsaiah ısaiah", "x").0,
            "x x"
        );
        assert!(Find::new("").find_in("anything").is_empty());
    }
}
