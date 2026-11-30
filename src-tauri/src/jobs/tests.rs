//! The job queue in the app: its commands, its events in order with no
//! gaps, the Library rows' live progress, and carrying on at the next
//! start. The recognition itself is tested in `ss-pipeline`; here a
//! runner that only counts stands in for it.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use ss_core::{ProjectId, SermonMetadata, Stage};
use ss_pipeline::queue::{JobContext, JobProgress as Progress, RunError, Runner};
use ss_store::{Change, Durability, NewProject, SourceFile};
use tauri::Manager;
use tauri::test::MockRuntime;
use tauri_specta::Event;

use super::*;
use crate::startup::MAIN_WINDOW;
use crate::tests::{app, invoke, window};

/// A runner whose jobs are `steps` steps of `step` each. Finished steps
/// are remembered across runs, as receipts are.
pub(crate) struct Counting {
    steps: usize,
    step: Duration,
    done: Mutex<HashMap<String, usize>>,
    /// Every run started, in order.
    pub runs: Mutex<Vec<String>>,
}

impl Counting {
    pub(crate) fn new(steps: usize, step_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            steps,
            step: Duration::from_millis(step_ms),
            done: Mutex::new(HashMap::new()),
            runs: Mutex::new(Vec::new()),
        })
    }
}

impl Runner for Counting {
    fn run(&self, job: &JobContext<'_>) -> Result<Stage, RunError> {
        self.runs.lock().unwrap().push(job.project.to_owned());
        loop {
            let next = *self.done.lock().unwrap().get(job.project).unwrap_or(&0);
            if next >= self.steps {
                return Ok(Stage::AwaitingCutApproval);
            }
            if !job.cancel.sleep(self.step) {
                return Err(RunError::Stopped);
            }
            self.done
                .lock()
                .unwrap()
                .insert(job.project.to_owned(), next + 1);
            #[allow(clippy::cast_precision_loss)]
            job.progress(Progress {
                stage: Stage::AnalyzingService,
                fraction: Some((next + 1) as f64 / self.steps as f64),
                eta: Some(Duration::from_secs(60)),
            });
        }
    }
}

/// Every job event, as (sequence, project, what).
type Heard = Receiver<(u32, String, String)>;

fn listen(app: &tauri::App<MockRuntime>) -> Heard {
    let (sender, heard) = mpsc::channel();
    let send = Arc::new(Mutex::new(sender));
    let s = Arc::clone(&send);
    JobChanged::listen(app, move |e| {
        let p = e.payload;
        let _ = s
            .lock()
            .unwrap()
            .send((p.sequence, p.project, format!("{:?}", p.phase)));
    });
    let s = Arc::clone(&send);
    JobProgress::listen(app, move |e| {
        let p = e.payload;
        let _ =
            s.lock()
                .unwrap()
                .send((p.sequence, p.project, format!("{} {:?}", p.step, p.percent)));
    });
    let s = Arc::clone(&send);
    JobFinished::listen(app, move |e| {
        let p = e.payload;
        let _ = s
            .lock()
            .unwrap()
            .send((p.sequence, p.project, format!("Finished {}", p.status)));
    });
    JobFailed::listen(app, move |e| {
        let p = e.payload;
        let _ = send
            .lock()
            .unwrap()
            .send((p.sequence, p.project, format!("Failed {}", p.message)));
    });
    heard
}

/// Events until `done`, failing after 20 s.
fn until(heard: &Heard, mut done: impl FnMut(&str, &str) -> bool) -> Vec<(u32, String, String)> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = heard.recv_timeout(left).expect("timed out waiting");
        let stop = done(&event.1, &event.2);
        seen.push(event);
        if stop {
            return seen;
        }
    }
}

fn job_list(value: serde_json::Value) -> JobList {
    serde_json::from_value(value).unwrap()
}

#[test]
fn one_recording_is_started_paused_resumed_and_finished_with_ordered_events() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, MAIN_WINDOW);
    let runner = Counting::new(8, 40);
    app.state::<Jobs>()
        .install(app.handle(), Arc::clone(&runner) as Arc<dyn Runner>)
        .unwrap();
    let heard = listen(&app);

    let list = job_list(invoke(&main, "job_start", json!({ "ids": ["a"] })).unwrap());
    assert_eq!(list.jobs.len(), 1);
    let mut seen = until(&heard, |_, what| what.contains("37"));
    // The row shows the step and how far it has got.
    let live = app.state::<Activity>().snapshot();
    assert!(live.get("a").copied().flatten().is_some(), "{live:?}");
    let list = job_list(invoke(&main, "job_list", json!({})).unwrap());
    assert_eq!(list.jobs[0].phase, JobPhase::Running);
    assert_eq!(
        list.jobs[0].step.as_deref(),
        Some("Listening to the service")
    );
    assert_eq!(list.jobs[0].seconds_left, Some(60));

    invoke(&main, "job_pause", json!({ "id": "a" })).unwrap();
    seen.extend(until(&heard, |_, what| what == "Paused"));
    assert!(!app.state::<Activity>().snapshot().contains_key("a"));
    let list = job_list(invoke(&main, "job_list", json!({})).unwrap());
    assert_eq!(list.jobs[0].phase, JobPhase::Paused);

    invoke(&main, "job_resume", json!({ "id": "a" })).unwrap();
    seen.extend(until(&heard, |_, what| what.starts_with("Finished")));
    assert_eq!(
        seen.last().unwrap().2,
        "Finished Boundaries to check",
        "{seen:?}"
    );
    // One counter for every job event: each is one more than the last.
    for (i, (sequence, ..)) in seen.iter().enumerate() {
        assert_eq!(*sequence as usize, i + 1, "{seen:?}");
    }
    let list = job_list(invoke(&main, "job_list", json!({})).unwrap());
    assert!(list.jobs.is_empty());
    assert_eq!(list.sequence as usize, seen.len());
    // Only the one recording ran, twice (before and after the pause).
    assert_eq!(*runner.runs.lock().unwrap(), ["a", "a"]);
    assert!(!app.state::<Activity>().snapshot().contains_key("a"));

    // Stopping one that is not being processed says so plainly.
    let error = invoke(&main, "job_cancel", json!({ "id": "b" })).unwrap_err();
    let error: LibraryError = serde_json::from_value(error).unwrap();
    assert_eq!(error.to_string(), "This recording is not being processed.");
}

#[test]
fn stopping_returns_within_a_second() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, MAIN_WINDOW);
    app.state::<Jobs>()
        .install(app.handle(), Counting::new(3, 60_000) as Arc<dyn Runner>)
        .unwrap();
    let heard = listen(&app);
    invoke(&main, "job_start", json!({ "ids": ["a"] })).unwrap();
    until(&heard, |_, what| what == "Running");
    let asked = Instant::now();
    invoke(&main, "job_cancel", json!({ "id": "a" })).unwrap();
    until(&heard, |_, what| what == "Stopped");
    assert!(
        asked.elapsed() < Duration::from_secs(1),
        "{:?}",
        asked.elapsed()
    );
}

/// Adds a project to the open library, as the import does, asked to be
/// processed or not.
fn add_project(app: &tauri::App<MockRuntime>, requested: bool) -> String {
    let library = app.state::<Library>().handle();
    let open = library.open().unwrap();
    let id = ProjectId::generate().as_str().to_owned();
    let mut changes = vec![Change::AddProject {
        project: NewProject {
            id: id.clone(),
            folder: format!("/nowhere/{id}"),
            source: SourceFile {
                path: format!("/nowhere/{id}.mp3"),
                size: 1,
                mtime_ns: 1,
                sha256: None,
            },
            duration_ms: None,
            metadata: SermonMetadata {
                title: "A sermon".into(),
                service_date: "2026-11-29".into(),
                ..SermonMetadata::default()
            },
        },
    }];
    if requested {
        changes.push(Change::RequestJob {
            project: id.clone(),
            requested: true,
        });
    }
    open.store().apply(changes, Durability::Full).unwrap();
    id
}

#[test]
fn what_was_running_or_waiting_carries_on_at_the_next_start_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, MAIN_WINDOW);
    // Opens the library.
    invoke(&main, "library_count", json!({})).unwrap();
    let runner = Counting::new(2, 5);
    let jobs = app.state::<Jobs>();
    jobs.install(app.handle(), Arc::clone(&runner) as Arc<dyn Runner>)
        .unwrap();
    let heard = listen(&app);
    let first = add_project(&app, true);
    let _left_alone = add_project(&app, false);
    let second = add_project(&app, true);

    resume_requested(&app.state::<Library>().handle(), &jobs.handle());
    let mut finished = 0;
    until(&heard, |_, what| {
        finished += usize::from(what.starts_with("Finished"));
        finished == 2
    });
    assert_eq!(*runner.runs.lock().unwrap(), [first, second]);
}

#[test]
fn closing_stops_the_running_job_and_refuses_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let main = window(&app, MAIN_WINDOW);
    app.state::<Jobs>()
        .install(app.handle(), Counting::new(3, 60_000) as Arc<dyn Runner>)
        .unwrap();
    let heard = listen(&app);
    invoke(&main, "job_start", json!({ "ids": ["a"] })).unwrap();
    until(&heard, |_, what| what == "Running");
    let asked = Instant::now();
    assert!(app.state::<Jobs>().shutdown(CLOSE_WAIT));
    assert!(asked.elapsed() < Duration::from_secs(1));
    until(&heard, |_, what| what == "Interrupted");
    let error = invoke(&main, "job_start", json!({ "ids": ["a"] })).unwrap_err();
    assert!(error.to_string().contains("closing"), "{error}");
}
