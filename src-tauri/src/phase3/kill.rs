//! Gate item 3: killed while editing, the app loses at most the one action
//! in flight. P3-05's test kills it while typing
//! (`transcript::tests::typing_killed_loses_at_most_the_keystroke_being_saved`);
//! these kill it in the same way during the other edits of the Transcript
//! page, on the gate's 1,500-line sermon (`fixture.rs`):
//!
//! - Lines and timings: joining and splitting lines;
//! - Names and words: applying a correction;
//! - Passages to check: Keep, Change, and marking a line hard to hear.
//!
//! A child process does one action after another, each saved before the
//! next starts, saying `doing n` before it starts and `done n` once it is
//! saved. It is killed just after an action, or while one is on its way.
//! After the kill the library must be exactly as it was after some number
//! of actions `k`, with every action said done kept (`k >= done`) and at
//! most the one in flight lost (`k >= doing - 1`); and Undo must take it
//! back one action, so the undo history survived too. The states to
//! compare with come from doing the same actions in this process.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use ss_store::Store;
use ss_transcript::Editor;

use super::fixture::{self, CUT, PROJECT};
use crate::passages::{PassageAction, find_references};
use crate::transcript::{LineView, Transcripts, open_blocking, undo_blocking};
use crate::vocabulary::{CorrectionPolicy, CorrectionView};

const CHILD_DIR: &str = "SS_PHASE3_KILL_DIR";
const CHILD_KIND: &str = "SS_PHASE3_KILL_KIND";
const ACTIONS: usize = 24;

/// Words of the fixture's sermon a correction is made for, one each
/// action. A correction adds an "s", so no later word is made by an
/// earlier one.
const WORDS: [&str; ACTIONS] = [
    "shepherd",
    "lantern",
    "river",
    "neighbour",
    "door",
    "seed",
    "table",
    "bridge",
    "stranger",
    "bread",
    "promise",
    "song",
    "path",
    "farmer",
    "friend",
    "harvest",
    "road",
    "evening",
    "square",
    "light",
    "patience",
    "story",
    "cost",
    "night",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Lines,
    Correction,
    Passage,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Lines => "lines",
            Self::Correction => "correction",
            Self::Passage => "passage",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "lines" => Self::Lines,
            "correction" => Self::Correction,
            _ => Self::Passage,
        }
    }
}

/// The fixture's library at `path`, ready for `kind`.
fn setup(path: &Path, kind: Kind) {
    fixture::add_to(path);
    if kind == Kind::Correction {
        let s = Session::open(path);
        crate::vocabulary::set_options_blocking(
            &s.transcripts,
            &s.store,
            s.cut,
            None,
            Some(CorrectionPolicy::Approved),
        )
        .unwrap();
        s.store.close().unwrap();
    }
    if kind == Kind::Passage {
        // The fixture's lines have no `[inaudible]` and no Bible reference:
        // a person marks 30 lines as hard to hear first.
        let store = Store::open(path).unwrap();
        for k in 0..30 {
            crate::passages::act(
                &store,
                PROJECT,
                CUT,
                &PassageAction::Flag { line: 5 + k * 45 },
            )
            .unwrap();
        }
        store.close().unwrap();
    }
}

struct Session {
    store: Store,
    transcripts: Transcripts,
    cut: i64,
    /// The lines as first opened.
    lines: Vec<LineView>,
}

impl Session {
    fn open(path: &Path) -> Self {
        let store = Store::open(path).unwrap();
        let transcripts = Transcripts::default();
        let view = open_blocking(&transcripts, &store, PROJECT).unwrap();
        Self {
            cut: i64::from(view.cut),
            lines: view.lines,
            store,
            transcripts,
        }
    }

    /// Action `n`, saved before it returns.
    fn act(&self, kind: Kind, n: usize) {
        match kind {
            Kind::Lines => {
                // Lines far apart, so every action changes lines no other did.
                let i = 10 + n * 60;
                let action = if n.is_multiple_of(2) {
                    crate::cues::LineAction::Join {
                        lines: vec![self.lines[i].id, self.lines[i + 1].id],
                    }
                } else {
                    let at = self.lines[i].text.find(' ').unwrap();
                    crate::cues::LineAction::Split {
                        line: self.lines[i].id,
                        at: u32::try_from(at).unwrap(),
                    }
                };
                crate::cues::act_blocking(&self.transcripts, &self.store, self.cut, &action)
                    .unwrap();
            }
            Kind::Correction => {
                let find = WORDS[n];
                let view = crate::vocabulary::set_correction_blocking(
                    &self.transcripts,
                    &self.store,
                    self.cut,
                    CorrectionView {
                        id: String::new(),
                        find: find.into(),
                        replace: format!("{find}s"),
                        approved: false,
                        match_case: false,
                        whole_word: true,
                    },
                )
                .unwrap();
                let mut rule = view
                    .corrections
                    .into_iter()
                    .find(|c| c.find == find)
                    .unwrap();
                rule.approved = true;
                crate::vocabulary::set_correction_blocking(
                    &self.transcripts,
                    &self.store,
                    self.cut,
                    rule,
                )
                .unwrap();
                let applied =
                    crate::vocabulary::apply_blocking(&self.transcripts, &self.store, self.cut)
                        .unwrap();
                assert!(!applied.outcome.lines.is_empty(), "{find} changed nothing");
            }
            Kind::Passage if n % 3 == 2 => {
                // Lines the setup did not mark (those are 5 more than a
                // multiple of 5; these 3 more).
                let line = u32::try_from(703 + n * 25).unwrap();
                crate::passages::act(&self.store, PROJECT, CUT, &PassageAction::Flag { line })
                    .unwrap();
            }
            Kind::Passage => {
                let editor = Editor::open(&self.store, self.cut).unwrap();
                let item = editor
                    .passages(&find_references)
                    .unwrap()
                    .items
                    .into_iter()
                    .find(|i| !i.resolved)
                    .unwrap();
                let action = if n.is_multiple_of(3) {
                    PassageAction::Keep { id: item.id }
                } else {
                    PassageAction::Change {
                        id: item.id,
                        text: Some(format!("{} (checked {n})", item.text.trim())),
                        listened: false,
                    }
                };
                crate::passages::act(&self.store, PROJECT, CUT, &action).unwrap();
            }
        }
    }
}

/// Everything an action can change: the shown lines with their text,
/// times and marks, the hidden lines, and which passages are checked.
#[derive(Debug, PartialEq)]
struct Snapshot {
    lines: Vec<(String, i64, i64, bool, bool)>,
    hidden: usize,
    resolved: Vec<(String, bool)>,
}

fn snapshot(store: &Store, cut: i64) -> Snapshot {
    let reader = store.reader().unwrap();
    let lines = reader
        .cues(cut)
        .unwrap()
        .into_iter()
        .map(|c| (c.text, c.start_ms, c.end_ms, c.human_edited, c.checked))
        .collect();
    let hidden = reader.hidden_cues(cut).unwrap().len();
    let resolved = Editor::open(store, cut)
        .unwrap()
        .passages(&find_references)
        .unwrap()
        .items
        .into_iter()
        .map(|i| (i.id, i.resolved))
        .collect();
    Snapshot {
        lines,
        hidden,
        resolved,
    }
}

/// The child: does the actions, saying `doing n` and `done n`. Runs only
/// when `killed_during` starts it.
#[test]
#[ignore = "started by the kill tests below"]
fn kill_child() {
    let (Some(dir), Some(kind)) = (std::env::var_os(CHILD_DIR), std::env::var(CHILD_KIND).ok())
    else {
        return;
    };
    let kind = Kind::from_name(&kind);
    let s = Session::open(&Path::new(&dir).join("library.sqlite3"));
    let mut out = std::io::stdout().lock();
    for n in 0..ACTIONS {
        writeln!(out, "doing {}", n + 1).unwrap();
        out.flush().unwrap();
        s.act(kind, n);
        writeln!(out, "done {}", n + 1).unwrap();
        out.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    // Wait to be killed.
    std::thread::sleep(std::time::Duration::from_secs(60));
}

fn number(line: &str, word: &str) -> Option<usize> {
    line.rsplit_once(word)
        .and_then(|(_, n)| n.trim().parse().ok())
}

/// The library after `k` actions and an Undo, with nothing killed, from
/// the copy kept after the `k`th action. (Undo puts the words back; a line
/// it touched stays marked as edited by a person, so this is not always
/// the state after `k - 1` actions.)
fn undone_after(copies: &Path, k: usize) -> Snapshot {
    let s = Session::open(&copies.join(format!("{k}.sqlite3")));
    undo_blocking(&s.transcripts, &s.store, s.cut, false).unwrap();
    snapshot(&s.store, s.cut)
}

fn killed_during(kind: Kind) {
    // The library after 0, 1, 2, ... actions, done here.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    setup(&path, kind);
    let s = Session::open(&path);
    let mut states = vec![snapshot(&s.store, s.cut)];
    for n in 0..ACTIONS {
        s.act(kind, n);
        states.push(snapshot(&s.store, s.cut));
        assert_ne!(states[n + 1], states[n], "action {n} changed nothing");
        let copy = dir.path().join(format!("{}.sqlite3", n + 1));
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
            .unwrap();
    }
    drop(s);
    let copies = dir;

    // Killed just after an action was saved, and while one is on its way.
    for (kill_at, while_doing) in [
        (1usize, false),
        (6, true),
        (11, true),
        (17, false),
        (22, true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.sqlite3");
        setup(&path, kind);
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "phase3::kill::kill_child",
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD_DIR, dir.path())
            .env(CHILD_KIND, kind.name())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let (mut doing, mut done) = (0usize, 0usize);
        let mut killed = false;
        for line in lines.by_ref() {
            let line = line.unwrap();
            if let Some(n) = number(&line, "doing ") {
                doing = n;
            } else if let Some(n) = number(&line, "done ") {
                done = n;
            }
            if (if while_doing { doing } else { done }) >= kill_at {
                child.kill().unwrap();
                killed = true;
                break;
            }
        }
        // What the child wrote before it died is still in the pipe.
        for line in lines {
            let Ok(line) = line else { break };
            if let Some(n) = number(&line, "doing ") {
                doing = doing.max(n);
            } else if let Some(n) = number(&line, "done ") {
                done = done.max(n);
            }
        }
        child.wait().unwrap();
        assert!(killed, "{kind:?}: the child never reached action {kill_at}");

        let s = Session::open(&path);
        let now = snapshot(&s.store, s.cut);
        let kept = states
            .iter()
            .position(|st| *st == now)
            .unwrap_or_else(|| panic!("{kind:?}: the library is not as after any action"));
        assert!(
            kept >= done,
            "{kind:?}: a saved action was lost: done {done}, kept {kept}, doing {doing}"
        );
        assert!(
            kept <= doing && doing - kept <= 1,
            "{kind:?}: doing {doing}, kept {kept}: more than the action in flight lost"
        );
        // The undo history survived: Undo takes back the last action kept,
        // as it does when nothing was killed.
        if kept > 0 {
            undo_blocking(&s.transcripts, &s.store, s.cut, false).unwrap();
            let undone = snapshot(&s.store, s.cut);
            let want = &undone_after(copies.path(), kept);
            let differ: Vec<_> = undone
                .lines
                .iter()
                .zip(&want.lines)
                .filter(|(a, b)| a != b)
                .take(3)
                .collect();
            assert!(
                undone == *want,
                "{kind:?}: Undo after the kill: lines {} and {}, hidden {} and {}, first lines that differ {differ:?}",
                undone.lines.len(),
                want.lines.len(),
                undone.hidden,
                want.hidden,
            );
        }
        println!(
            "GATE3 | kill | {} | killed {} action {kill_at}: doing {doing}, done {done}, kept {kept} | at most 1 lost | pass",
            kind.name(),
            if while_doing {
                "while doing"
            } else {
                "just after"
            },
        );
    }
}

#[test]
fn killed_while_joining_and_splitting_lines_loses_at_most_that_action() {
    killed_during(Kind::Lines);
}

#[test]
fn killed_while_applying_a_correction_loses_at_most_that_action() {
    killed_during(Kind::Correction);
}

#[test]
fn killed_while_checking_passages_loses_at_most_that_action() {
    killed_during(Kind::Passage);
}
