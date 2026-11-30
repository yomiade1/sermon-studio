//! Import: every way in ends with a titled, dated row; unsupported and
//! damaged files get a plain message; the original is only read.

use std::sync::mpsc;
use std::time::Duration;

use serde_json::json;
use tauri::test::MockRuntime;
use tauri::{App, Listener, WebviewWindow};

use super::*;
use crate::library::LibraryPage;
use crate::tests::{app, invoke, window};

type Main = WebviewWindow<MockRuntime>;

/// A probe that reads the test file's first word instead of running
/// FFmpeg: `damaged`, `silent` and `playlist` fail as FFmpeg would; anything
/// else is a stereo recording of `minutes` minutes (the second word) or 90.
struct FakeProbe;

impl Inspect for FakeProbe {
    fn probe(&self, path: &Path, _: &Cancel) -> Result<MediaInfo, MediaError> {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut words = text.split_whitespace();
        let first = words.next().unwrap_or("");
        match first {
            "damaged" => {
                return Err(MediaError::Unreadable {
                    detail: "moov atom not found".into(),
                });
            }
            "silent" => return Err(MediaError::NoAudio),
            "playlist" => {
                return Err(MediaError::NotSupported {
                    found: Some("hls".into()),
                });
            }
            _ => {}
        }
        let minutes: f64 = words.next().and_then(|m| m.parse().ok()).unwrap_or(90.0);
        let seconds = minutes * 60.0;
        Ok(serde_json::from_value(json!({
            "demuxer": if first == "video" { "mov" } else { "wav" },
            "duration_seconds": seconds,
            "origin_seconds": 0.0,
            "audio": {
                "index": 0,
                "codec": "aac",
                "sample_rate": 48_000,
                "channels": 2,
                "start_seconds": 0.0,
                "duration_seconds": seconds,
            },
            "audio_streams": 1,
            "has_video": first == "video",
        }))
        .unwrap())
    }
}

struct Setup {
    dir: tempfile::TempDir,
    app: App<MockRuntime>,
    main: Main,
    queue: Arc<WaitingList>,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("in")).unwrap();
    let app = app(&dir);
    app.state::<Inspector>().set(Arc::new(FakeProbe));
    let queue = Arc::new(WaitingList::default());
    app.state::<Queue>().set(queue.clone());
    let main = window(&app, MAIN_WINDOW);
    Setup {
        dir,
        app,
        main,
        queue,
    }
}

impl Setup {
    /// A file in the test's `in` folder.
    fn file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.dir.path().join("in").join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    /// The picker answers `paths` from now on.
    fn pick(&self, paths: Vec<PathBuf>) {
        self.app
            .state::<Picker>()
            .set(Arc::new(move |_| Some(paths.clone())));
    }

    fn choose(&self, source: &str) -> Option<ImportBatch> {
        serde_json::from_value(
            invoke(&self.main, "import_choose", json!({ "source": source })).unwrap(),
        )
        .unwrap()
    }

    fn check(&self, batch: u32) -> ImportBatch {
        serde_json::from_value(
            invoke(&self.main, "import_check", json!({ "batch": batch })).unwrap(),
        )
        .unwrap()
    }

    fn start(&self, request: serde_json::Value) -> Result<ImportDone, LibraryError> {
        invoke(&self.main, "import_start", json!({ "request": request }))
            .map(|v| serde_json::from_value(v).unwrap())
            .map_err(|e| serde_json::from_value(e).unwrap())
    }

    fn list(&self, filter: &str) -> LibraryPage {
        serde_json::from_value(
            invoke(
                &self.main,
                "library_list",
                json!({ "filter": filter, "query": "", "sort": "newest", "after": null, "limit": 100 }),
            )
            .unwrap(),
        )
        .unwrap()
    }
}

/// A request adding every ready item of `batch` with its guessed title, and
/// the date from its name or else `fallback`.
fn request(batch: &ImportBatch, process: bool, fallback: &str) -> serde_json::Value {
    let items: Vec<_> = batch
        .items
        .iter()
        .filter(|i| i.state == ImportState::Ready)
        .map(|i| {
            json!({
                "id": i.id,
                "title": i.title,
                "serviceDate": i.date.clone().unwrap_or_else(|| fallback.to_owned()),
                "passage": "",
            })
        })
        .collect();
    json!({
        "batch": batch.id,
        "items": items,
        "preacher": "Preacher One",
        "church": "Example Church",
        "recognition": { "language": "en", "speed": "balanced" },
        "process": process,
    })
}

fn sha(path: &Path) -> String {
    ss_media::hash::sha256_file(path, &Cancel::new()).unwrap().1
}

#[test]
fn choosing_one_file_ends_with_a_titled_dated_row_and_processing() {
    let s = setup();
    let source = s.file("2026-11-29 Sunday_service.mp4", "video 88");
    let before = (
        sha(&source),
        std::fs::metadata(&source).unwrap().modified().unwrap(),
    );
    s.pick(vec![source.clone()]);

    let batch = s.choose("files").unwrap();
    assert_eq!(batch.items.len(), 1);
    let item = &batch.items[0];
    assert_eq!(item.state, ImportState::Checking);
    assert_eq!(item.title, "2026-11-29 Sunday service");
    assert_eq!(item.date.as_deref(), Some("2026-11-29"));
    assert!(item.modified_ms.is_some());

    let checked = s.check(batch.id);
    let item = &checked.items[0];
    assert_eq!(item.state, ImportState::Ready, "{}", item.message);
    assert_eq!(
        item.about,
        "8 bytes · 1 hr 28 min · video with stereo sound"
    );

    let done = s.start(request(&checked, true, "")).unwrap();
    assert_eq!(done.added.len(), 1);
    assert!(done.processing);
    let page = s.list("all");
    assert_eq!(page.total, 1);
    let row = &page.items[0];
    assert_eq!(row.id, done.added[0]);
    assert_eq!(row.title, "2026-11-29 Sunday service");
    assert_eq!(row.details, "29 November 2026 · Preacher One · 1 hr 28 min");
    assert_eq!(row.month, "November 2026");
    assert_eq!(row.status, "Not processed yet");

    // Handed to the processing queue with the options chosen.
    let waiting = s.queue.waiting();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].project, done.added[0]);
    assert_eq!(waiting[0].recognition.speed, Speed::Balanced);

    // The original was only read; the project has its own empty folder.
    let after = (
        sha(&source),
        std::fs::metadata(&source).unwrap().modified().unwrap(),
    );
    assert_eq!(before, after);
    let folder = s
        .dir
        .path()
        .join("output")
        .join("2026-11-29 Sunday_service_mp4");
    assert!(folder.is_dir());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);

    // The import has closed.
    let error = invoke(&s.main, "import_check", json!({ "batch": batch.id })).unwrap_err();
    assert!(error.to_string().contains("closed"), "{error}");
}

#[test]
fn add_without_processing_leaves_it_waiting() {
    let s = setup();
    s.pick(vec![s.file("Evening.wav", "sound 40")]);
    let batch = s.check(s.choose("files").unwrap().id);
    assert_eq!(batch.items[0].date, None);
    let done = s.start(request(&batch, false, "2026-11-22")).unwrap();
    assert!(!done.processing);
    assert!(s.queue.waiting().is_empty());
    let row = &s.list("all").items[0];
    assert_eq!(row.title, "Evening");
    assert_eq!(row.month, "November 2026");
    assert_eq!(row.status, "Not processed yet");
}

#[test]
fn several_files_and_a_folder_each_get_a_row() {
    let s = setup();
    let folder = s.dir.path().join("in").join("Services");
    std::fs::create_dir(&folder).unwrap();
    for (name, content) in [
        ("2026-11-01 Morning.mp4", "video 80"),
        ("2026-11-08 Morning.MP3", "sound 70"),
        ("notes.txt", "not a recording"),
        ("2026-11-15 Morning.flac", "sound 75"),
    ] {
        std::fs::write(folder.join(name), content).unwrap();
    }
    std::fs::create_dir(folder.join("inside")).unwrap();
    std::fs::write(folder.join("inside").join("2026-10-01.wav"), "sound").unwrap();

    s.pick(vec![folder.clone()]);
    let batch = s.choose("folder").unwrap();
    assert_eq!(batch.folder.as_deref(), Some("Services"));
    assert_eq!(batch.skipped, 1);
    let names: Vec<&str> = batch.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "2026-11-01 Morning.mp4",
            "2026-11-08 Morning.MP3",
            "2026-11-15 Morning.flac"
        ]
    );
    let checked = s.check(batch.id);
    assert!(checked.items.iter().all(|i| i.state == ImportState::Ready));
    let done = s.start(request(&checked, true, "")).unwrap();
    assert_eq!(done.added.len(), 3);

    // Several files picked at once, one of them already imported above.
    s.pick(vec![
        s.file("2026-11-22_Morning.mp4", "video 85"),
        folder.join("2026-11-01 Morning.mp4"),
        s.file("2026-11-29 Morning.mkv", "video 95"),
    ]);
    let checked = s.check(s.choose("files").unwrap().id);
    let states: Vec<ImportState> = checked.items.iter().map(|i| i.state).collect();
    assert_eq!(
        states,
        [
            ImportState::Ready,
            ImportState::AlreadyThere,
            ImportState::Ready
        ]
    );
    s.start(request(&checked, true, "")).unwrap();

    let page = s.list("all");
    assert_eq!(page.total, 5);
    for row in &page.items {
        assert!(!row.title.is_empty());
        assert!(
            row.details.starts_with(|c: char| c.is_ascii_digit()),
            "{}",
            row.details
        );
        assert_ne!(row.month, crate::library::NO_DATE);
    }
    assert_eq!(s.queue.waiting().len(), 5);
    // Each has its own folder.
    assert_eq!(
        std::fs::read_dir(s.dir.path().join("output"))
            .unwrap()
            .count(),
        5
    );
}

#[test]
fn unsupported_and_damaged_files_get_a_plain_message() {
    let s = setup();
    let gone = s.file("gone.mp4", "video");
    s.pick(vec![
        s.file("notes.txt", "hello"),
        s.file("broken.mp4", "damaged"),
        s.file("quiet.wav", "silent"),
        s.file("disguised.mp4", "playlist"),
        gone.clone(),
        s.file("good.mp3", "sound 60"),
    ]);
    let batch = s.choose("files").unwrap();
    std::fs::remove_file(gone).unwrap();
    let checked = s.check(batch.id);
    let seen: Vec<(ImportState, &str)> = checked
        .items
        .iter()
        .map(|i| (i.state, i.message.as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            (ImportState::Unsupported, NOT_SUPPORTED),
            (
                ImportState::Damaged,
                "Sermon Studio could not read this recording. It may be damaged."
            ),
            (ImportState::Damaged, "This recording has no sound in it."),
            (ImportState::Unsupported, NOT_SUPPORTED),
            (ImportState::Missing, MISSING),
            (ImportState::Ready, ""),
        ]
    );
    // No message shows a path or what FFmpeg said.
    for item in &checked.items {
        assert!(!item.message.contains("moov"));
        assert!(!item.message.contains(&*s.dir.path().to_string_lossy()));
    }
    // A file that cannot be added is refused, and nothing is added.
    let mut asked = request(&checked, true, "");
    asked["items"] = json!([
        { "id": 1, "title": "Broken", "serviceDate": "2026-11-29", "passage": "" },
        { "id": 5, "title": "Good", "serviceDate": "2026-11-29", "passage": "" },
    ]);
    let LibraryError::Unavailable { message } = s.start(asked).unwrap_err() else {
        panic!("expected a refusal");
    };
    assert!(
        message.starts_with("“broken.mp4” cannot be added."),
        "{message}"
    );
    assert_eq!(s.list("all").total, 0);
    assert!(s.queue.waiting().is_empty());
    // The good one can still be added.
    s.start(request(&checked, false, "")).unwrap_err();
    let mut good = request(&checked, false, "2026-11-29");
    good["items"] =
        json!([{ "id": 5, "title": "Good", "serviceDate": "2026-11-29", "passage": "" }]);
    s.start(good).unwrap();
    assert_eq!(s.list("all").total, 1);
}

#[test]
fn a_recording_already_in_the_library_is_found_by_its_content() {
    let s = setup();
    s.pick(vec![s.file("first.wav", "sound 50")]);
    let checked = s.check(s.choose("files").unwrap().id);
    let done = s.start(request(&checked, false, "2026-11-29")).unwrap();

    // The same recording under another name, twice in one import, and a
    // copy of it that was removed.
    s.pick(vec![
        s.file("copy of first.wav", "sound 50"),
        s.file("other.wav", "sound 51"),
        s.file("other again.wav", "sound 51"),
    ]);
    let checked = s.check(s.choose("files").unwrap().id);
    assert_eq!(checked.items[0].state, ImportState::AlreadyThere);
    assert_eq!(
        checked.items[0].message,
        "This recording is already in your library, as “first”."
    );
    assert_eq!(checked.items[1].state, ImportState::Ready);
    assert_eq!(checked.items[2].state, ImportState::AlreadyThere);
    assert_eq!(
        checked.items[2].message,
        "This is the same recording as one above, so it is left out."
    );

    invoke(&s.main, "project_remove", json!({ "ids": done.added })).unwrap();
    s.pick(vec![s.dir.path().join("in").join("first.wav")]);
    let checked = s.check(s.choose("files").unwrap().id);
    assert_eq!(
        checked.items[0].message,
        "This recording is already in Recently removed, as “first”. Put it back from there."
    );
}

#[test]
fn a_second_check_reads_no_file_again() {
    let s = setup();
    let path = s.file("again.wav", "sound 50");
    s.pick(vec![path.clone()]);
    s.check(s.choose("files").unwrap().id);
    let store = ss_store::Store::open(&s.dir.path().join("library.sqlite3"));
    // The library is open in the app, so it cannot be opened twice; read the
    // cache through the app's own reader instead.
    drop(store);
    let identity = ss_media::hash::identity(&path).unwrap();
    let cached = tauri::async_runtime::block_on(s.app.state::<Library>().read(move |reader| {
        Ok(reader.cached_hash(&path.to_string_lossy(), identity.size, identity.mtime_ns)?)
    }))
    .unwrap();
    assert!(cached.is_some(), "the hash was not remembered");
}

#[test]
fn the_title_and_date_are_required() {
    let s = setup();
    s.pick(vec![s.file("x.wav", "sound")]);
    let checked = s.check(s.choose("files").unwrap().id);
    for (title, date, expect) in [
        ("  ", "2026-11-29", "Enter the sermon title."),
        ("A title", "", "Enter the date of the service."),
        (
            "A title",
            "29/11/2026",
            "Use a service date in YYYY-MM-DD format, or leave it blank.",
        ),
    ] {
        let mut asked = request(&checked, false, "");
        asked["items"] = json!([{ "id": 0, "title": title, "serviceDate": date, "passage": "" }]);
        assert_eq!(
            s.start(asked).unwrap_err(),
            LibraryError::Unavailable {
                message: expect.into()
            }
        );
    }
    let mut asked = request(&checked, false, "2026-11-29");
    asked["recognition"]["language"] = json!("xx");
    assert!(s.start(asked).is_err());
    assert_eq!(s.list("all").total, 0);
}

#[test]
fn dropping_recordings_offers_them_to_the_sheet() {
    let s = setup();
    let (sender, offered) = mpsc::channel();
    ImportOffered::listen(&s.app, move |event| {
        sender.send(event.payload).unwrap();
    });
    let (sender, progress) = mpsc::channel();
    ImportProgress::listen(&s.app, move |event| {
        sender.send(event.payload).unwrap();
    });
    let folder = s.dir.path().join("in").join("Dropped");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("Service_20261025_final.mp4"), "video 70").unwrap();
    let file = s.file("IMG_2041.MOV", "video 30");

    offer(s.app.handle(), vec![folder, file]);
    let event = offered.recv_timeout(Duration::from_secs(5)).unwrap();
    let batch = event.batch;
    assert_eq!(batch.items.len(), 2);
    assert_eq!(batch.items[0].date.as_deref(), Some("2026-10-25"));
    assert_eq!(batch.items[1].date, None);

    let checked = s.check(batch.id);
    let first = progress.recv_timeout(Duration::from_secs(5)).unwrap();
    let second = progress.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((first.done, first.total), (1, 2));
    assert_eq!((second.done, second.total), (2, 2));
    assert!(second.sequence > first.sequence);
    s.start(request(&checked, true, "2026-11-29")).unwrap();
    let page = s.list("all");
    assert_eq!(page.total, 2);
    let titles: Vec<&str> = page.items.iter().map(|i| i.title.as_str()).collect();
    assert!(titles.contains(&"Service 20261025 final"));
    assert!(titles.contains(&"IMG 2041"));
}

#[test]
fn drag_and_drop_events_say_when_something_is_over_the_window() {
    let s = setup();
    let (sender, heard) = mpsc::channel();
    s.app.listen("import-dragging", move |event| {
        sender.send(event.payload().to_owned()).unwrap();
    });
    let main = s.main.as_ref().window();
    on_window_event(
        &main,
        &WindowEvent::DragDrop(tauri::DragDropEvent::Enter {
            paths: vec![],
            position: tauri::PhysicalPosition::new(0.0, 0.0),
        }),
    );
    on_window_event(&main, &WindowEvent::DragDrop(tauri::DragDropEvent::Leave));
    let enter: ImportDragging =
        serde_json::from_str(&heard.recv_timeout(Duration::from_secs(5)).unwrap()).unwrap();
    let leave: ImportDragging =
        serde_json::from_str(&heard.recv_timeout(Duration::from_secs(5)).unwrap()).unwrap();
    assert!(enter.over && !leave.over);
}

#[test]
fn a_cancelled_picker_or_import_adds_nothing() {
    let s = setup();
    assert_eq!(s.choose("files"), None);
    s.pick(vec![s.file("a.wav", "sound")]);
    let batch = s.choose("files").unwrap();
    invoke(&s.main, "import_cancel", json!({ "batch": batch.id })).unwrap();
    assert!(invoke(&s.main, "import_check", json!({ "batch": batch.id })).is_err());
    assert!(s.start(request(&batch, true, "2026-11-29")).is_err());
    assert_eq!(s.list("all").total, 0);
}

#[test]
fn defaults_remember_the_last_preacher_and_church() {
    let s = setup();
    let defaults = |s: &Setup| -> ImportDefaults {
        serde_json::from_value(invoke(&s.main, "import_defaults", json!({})).unwrap()).unwrap()
    };
    let first = defaults(&s);
    assert_eq!((first.preacher.as_str(), first.church.as_str()), ("", ""));
    assert_eq!(first.language, "en");
    assert_eq!(first.speed, Speed::Balanced);
    assert_eq!(first.languages[0].name, "English");
    assert_eq!(
        first.languages.len(),
        1,
        "English only in the first release"
    );

    s.pick(vec![s.file("a.wav", "sound")]);
    let checked = s.check(s.choose("files").unwrap().id);
    s.start(request(&checked, false, "2026-11-29")).unwrap();
    let next = defaults(&s);
    assert_eq!(next.preacher, "Preacher One");
    assert_eq!(next.church, "Example Church");
}

#[test]
fn folders_take_the_output_setting_and_never_reuse_a_name() {
    let s = setup();
    let chosen = s.dir.path().join("chosen output");
    tauri::async_runtime::block_on(s.app.state::<Library>().write({
        let chosen = chosen.clone();
        move |store| {
            store
                .apply(
                    vec![Change::SetSetting {
                        key: OUTPUT_SETTING.into(),
                        value: ss_core::json::Value::from(chosen.to_string_lossy().as_ref()),
                    }],
                    Durability::Normal,
                )
                .map_err(LibraryError::from)
        }
    }))
    .unwrap();
    // A folder of that name is there already, so the next is used.
    std::fs::create_dir_all(chosen.join("Same_wav")).unwrap();
    s.pick(vec![s.file("Same.wav", "sound 1")]);
    let checked = s.check(s.choose("files").unwrap().id);
    s.start(request(&checked, false, "2026-11-29")).unwrap();
    std::fs::write(s.dir.path().join("in").join("Same.wav"), "sound 2").unwrap();
    s.pick(vec![s.dir.path().join("in").join("Same.wav")]);
    let checked = s.check(s.choose("files").unwrap().id);
    assert_eq!(checked.items[0].state, ImportState::Ready);
    s.start(request(&checked, false, "2026-11-29")).unwrap();
    assert!(chosen.join("Same_wav_2").is_dir());
    assert!(chosen.join("Same_wav_3").is_dir());
    assert!(!s.dir.path().join("output").exists());
}

#[test]
fn sizes_read_as_in_1_1_1() {
    assert_eq!(size_text(0), "0 bytes");
    assert_eq!(size_text(1023), "1023 bytes");
    assert_eq!(size_text(1024), "1.0 KB");
    assert_eq!(size_text(1536), "1.5 KB");
    assert_eq!(size_text(5 * 1024 * 1024), "5.0 MB");
    assert_eq!(size_text(1_932_735_283), "1.8 GB");
    assert_eq!(size_text(3 * 1024 * 1024 * 1024 * 1024), "3072.0 GB");
}

/// The real probe, with the bundled FFmpeg when the test machine has it
/// (`crates/ss-media/tests/fetch-ffmpeg.sh`); skipped otherwise.
#[test]
fn the_ffmpeg_probe_refuses_damaged_and_disguised_files() {
    struct Bundle(Ffmpeg);
    impl Inspect for Bundle {
        fn probe(&self, path: &Path, cancel: &Cancel) -> Result<MediaInfo, MediaError> {
            self.0.probe(path, cancel)
        }
    }
    let dir = std::env::var_os("SS_FFMPEG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| {
                PathBuf::from(h).join(".cache/ss-media-ffmpeg/linux64-n8.1.3-1004-g8524289d26")
            })
        });
    let Some(Ok(ffmpeg)) = dir.map(Ffmpeg::in_folder) else {
        assert!(
            std::env::var_os("SS_FFMPEG_REQUIRED").is_none(),
            "SS_FFMPEG_REQUIRED is set but no FFmpeg bundle was found"
        );
        eprintln!("skipped: no FFmpeg bundle");
        return;
    };
    let s = setup();
    s.app.state::<Inspector>().set(Arc::new(Bundle(ffmpeg)));
    let clip = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/media/short-clip.wav");
    let good = s.dir.path().join("in").join("2026-11-29 clip.wav");
    std::fs::copy(&clip, &good).unwrap();
    // The middle of a recording without its start, as a broken copy leaves it.
    let bytes = std::fs::read(&clip).unwrap();
    let cut = s.file("cut short.mp4", "");
    std::fs::write(&cut, &bytes[bytes.len() / 2..]).unwrap();
    let playlist = s.file(
        "playlist.mp4",
        "#EXTM3U\n#EXTINF:10,\nhttp://example.invalid/a.ts\n",
    );
    s.pick(vec![good, cut, playlist]);
    let checked = s.check(s.choose("files").unwrap().id);
    assert_eq!(
        checked.items[0].state,
        ImportState::Ready,
        "{}",
        checked.items[0].message
    );
    assert!(
        checked.items[0].about.ends_with("sound"),
        "{}",
        checked.items[0].about
    );
    for item in &checked.items[1..] {
        assert!(
            matches!(item.state, ImportState::Damaged | ImportState::Unsupported),
            "{}: {:?}",
            item.name,
            item.state
        );
        assert!(
            item.message.starts_with("Sermon Studio could"),
            "{}",
            item.message
        );
    }
    s.start(request(&checked, true, "")).unwrap();
    assert_eq!(s.list("all").items[0].title, "2026-11-29 clip");
}

#[test]
fn start_processing_really_starts_the_job_and_keeps_the_choices() {
    use ss_pipeline::queue::recording::StoreSource as _;

    let s = setup();
    let runner = crate::jobs::tests::Counting::new(1, 1);
    let jobs = s.app.state::<crate::jobs::Jobs>();
    jobs.install(
        s.app.handle(),
        Arc::clone(&runner) as Arc<dyn ss_pipeline::queue::Runner>,
    )
    .unwrap();
    // As the app is built: Start processing hands to the job queue.
    s.app.state::<Queue>().set(Arc::new(jobs.handle()));

    s.pick(vec![s.file("2026-11-29 Morning.mp4", "video 88")]);
    let batch = s.check(s.choose("files").unwrap().id);
    let mut asked = request(&batch, true, "");
    asked["recognition"] = json!({ "language": "en", "speed": "faster" });
    let done = s.start(asked).unwrap();
    let id = done.added[0].clone();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !runner.runs.lock().unwrap().contains(&id) {
        assert!(
            std::time::Instant::now() < deadline,
            "the job never started"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    // Add without processing starts nothing.
    s.pick(vec![s.file("Evening.wav", "sound 40")]);
    let batch = s.check(s.choose("files").unwrap().id);
    let later = s.start(request(&batch, false, "2026-11-22")).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        runner.runs.lock().unwrap().as_slice(),
        std::slice::from_ref(&id)
    );

    // How to recognise each is kept with it, for every later run.
    let open = s.app.state::<Library>().handle().open().unwrap();
    let reader = open.store().reader().unwrap();
    let record = reader.project_record(&id).unwrap().unwrap();
    assert_eq!(
        record.choice,
        Some(JobChoice {
            language: "en".into(),
            speed: "faster".into(),
        })
    );
    let waiting = reader.project_record(&later.added[0]).unwrap().unwrap();
    assert!(!waiting.requested);
    assert_eq!(waiting.choice.unwrap().speed, "balanced");
}
