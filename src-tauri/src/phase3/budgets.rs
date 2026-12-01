//! Gate item 1, the core's half: the speed budgets of docs/PLAN.md
//! section 8 on the gate's fixture, a 90-minute service whose sermon has
//! 1,500 lines (`fixture.rs`), in a library of 1,000 other sermons with
//! transcripts (the Phase 2 gate's library). Everything goes through the
//! same IPC the interface uses.
//!
//! Each measurement prints a `GATE3 |` row that `tools/gate/phase3.sh`
//! gathers into the gate's table. The interface's half (keystroke to
//! screen, frames while dragging, stalls, the page opening, the
//! interface's memory) is `ui/src/routes/(app)/workspace/phase3-gate.e2e.ts`.
//!
//! Opening has a budget of 200 ms in the optimised build and headroom in
//! an unoptimised one (`open_budget`); saving and searching are checked
//! against their budgets in both.
//!
//! Memory is measured in a child process that only opens the app and the
//! sermon, as its peak resident set (`VmHWM`). That is Linux only; on
//! Windows the test says it did not measure, and the real check is the
//! owner's on Windows with the whole app.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;
use tauri::test::MockRuntime;

use super::fixture::{self, CUT, PROJECT};
use crate::tests::{app, invoke, window};
use crate::transcript::{EditOutcome, TranscriptView};

type Window = tauri::WebviewWindow<MockRuntime>;

/// The budget for opening the sermon: 200 ms for the optimised build, as
/// the app ships. An unoptimised test build gets headroom, as the other
/// budget tests give it (`ss-transcript` `tests/editor.rs`): there, turning
/// 1,500 lines with their words into the page's answer alone takes about
/// 350 ms. `tools/gate/phase3.sh` and Windows CI run this test optimised
/// (`--cargo-profile startup`), where the 200 ms is checked.
fn open_budget() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_millis(1_000)
    } else {
        Duration::from_millis(200)
    }
}

/// The budget for a Library search keystroke: 30 ms optimised. The
/// unoptimised test build sits close to that on Windows runners (p95 31 ms
/// seen once), so it gets the same kind of headroom as `open_budget`; the
/// optimised gate run checks the 30 ms.
fn search_budget() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_millis(90)
    } else {
        Duration::from_millis(30)
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1_000.0
}

/// One row of the gate's table: printed, and checked when it has a budget.
struct Row {
    what: &'static str,
    times: Vec<Duration>,
    budget: Option<Duration>,
    /// What the budget is checked on: "p95" or "each".
    on: &'static str,
}

impl Row {
    fn pick(&self, q: f64) -> Duration {
        let mut t = self.times.clone();
        t.sort();
        let i = ((t.len() as f64 * q).ceil() as usize).clamp(1, t.len()) - 1;
        t[i]
    }

    fn checked(&self) -> Duration {
        if self.on == "each" {
            self.pick(1.0)
        } else {
            self.pick(0.95)
        }
    }

    fn passed(&self) -> bool {
        self.budget.is_none_or(|b| self.checked() < b)
    }

    fn print(&self) {
        let budget = self.budget.map_or_else(
            || "(no budget)".to_owned(),
            |b| format!("{} {:.0} ms", self.on, ms(b)),
        );
        let build = if cfg!(debug_assertions) {
            "debug build"
        } else {
            "optimised"
        };
        println!(
            "GATE3 | core ({build}) | {} | n {} | p50 {:.2} ms | p95 {:.2} ms | max {:.2} ms | {budget} | {}",
            self.what,
            self.times.len(),
            ms(self.pick(0.5)),
            ms(self.pick(0.95)),
            ms(self.pick(1.0)),
            if self.budget.is_none() {
                "reported"
            } else if self.passed() {
                "pass"
            } else {
                "FAIL"
            }
        );
    }
}

fn timed<T>(times: &mut Vec<Duration>, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    times.push(t.elapsed());
    out
}

fn call(main: &Window, cmd: &str, body: serde_json::Value) -> serde_json::Value {
    invoke(main, cmd, body).unwrap_or_else(|e| panic!("{cmd}: {e}"))
}

/// The 1,000-sermon library with the fixture added.
fn library(dir: &Path) {
    let path = dir.join(crate::LIBRARY_FILE);
    let built = Instant::now();
    crate::jobs::gate::big_library(&path, 300);
    fixture::add_to(&path);
    println!(
        "library: 1,000 sermons of 300 lines and the 90-minute fixture, made in {:?}",
        built.elapsed()
    );
}

/// What the interface asks for when the sermon opens at Transcript: the
/// workspace with its steps, the page's lines, and Passages to check
/// beside them. `parts` gets each command's time.
fn open_at_transcript(main: &Window, parts: &mut [Vec<Duration>; 3]) -> TranscriptView {
    let view = timed(&mut parts[0], || {
        call(main, "workspace_open", json!({ "id": PROJECT }))
    });
    assert_eq!(view["next"], "transcript", "{view}");
    let text = timed(&mut parts[1], || {
        call(main, "transcript_open", json!({ "id": PROJECT }))
    });
    let text: TranscriptView = serde_json::from_value(text).unwrap();
    assert_eq!(text.lines.len(), 1_500);
    timed(&mut parts[2], || {
        call(main, "passages_get", json!({ "id": PROJECT, "cut": CUT }))
    });
    text
}

/// What the Boundaries page asks for: the workspace, then the page with
/// the service's lines.
fn open_at_boundaries(main: &Window) {
    call(main, "workspace_open", json!({ "id": PROJECT }));
    let page = call(main, "boundaries_open", json!({ "id": PROJECT }));
    assert!(
        page["lines"].as_array().is_some_and(|l| l.len() > 1_500),
        "the service's lines"
    );
}

#[test]
fn opening_saving_and_searching_the_90_minute_sermon_are_within_budget() {
    let dir = tempfile::tempdir().unwrap();
    library(dir.path());
    let app = app(&dir);
    let main = window(&app, "main");
    let mut rows = Vec::new();

    // Opening: the first time after start-up, then again and again with
    // the sermon closed in between, as moving between sermons does.
    let mut parts: [Vec<Duration>; 3] = Default::default();
    let mut first = Vec::new();
    let view = timed(&mut first, || open_at_transcript(&main, &mut parts));
    let cut = view.cut;
    let mut again = Vec::new();
    for _ in 0..30 {
        call(&main, "transcript_close", json!({ "cut": cut }));
        timed(&mut again, || open_at_transcript(&main, &mut parts));
    }
    let [workspace, transcript, passages] = parts;
    rows.push(Row {
        what: "open the sermon at Transcript, first time",
        times: first,
        budget: Some(open_budget()),
        on: "each",
    });
    rows.push(Row {
        what: "open the sermon at Transcript",
        times: again,
        budget: Some(open_budget()),
        on: "each",
    });
    for (what, times) in [
        ("  of which workspace_open", workspace),
        (
            "  of which transcript_open (1,500 lines with words)",
            transcript,
        ),
        ("  of which passages_get", passages),
    ] {
        rows.push(Row {
            what,
            times,
            budget: None,
            on: "p95",
        });
    }
    let mut boundaries = Vec::new();
    for _ in 0..30 {
        timed(&mut boundaries, || open_at_boundaries(&main));
    }
    rows.push(Row {
        what: "open the sermon at Boundaries",
        times: boundaries,
        budget: Some(open_budget()),
        on: "each",
    });

    // Saving: one keystroke at a time into lines across the sermon, each
    // saved before the next is sent, as the editor sends them.
    let mut texts: Vec<String> = view.lines.iter().map(|l| l.text.clone()).collect();
    let mut saves = Vec::new();
    for k in 0..300 {
        let line = (k * 37) % texts.len();
        let before = texts[line].clone();
        let after = format!("{before}{}", if k % 2 == 0 { "x" } else { "" });
        let after = if after == before {
            before[..before.len() - 1].to_owned()
        } else {
            after
        };
        let out: EditOutcome = serde_json::from_value(timed(&mut saves, || {
            call(
                &main,
                "transcript_edit",
                json!({ "cut": cut, "sort": "typing",
                        "edits": [{ "id": view.lines[line].id, "before": before, "after": after }] }),
            )
        }))
        .unwrap();
        assert_eq!(out.lines[0].text, after);
        texts[line] = after;
        // A person types about ten keys a second at most.
        std::thread::sleep(Duration::from_millis(2));
    }
    rows.push(Row {
        what: "save a keystroke (transcript_edit)",
        times: saves,
        budget: Some(Duration::from_millis(5)),
        on: "p95",
    });

    // The other edits on the Transcript page, each one save: reported
    // beside the budget for a save, which is for one edit.
    let mut lines_actions = Vec::new();
    for k in 0..20 {
        let line = 100 + k * 61;
        let id = view.lines[line].id;
        let at = texts[line].find(' ').unwrap();
        let split = timed(&mut lines_actions, || {
            call(
                &main,
                "cues_act",
                json!({ "cut": cut, "action": { "kind": "split", "line": id, "at": at } }),
            )
        });
        let new = split["line"].as_u64().unwrap();
        timed(&mut lines_actions, || {
            call(
                &main,
                "cues_act",
                json!({ "cut": cut, "action": { "kind": "join", "lines": [id, new] } }),
            )
        });
    }
    rows.push(Row {
        what: "split or join a line (cues_act)",
        times: lines_actions,
        budget: None,
        on: "p95",
    });

    // The fixture has no `[inaudible]` and no Bible reference: lines are
    // marked hard to hear first, as a person does.
    let mut flags = Vec::new();
    for k in 0..30 {
        timed(&mut flags, || {
            call(
                &main,
                "passages_act",
                json!({ "id": PROJECT, "cut": CUT, "action": { "action": "flag", "line": 7 + k * 49 } }),
            )
        });
    }
    rows.push(Row {
        what: "mark a line hard to hear (passages_act)",
        times: flags,
        budget: None,
        on: "p95",
    });
    let mut passages = Vec::new();
    for _ in 0..20 {
        let list = call(&main, "passages_get", json!({ "id": PROJECT, "cut": CUT }));
        let item = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["resolved"] == false)
            .unwrap()["id"]
            .clone();
        timed(&mut passages, || {
            call(
                &main,
                "passages_act",
                json!({ "id": PROJECT, "cut": CUT, "action": { "action": "keep", "id": item } }),
            )
        });
    }
    rows.push(Row {
        what: "Keep a passage (passages_act)",
        times: passages,
        budget: None,
        on: "p95",
    });

    call(
        &main,
        "vocabulary_set_options",
        json!({ "cut": cut, "hints": null, "policy": "approved" }),
    );
    let mut corrections = Vec::new();
    for find in ["lantern", "neighbour", "harvest", "bridge", "river"] {
        let view = call(
            &main,
            "vocabulary_set_correction",
            json!({ "cut": cut, "correction": { "id": "", "find": find, "replace": format!("{find}s"),
                    "approved": false, "matchCase": false, "wholeWord": true } }),
        );
        let mut rule = view["corrections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["find"] == find)
            .unwrap()
            .clone();
        rule["approved"] = json!(true);
        call(
            &main,
            "vocabulary_set_correction",
            json!({ "cut": cut, "correction": rule }),
        );
        let applied = timed(&mut corrections, || {
            call(&main, "vocabulary_apply", json!({ "cut": cut }))
        });
        let changed = applied["outcome"]["lines"].as_array().unwrap().len();
        assert!(changed > 20, "{find}: {changed} lines");
    }
    rows.push(Row {
        what: "apply a correction to about 100 lines (vocabulary_apply)",
        times: corrections,
        budget: None,
        on: "p95",
    });

    // Library search, a key at a time, with the fixture's words in it.
    let mut search = Vec::new();
    for query in [
        "grace",
        "the road",
        "strand",
        "hope for the weary",
        "zzzz",
        "shepherd",
        "lanterns",
    ] {
        for end in 1..=query.len() {
            let page = timed(&mut search, || {
                call(
                    &main,
                    "library_list",
                    json!({ "filter": "all", "query": &query[..end], "sort": "newest", "after": null, "limit": 60 }),
                )
            });
            if end == query.len() && query == "lanterns" {
                let found = page["items"].as_array().unwrap();
                assert!(found.iter().any(|i| i["id"] == PROJECT), "{page}");
            }
        }
    }
    rows.push(Row {
        what: "Library search per keystroke (library_list)",
        times: search,
        budget: Some(search_budget()),
        on: "p95",
    });

    for row in &rows {
        row.print();
    }
    let failed: Vec<&str> = rows
        .iter()
        .filter(|r| !r.passed())
        .map(|r| r.what)
        .collect();
    assert!(failed.is_empty(), "over budget: {failed:?}");
}

// ---------------------------------------------------------------------------
// Memory
// ---------------------------------------------------------------------------

const MEMORY_DIR: &str = "SS_PHASE3_MEMORY_DIR";

/// Peak and current resident set of this process in kB (Linux).
fn resident_kb() -> Option<(u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| {
        status
            .lines()
            .find(|l| l.starts_with(name))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
    };
    Some((field("VmHWM:")?, field("VmRSS:")?))
}

/// The child: starts the app on the library, opens the sermon with every
/// panel the Transcript and Boundaries pages show, and says how much memory
/// it took. Runs only when the test below starts it.
#[test]
#[ignore = "started by memory_with_the_90_minute_sermon_open_is_under_400_mb"]
fn memory_child() {
    let Some(dir) = std::env::var_os(MEMORY_DIR) else {
        return;
    };
    let dir = tempfile::TempDir::new_in(&dir).unwrap();
    std::fs::rename(
        Path::new(dir.path())
            .parent()
            .unwrap()
            .join(crate::LIBRARY_FILE),
        dir.path().join(crate::LIBRARY_FILE),
    )
    .unwrap();
    let app = app(&dir);
    let main = window(&app, "main");
    call(
        &main,
        "library_list",
        json!({ "filter": "all", "query": "", "sort": "newest", "after": null, "limit": 60 }),
    );
    if let Some((peak, rss)) = resident_kb() {
        println!("started {peak} {rss}");
    }
    let view = open_at_transcript(&main, &mut Default::default());
    let cut = view.cut;
    call(&main, "project_view", json!({ "id": PROJECT }));
    for cmd in [
        "transcript_readable",
        "transcript_spelling",
        "transcript_versions",
        "cues_view",
        "vocabulary_get",
    ] {
        call(&main, cmd, json!({ "cut": cut }));
    }
    call(&main, "speakers_get", json!({ "id": PROJECT, "cut": CUT }));
    open_at_boundaries(&main);
    // A few edits, so the undo history and the session are in use.
    for k in 0..50 {
        let line = &view.lines[k * 29];
        call(
            &main,
            "transcript_edit",
            json!({ "cut": cut, "sort": "typing",
                    "edits": [{ "id": line.id, "before": line.text, "after": format!("{} ok", line.text) }] }),
        );
    }
    match resident_kb() {
        Some((peak, rss)) => println!("opened {peak} {rss}"),
        None => println!("unmeasured"),
    }
}

#[test]
fn memory_with_the_90_minute_sermon_open_is_under_400_mb() {
    let dir = tempfile::tempdir().unwrap();
    library(dir.path());
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "phase3::budgets::memory_child",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(MEMORY_DIR, dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "the child failed");
    let mut started = None;
    let mut opened = None;
    let mut unmeasured = false;
    for line in BufReader::new(&out.stdout[..]).lines() {
        let line = line.unwrap();
        let numbers = |rest: &str| -> Option<(u64, u64)> {
            let mut n = rest.split_whitespace().map(|v| v.parse::<u64>().ok());
            Some((n.next()??, n.next()??))
        };
        if let Some(rest) = line.rsplit_once("started ").map(|(_, r)| r) {
            started = numbers(rest);
        } else if let Some(rest) = line.rsplit_once("opened ").map(|(_, r)| r) {
            opened = numbers(rest);
        } else if line.contains("unmeasured") {
            unmeasured = true;
        }
    }
    if unmeasured {
        println!(
            "GATE3 | core | memory with the sermon open | not measured on this system | 400 MB | not measured"
        );
        return;
    }
    let (peak, rss) = opened.expect("the child said how much memory it used");
    let (start_peak, _) = started.unwrap_or((0, 0));
    let mb = |kb: u64| kb as f64 / 1_024.0;
    let passed = peak < 400 * 1_024;
    println!(
        "GATE3 | core | memory with the sermon open (peak resident, Linux) | started {:.0} MB | peak {:.0} MB | now {:.0} MB | 400 MB | {}",
        mb(start_peak),
        mb(peak),
        mb(rss),
        if passed { "pass" } else { "FAIL" }
    );
    assert!(passed, "peak {:.0} MB", mb(peak));
}
