//! Phase 2 gate, item 1: import a 90-minute recording and, while it is
//! processed, open and edit another sermon within the speed budgets
//! (docs/PLAN.md section 8).
//!
//! The recording is a synthetic service of tones (`tone.rs`, shared with
//! `ss-pipeline`'s kill test), written as 44.1 kHz stereo FLAC. It goes in
//! through the import commands (`import_choose`, `import_check`,
//! `import_start` with Start processing) with the real FFmpeg probe, and is
//! processed by the app's job queue and recording runner with the bundled
//! FFmpeg: decoding to the working audio, peaks and hashing in one pass,
//! chunking at silences, recognition and boundary proposals. Only the
//! speech engine is replaced, by a recognizer that measures the tones in
//! the decoded audio, so CI need not run a speech model.
//!
//! The library holds 1,000 other sermons with transcripts, as the budgets
//! assume. While the job runs, one of them is opened over and over (its
//! page, `project_view`, and its lines, read as the app reads), one of its
//! lines is saved after each opening, and a search is typed into the
//! Library a key at a time (`library_list`). Needs the bundled FFmpeg
//! (`crates/ss-media/tests/fetch-ffmpeg.sh --fetch`); skipped without it
//! unless `SS_FFMPEG_REQUIRED` is set.
//!
//! `SS_GATE_MINUTES` (default 90), `SS_GATE_CHUNK_MS` (time each chunk is
//! "recognised", default 200) and `SS_GATE_LINES` (lines in each of the
//! 1,000 sermons, default 300) scale it locally.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use ss_media::{Cancel, Ffmpeg, MediaError, MediaInfo};
use ss_pipeline::PipelineError;
use ss_pipeline::queue::Runner;
use ss_pipeline::queue::recording::{FfmpegMedia, Layout, RecordingRunner, Speech, StoreSource};
use ss_speech::Recognizer;
use ss_store::{Change, Durability};
use tauri::Manager;
use tauri_specta::Event;

use super::{JobFailed, JobFinished, JobProgress, Jobs};
use crate::import::{ImportBatch, ImportDone, ImportState, Inspect, Inspector, Picker, Queue};
use crate::library::{Library, LibraryError, LibraryPage};
use crate::sermon::SermonView;
use crate::startup::MAIN_WINDOW;
use crate::tests::{app, invoke, window};

#[path = "../../../crates/ss-pipeline/tests/common/tone.rs"]
mod tone;

fn env_number(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// The tone recognizer, one chunk at a time.
struct ToneSpeech(Mutex<tone::ToneRecognizer>);

impl Speech for ToneSpeech {
    fn with_recognizer(
        &self,
        work: &mut dyn FnMut(&mut dyn Recognizer) -> Result<(), PipelineError>,
    ) -> Result<(), PipelineError> {
        let mut recognizer = self.0.lock().unwrap();
        work(&mut *recognizer)
    }
}

/// The FFmpeg probe the app uses, with the test's bundle.
struct Probe(Ffmpeg);

impl Inspect for Probe {
    fn probe(&self, path: &Path, cancel: &Cancel) -> Result<MediaInfo, MediaError> {
        self.0.probe(path, cancel)
    }
}

/// Words for the other sermons' lines, with a long tail as in a real
/// library: a few words everywhere, most words rare. The same list as the
/// Library search budget test (`ss-store`, `search.rs`), so the two
/// measure the same library.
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

/// A library of 1,000 synthetic sermons, each with a transcript of
/// `lines` lines of 14 words.
pub(crate) fn big_library(path: &Path, lines: usize) {
    crate::testing::make_library(path, 1_000).unwrap();
    let vocab = vocabulary();
    let mut conn = rusqlite::Connection::open(path).unwrap();
    let tx = conn.transaction().unwrap();
    let ids: Vec<String> = tx
        .prepare("SELECT id FROM projects ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for id in &ids {
        tx.execute(
            "INSERT INTO cuts (project, position, id) VALUES (?1, 0, 'cut-1')",
            [id],
        )
        .unwrap();
        let cut = tx.last_insert_rowid();
        let mut insert = tx
            .prepare_cached(
                "INSERT INTO cues (cut, ord, start_ms, end_ms, text) VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .unwrap();
        for l in 0..lines {
            let words: Vec<&str> = (0..14)
                .map(|_| {
                    // Cubing a uniform number favours the common words.
                    let u = (next() % 10_000) as f64 / 10_000.0;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let i = (u * u * u * vocab.len() as f64) as usize;
                    vocab[i.min(vocab.len() - 1)].as_str()
                })
                .collect();
            let l = i64::try_from(l).unwrap();
            insert
                .execute(rusqlite::params![
                    cut,
                    l,
                    l * 4_000,
                    l * 4_000 + 3_500,
                    words.join(" ")
                ])
                .unwrap();
        }
    }
    tx.commit().unwrap();
}

fn p95(times: &[Duration]) -> Duration {
    let mut times = times.to_vec();
    times.sort();
    times[(times.len() * 95).div_ceil(100) - 1]
}

fn max(times: &[Duration]) -> Duration {
    times.iter().copied().max().unwrap_or_default()
}

/// Measurements taken while one step of the job was running.
#[derive(Default)]
struct Timings {
    open: Vec<Duration>,
    save: Vec<Duration>,
    search: Vec<Duration>,
}

#[test]
fn importing_a_90_minute_recording_while_another_sermon_is_opened_and_edited_within_budget() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let Some(ffmpeg_dir) = tone::ffmpeg_dir(&root) else {
        return;
    };
    let minutes = env_number("SS_GATE_MINUTES", 90);
    let chunk_ms = env_number("SS_GATE_CHUNK_MS", 200);
    let lines = usize::try_from(env_number("SS_GATE_LINES", 300)).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let built = Instant::now();
    big_library(&dir.path().join(crate::LIBRARY_FILE), lines);
    println!(
        "library: 1,000 sermons of {lines} lines, made in {:?}",
        built.elapsed()
    );

    // The recording, as a church's recorder might leave it.
    let source = dir.path().join("in/2026-11-29 Morning service.flac");
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    let made = Instant::now();
    let plan = tone::plan(minutes);
    tone::write_recording(&tone::ffmpeg_program(&ffmpeg_dir), &plan, &source);
    let original = ss_core::json::sha256_hex(&std::fs::read(&source).unwrap());
    println!(
        "recording: {minutes} minutes, {} MB, made in {:?}",
        std::fs::metadata(&source).unwrap().len() / 1_000_000,
        made.elapsed()
    );

    // The app, with the bundled FFmpeg and the tone recognizer.
    let app = app(&dir);
    let main = window(&app, MAIN_WINDOW);
    app.state::<Inspector>().set(Arc::new(Probe(
        Ffmpeg::in_folder(ffmpeg_dir.clone()).unwrap(),
    )));
    let mut recognizer = tone::ToneRecognizer::new();
    recognizer.delay = Duration::from_millis(chunk_ms);
    let find_dir = ffmpeg_dir.clone();
    let runner = RecordingRunner::new(
        Arc::new(app.state::<Library>().handle()) as Arc<dyn StoreSource>,
        FfmpegMedia::new(Box::new(move || Ffmpeg::in_folder(find_dir.clone()))),
        ToneSpeech(Mutex::new(recognizer)),
        Layout {
            output: dir.path().join("output"),
            search: Vec::new(),
        },
    );
    let jobs = app.state::<Jobs>();
    jobs.install(app.handle(), Arc::new(runner) as Arc<dyn Runner>)
        .unwrap();
    app.state::<Queue>().set(Arc::new(jobs.handle()));

    // The step the job is on, from its events, as the interface hears them.
    let step = Arc::new(Mutex::new("Waiting".to_owned()));
    let ended = Arc::new(Mutex::new(None::<String>));
    {
        let step = Arc::clone(&step);
        JobProgress::listen(&app, move |e| {
            *step.lock().unwrap() = e.payload.step;
        });
        let done = Arc::clone(&ended);
        JobFinished::listen(&app, move |e| {
            *done.lock().unwrap() = Some(format!("finished: {}", e.payload.status));
        });
        let done = Arc::clone(&ended);
        JobFailed::listen(&app, move |e| {
            *done.lock().unwrap() = Some(format!("failed: {}", e.payload.message));
        });
    }

    // The other sermon: its page and lines, as opening it reads them.
    let library = app.state::<Library>();
    let other = "synthetic-00001".to_owned();
    let cut = tauri::async_runtime::block_on(library.read({
        let other = other.clone();
        move |reader| Ok(reader.cuts(&other)?[0].key)
    }))
    .unwrap();
    let open = || {
        let view: SermonView =
            serde_json::from_value(invoke(&main, "project_view", json!({ "id": other })).unwrap())
                .unwrap();
        let cues = tauri::async_runtime::block_on(library.read(move |reader| {
            let cues = reader.cues(cut)?;
            let words = reader.words(cues[0].id)?;
            Ok((cues, words))
        }))
        .unwrap();
        (view, cues.0)
    };
    // Warm up, as the app does at start-up.
    let (_, cues) = open();
    assert_eq!(cues.len(), lines);

    // Import with Start processing.
    let started = Instant::now();
    let picked = vec![source.clone()];
    app.state::<Picker>()
        .set(Arc::new(move |_| Some(picked.clone())));
    let batch: ImportBatch = serde_json::from_value(
        invoke(&main, "import_choose", json!({ "source": "files" })).unwrap(),
    )
    .unwrap();
    let batch: ImportBatch = serde_json::from_value(
        invoke(&main, "import_check", json!({ "batch": batch.id })).unwrap(),
    )
    .unwrap();
    let item = &batch.items[0];
    assert_eq!(item.state, ImportState::Ready, "{}", item.message);
    let done: ImportDone = serde_json::from_value(
        invoke(
            &main,
            "import_start",
            json!({ "request": {
                "batch": batch.id,
                "items": [{
                    "id": item.id,
                    "title": item.title,
                    "serviceDate": item.date.clone().unwrap_or_else(|| "2026-11-29".into()),
                    "passage": "",
                }],
                "preacher": "Preacher One",
                "church": "Example Church",
                "recognition": { "language": "en", "speed": "balanced" },
                "process": true,
            }}),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(done.processing);
    let imported = done.added[0].clone();
    println!("import checked and started in {:?}", started.elapsed());

    // While it is processed: open the other sermon, save a line, and type
    // a search a key at a time, over and over.
    // As the search budget test types them, and a title.
    let typed = ["grace", "the road", "strand", "hope for the weary", "zzzz"];
    let mut by_step: Vec<(String, Timings)> = Vec::new();
    let mut round = 0_usize;
    let deadline = Instant::now() + Duration::from_secs(600);
    let outcome = loop {
        if let Some(outcome) = ended.lock().unwrap().clone() {
            break outcome;
        }
        assert!(Instant::now() < deadline, "processing stalled");
        let now = step.lock().unwrap().clone();
        if by_step.last().is_none_or(|(s, _)| *s != now) {
            by_step.push((now, Timings::default()));
        }
        let timings = &mut by_step.last_mut().unwrap().1;

        let t = Instant::now();
        let (view, cues) = open();
        timings.open.push(t.elapsed());
        assert_eq!(view.id, other);

        let cue = &cues[round % cues.len()];
        let text = format!("{} (edited {round})", cue.text);
        let id = cue.id;
        let t = Instant::now();
        tauri::async_runtime::block_on(library.write(move |store| {
            store.apply(
                vec![Change::SetCueText { cue: id, text }],
                Durability::Normal,
            )?;
            Ok(())
        }))
        .unwrap();
        timings.save.push(t.elapsed());

        let query = typed[round % typed.len()];
        for end in 1..=query.len() {
            let t = Instant::now();
            let page: LibraryPage = serde_json::from_value(
                invoke(
                    &main,
                    "library_list",
                    json!({ "filter": "all", "query": &query[..end], "sort": "newest", "after": null, "limit": 60 }),
                )
                .unwrap(),
            )
            .unwrap();
            timings.search.push(t.elapsed());
            if query == "grace" && end == query.len() {
                assert!(page.total > 0);
            }
        }
        round += 1;
        // A person does not type without a pause.
        std::thread::sleep(Duration::from_millis(30));
    };
    let took = started.elapsed();
    println!("{outcome} after {took:?}; {round} rounds of open, save and search");

    // The recording was processed as far as it goes without a person.
    assert_eq!(outcome, "finished: Boundaries to check");
    let (record, heard, proposals) = tauri::async_runtime::block_on(library.read({
        let imported = imported.clone();
        move |reader| {
            let record = reader.project_record(&imported)?.ok_or_else(|| {
                LibraryError::from(ss_store::StoreError::NotFound { what: "project" })
            })?;
            let heard: Vec<String> = reader
                .service_lines(&imported)?
                .iter()
                .flat_map(|l| {
                    l.text
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .collect();
            let proposals = reader
                .legacy_manifest(&imported)?
                .get("proposals")
                .and_then(|p| p.as_array().map(Vec::len))
                .unwrap_or(0);
            Ok((record, heard, proposals))
        }
    }))
    .unwrap();
    assert_eq!(
        record.duration_ms,
        Some(i64::try_from(plan.duration_ms).unwrap())
    );
    let said: Vec<&str> = plan.tones.iter().map(|t| t.word).collect();
    assert_eq!(heard, said, "the recognizer did not hear the recording");
    assert!(proposals > 0, "no boundaries proposed");
    // The original was only read.
    assert_eq!(
        ss_core::json::sha256_hex(&std::fs::read(&source).unwrap()),
        original
    );

    // The budgets, over the whole time it was processed.
    let mut all = Timings::default();
    let mut report = Vec::new();
    for (step, t) in &by_step {
        report.push(format!(
            "{step}: {} opens (p95 {:?}), {} saves (p95 {:?}), {} keystrokes (p95 {:?}, max {:?})",
            t.open.len(),
            p95(&t.open),
            t.save.len(),
            p95(&t.save),
            t.search.len(),
            p95(&t.search),
            max(&t.search),
        ));
        all.open.extend(&t.open);
        all.save.extend(&t.save);
        all.search.extend(&t.search);
    }
    let (open, save, search) = (p95(&all.open), p95(&all.save), p95(&all.search));
    report.push(format!(
        "all: open p95 {open:?} (max {:?}, budget 200 ms); save p95 {save:?} (max {:?}, budget 5 ms); \
         search p95 {search:?} per keystroke (max {:?}, budget 30 ms)",
        max(&all.open),
        max(&all.save),
        max(&all.search),
    ));
    let report = report.join("\n");
    println!("{report}");
    // Measured during decoding and during recognition, not only at the end.
    for wanted in ["Preparing the audio", "Listening to the service"] {
        assert!(
            by_step
                .iter()
                .any(|(s, t)| s.starts_with(wanted) && t.open.len() >= 3),
            "too few measurements while {wanted:?}\n{report}"
        );
    }
    assert!(open < Duration::from_millis(200), "{report}");
    assert!(save < Duration::from_millis(5), "{report}");
    assert!(search < Duration::from_millis(30), "{report}");
}
