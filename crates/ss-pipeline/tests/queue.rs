//! The job queue on its own, with a runner that only counts: order and
//! gaps in events, one recognition at a time, isolation, pause and resume,
//! stopping within a second, retry with back-off, and closing.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ss_core::Stage;
use ss_pipeline::queue::{
    Backoff, JobContext, JobError, JobEvent, JobEventKind, JobProgress, JobState, Lane, Queue,
    QueueConfig, QueueError, RunError, Runner, StopReason,
};

/// A runner whose jobs are a number of steps, each `step` long. Finished
/// steps are remembered across runs, as receipts are.
#[derive(Default)]
struct Steps {
    steps: usize,
    step: Duration,
    light: HashSet<String>,
    done: Mutex<HashMap<String, usize>>,
    /// Every step run, in order, as (project, step).
    ran: Mutex<Vec<(String, usize)>>,
    /// Transient failures still to give, per project.
    transient: Mutex<HashMap<String, usize>>,
    lasting: HashSet<String>,
    /// When each run started.
    starts: Mutex<Vec<(String, Instant)>>,
    running: [AtomicUsize; 2],
    most: [AtomicUsize; 2],
    overlapped: AtomicUsize,
    stopped: Mutex<Vec<(String, StopReason)>>,
    /// Every job queued, in order, as the store would keep the request.
    queued: Mutex<Vec<String>>,
    finished: Mutex<Vec<String>>,
}

fn lane_index(lane: Lane) -> usize {
    match lane {
        Lane::Recognition => 0,
        Lane::Light => 1,
    }
}

impl Runner for Steps {
    fn lane(&self, project: &str) -> Lane {
        if self.light.contains(project) {
            Lane::Light
        } else {
            Lane::Recognition
        }
    }

    fn run(&self, job: &JobContext<'_>) -> Result<Stage, RunError> {
        let lane = lane_index(self.lane(job.project));
        let now = self.running[lane].fetch_add(1, Ordering::SeqCst) + 1;
        self.most[lane].fetch_max(now, Ordering::SeqCst);
        if self.running[0].load(Ordering::SeqCst) > 0 && self.running[1].load(Ordering::SeqCst) > 0
        {
            self.overlapped.fetch_add(1, Ordering::SeqCst);
        }
        self.starts
            .lock()
            .unwrap()
            .push((job.project.to_owned(), Instant::now()));
        let result = (|| {
            if self.lasting.contains(job.project) {
                return Err(RunError::Failed(JobError::lasting(
                    "The recording is damaged.",
                )));
            }
            {
                let mut transient = self.transient.lock().unwrap();
                if let Some(n) = transient.get_mut(job.project).filter(|n| **n > 0) {
                    *n -= 1;
                    return Err(RunError::Failed(JobError::transient("A file was busy.")));
                }
            }
            loop {
                let next = *self.done.lock().unwrap().get(job.project).unwrap_or(&0);
                if next >= self.steps {
                    return Ok(Stage::AwaitingCutApproval);
                }
                if !job.cancel.sleep(self.step) {
                    return Err(RunError::Stopped);
                }
                self.ran
                    .lock()
                    .unwrap()
                    .push((job.project.to_owned(), next));
                self.done
                    .lock()
                    .unwrap()
                    .insert(job.project.to_owned(), next + 1);
                #[allow(clippy::cast_precision_loss)]
                job.progress(JobProgress {
                    stage: Stage::AnalyzingService,
                    fraction: Some((next + 1) as f64 / self.steps as f64),
                    eta: None,
                });
            }
        })();
        self.running[lane].fetch_sub(1, Ordering::SeqCst);
        result
    }

    fn stopped(&self, project: &str, reason: StopReason) {
        self.stopped
            .lock()
            .unwrap()
            .push((project.to_owned(), reason));
    }

    fn queued(&self, project: &str) {
        self.queued.lock().unwrap().push(project.to_owned());
    }

    fn finished(&self, project: &str, _stage: Stage) {
        self.finished.lock().unwrap().push(project.to_owned());
    }
}

fn steps(steps: usize, step_ms: u64) -> Steps {
    Steps {
        steps,
        step: Duration::from_millis(step_ms),
        ..Steps::default()
    }
}

fn new_queue(runner: &Arc<Steps>, retry: Backoff) -> (Queue, Receiver<JobEvent>) {
    let (sender, events) = mpsc::channel();
    let sender = Mutex::new(sender);
    let queue = Queue::new(
        Arc::clone(runner) as Arc<dyn Runner>,
        Arc::new(move |event: &JobEvent| {
            let _ = sender.lock().unwrap().send(event.clone());
        }),
        QueueConfig {
            light_workers: 2,
            retry,
        },
    )
    .unwrap();
    (queue, events)
}

fn quick_retry() -> Backoff {
    Backoff {
        attempts: 4,
        first: Duration::from_millis(60),
        max: Duration::from_secs(1),
    }
}

/// Events until `done` says stop, failing after 20 s.
fn until(events: &Receiver<JobEvent>, mut done: impl FnMut(&JobEvent) -> bool) -> Vec<JobEvent> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = events.recv_timeout(left).expect("timed out waiting");
        let stop = done(&event);
        seen.push(event);
        if stop {
            return seen;
        }
    }
}

fn ended(project: &str) -> impl FnMut(&JobEvent) -> bool + '_ {
    move |e| {
        e.project == project
            && matches!(
                e.kind,
                JobEventKind::Finished { .. }
                    | JobEventKind::Failed { .. }
                    | JobEventKind::Cancelled
                    | JobEventKind::Paused
                    | JobEventKind::Interrupted
            )
    }
}

fn kinds(events: &[JobEvent], project: &str) -> Vec<String> {
    events
        .iter()
        .filter(|e| e.project == project)
        .filter(|e| !matches!(e.kind, JobEventKind::Progress(_)))
        .map(|e| {
            format!("{:?}", e.kind)
                .split([' ', '{', '('])
                .next()
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[test]
fn events_are_numbered_in_order_with_no_gaps() {
    let mut runner = steps(4, 10);
    runner.light = ["light-1", "light-2"].map(String::from).into();
    let runner = Arc::new(runner);
    let (queue, events) = new_queue(&runner, quick_retry());
    let projects = ["a", "light-1", "b", "light-2", "c"];
    for p in projects {
        queue.start(p).unwrap();
    }
    let mut finished = HashSet::new();
    let seen = until(&events, |e| {
        if matches!(e.kind, JobEventKind::Finished { .. }) {
            finished.insert(e.project.clone());
        }
        finished.len() == projects.len()
    });
    // One counter for every job: each event is exactly one more than the
    // last, so a missed one shows as a gap.
    for (i, event) in seen.iter().enumerate() {
        assert_eq!(event.sequence, i as u64 + 1, "{event:?}");
    }
    assert_eq!(queue.sequence(), seen.len() as u64);
    for p in projects {
        assert_eq!(kinds(&seen, p), ["Queued", "Started", "Finished"], "{p}");
        // Progress only rises within a job.
        let fractions: Vec<f64> = seen
            .iter()
            .filter(|e| e.project == p)
            .filter_map(|e| match &e.kind {
                JobEventKind::Progress(p) => p.fraction,
                _ => None,
            })
            .collect();
        assert_eq!(fractions.len(), 4, "{p}");
        assert!(fractions.windows(2).all(|w| w[0] < w[1]), "{p}");
    }
    assert!(queue.status().is_empty());
}

#[test]
fn one_recognition_runs_at_a_time_and_light_jobs_run_beside_it() {
    let mut runner = steps(5, 20);
    runner.light = ["light-1", "light-2", "light-3"].map(String::from).into();
    let runner = Arc::new(runner);
    let (queue, events) = new_queue(&runner, quick_retry());
    for p in ["a", "b", "c", "light-1", "light-2", "light-3"] {
        queue.start(p).unwrap();
    }
    let mut finished = 0;
    let seen = until(&events, |e| {
        finished += usize::from(matches!(e.kind, JobEventKind::Finished { .. }));
        finished == 6
    });
    assert_eq!(
        runner.most[0].load(Ordering::SeqCst),
        1,
        "recognitions overlapped"
    );
    assert_eq!(
        runner.most[1].load(Ordering::SeqCst),
        2,
        "light jobs ran one by one"
    );
    assert!(
        runner.overlapped.load(Ordering::SeqCst) > 0,
        "light jobs waited for recognition"
    );
    // Recognition jobs run in the order they were started.
    let order: Vec<&str> = seen
        .iter()
        .filter(|e| matches!(e.kind, JobEventKind::Started { .. }))
        .map(|e| e.project.as_str())
        .filter(|p| !p.starts_with("light"))
        .collect();
    assert_eq!(order, ["a", "b", "c"]);
}

#[test]
fn starting_one_recording_never_starts_another() {
    let runner = Arc::new(steps(3, 10));
    let (queue, events) = new_queue(&runner, quick_retry());
    // Three recordings could be processed; only one is asked for.
    queue.start("second").unwrap();
    until(&events, ended("second"));
    // Nothing else starts afterwards (1.1.1 started every unfinished one).
    std::thread::sleep(Duration::from_millis(200));
    assert!(events.try_recv().is_err());
    let ran: HashSet<String> = runner
        .ran
        .lock()
        .unwrap()
        .iter()
        .map(|(p, _)| p.clone())
        .collect();
    assert_eq!(ran, HashSet::from(["second".to_owned()]));
    // Starting a job that is already queued changes nothing.
    queue.start("third").unwrap();
    assert_eq!(
        queue.start("third").unwrap(),
        ss_pipeline::queue::Started::Already
    );
    until(&events, ended("third"));
    assert_eq!(
        runner
            .ran
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p == "third")
            .count(),
        3
    );
}

#[test]
fn pause_and_resume_keep_finished_steps() {
    let runner = Arc::new(steps(10, 40));
    let (queue, events) = new_queue(&runner, quick_retry());
    queue.start("a").unwrap();
    until(
        &events,
        |e| matches!(&e.kind, JobEventKind::Progress(p) if p.fraction >= Some(0.3)),
    );
    queue.pause("a").unwrap();
    until(&events, ended("a"));
    let done_at_pause = runner.done.lock().unwrap()["a"];
    assert!((3..10).contains(&done_at_pause), "{done_at_pause}");
    assert_eq!(queue.status()[0].state, JobState::Paused);
    assert_eq!(
        *runner.stopped.lock().unwrap(),
        [("a".to_owned(), StopReason::Pause)]
    );
    // Nothing runs while paused.
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(runner.done.lock().unwrap()["a"], done_at_pause);

    queue.resume("a").unwrap();
    let seen = until(&events, ended("a"));
    assert!(matches!(
        seen.last().unwrap().kind,
        JobEventKind::Finished {
            stage: Stage::AwaitingCutApproval
        }
    ));
    // Every step ran exactly once.
    let ran: Vec<usize> = runner.ran.lock().unwrap().iter().map(|(_, s)| *s).collect();
    assert_eq!(ran, (0..10).collect::<Vec<_>>());
}

#[test]
fn a_waiting_job_can_be_paused_and_stopped() {
    let runner = Arc::new(steps(5, 30));
    let (queue, events) = new_queue(&runner, quick_retry());
    queue.start("a").unwrap();
    queue.start("b").unwrap();
    queue.start("c").unwrap();
    queue.pause("b").unwrap();
    queue.cancel("c").unwrap();
    assert_eq!(queue.cancel("nothing"), Err(QueueError::NotInQueue));
    until(&events, ended("a"));
    std::thread::sleep(Duration::from_millis(100));
    assert!(!runner.ran.lock().unwrap().iter().any(|(p, _)| p != "a"));
    let stopped = runner.stopped.lock().unwrap().clone();
    assert!(stopped.contains(&("b".into(), StopReason::Pause)));
    assert!(stopped.contains(&("c".into(), StopReason::Cancel)));
    // Each was saved as asked for once; only the one that ran finished.
    assert_eq!(*runner.queued.lock().unwrap(), ["a", "b", "c"]);
    assert_eq!(*runner.finished.lock().unwrap(), ["a"]);
}

#[test]
fn stopping_returns_within_a_second() {
    // Each step would take a minute; the stop still lands at once.
    let runner = Arc::new(steps(3, 60_000));
    let (queue, events) = new_queue(&runner, quick_retry());
    queue.start("a").unwrap();
    until(&events, |e| matches!(e.kind, JobEventKind::Started { .. }));
    std::thread::sleep(Duration::from_millis(50));
    let asked = Instant::now();
    queue.cancel("a").unwrap();
    let seen = until(&events, ended("a"));
    let took = asked.elapsed();
    println!("stopped in {took:?}");
    assert!(matches!(seen.last().unwrap().kind, JobEventKind::Cancelled));
    assert!(took < Duration::from_secs(1), "took {took:?}");
    assert!(queue.status().is_empty());
    assert_eq!(
        *runner.stopped.lock().unwrap(),
        [("a".to_owned(), StopReason::Cancel)]
    );
}

#[test]
fn a_transient_error_is_tried_again_after_a_growing_pause() {
    let runner = Arc::new(steps(1, 1));
    runner.transient.lock().unwrap().insert("a".into(), 2);
    let (queue, events) = new_queue(&runner, quick_retry());
    queue.start("a").unwrap();
    let seen = until(&events, ended("a"));
    assert_eq!(
        kinds(&seen, "a"),
        [
            "Queued", "Started", "Retrying", "Started", "Retrying", "Started", "Finished"
        ]
    );
    let delays: Vec<Duration> = seen
        .iter()
        .filter_map(|e| match &e.kind {
            JobEventKind::Retrying {
                delay,
                attempt,
                message,
            } => {
                assert_eq!(message, "A file was busy.");
                assert!(*attempt >= 2);
                Some(*delay)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        delays,
        [Duration::from_millis(60), Duration::from_millis(120)]
    );
    let starts: Vec<Instant> = runner
        .starts
        .lock()
        .unwrap()
        .iter()
        .map(|(_, t)| *t)
        .collect();
    assert_eq!(starts.len(), 3);
    assert!(starts[1] - starts[0] >= Duration::from_millis(60));
    assert!(starts[2] - starts[1] >= Duration::from_millis(120));

    // A lasting error, or one that keeps coming back, fails with its message.
    let mut lasting = steps(1, 1);
    lasting.lasting.insert("damaged".into());
    let lasting = Arc::new(lasting);
    lasting.transient.lock().unwrap().insert("busy".into(), 99);
    let (second, events) = new_queue(&lasting, quick_retry());
    second.start("damaged").unwrap();
    let seen = until(&events, ended("damaged"));
    assert_eq!(kinds(&seen, "damaged"), ["Queued", "Started", "Failed"]);
    second.start("busy").unwrap();
    let seen = until(&events, ended("busy"));
    assert_eq!(
        seen.iter()
            .filter(|e| matches!(e.kind, JobEventKind::Started { .. }))
            .count(),
        4
    );
    assert!(
        matches!(&seen.last().unwrap().kind, JobEventKind::Failed { message } if message == "A file was busy.")
    );
}

#[test]
fn closing_interrupts_the_running_job_and_keeps_the_waiting_ones() {
    let runner = Arc::new(steps(50, 20));
    let (queue, events) = new_queue(&runner, quick_retry());
    queue.start("a").unwrap();
    queue.start("b").unwrap();
    until(&events, |e| matches!(e.kind, JobEventKind::Progress(_)));
    let asked = Instant::now();
    assert!(queue.shutdown(Duration::from_secs(5)));
    assert!(asked.elapsed() < Duration::from_secs(1));
    let seen: Vec<JobEvent> = events.try_iter().collect();
    assert!(matches!(
        seen.last().unwrap().kind,
        JobEventKind::Interrupted
    ));
    assert_eq!(
        *runner.stopped.lock().unwrap(),
        [("a".to_owned(), StopReason::Shutdown)]
    );
    // The job that had not run was neither stopped nor finished, so its
    // saved request stands for the next start.
    assert_eq!(*runner.queued.lock().unwrap(), ["a", "b"]);
    assert!(runner.finished.lock().unwrap().is_empty());
    assert!(!runner.ran.lock().unwrap().iter().any(|(p, _)| p == "b"));
    assert_eq!(queue.start("c"), Err(QueueError::Closing));
}

#[test]
fn starting_again_while_stopping_runs_it_again() {
    let runner = Arc::new(steps(6, 30));
    let (queue, events) = new_queue(&runner, quick_retry());
    queue.start("a").unwrap();
    until(&events, |e| matches!(e.kind, JobEventKind::Progress(_)));
    // Pause and resume before the job has reached its next checkpoint.
    queue.pause("a").unwrap();
    assert_eq!(
        queue.resume("a").unwrap(),
        ss_pipeline::queue::Started::Queued
    );
    let seen = until(&events, |e| {
        e.project == "a" && matches!(e.kind, JobEventKind::Finished { .. })
    });
    assert_eq!(
        kinds(&seen, "a"),
        ["Paused", "Queued", "Started", "Finished"]
    );
    let ran: Vec<usize> = runner.ran.lock().unwrap().iter().map(|(_, s)| *s).collect();
    assert_eq!(ran, (0..6).collect::<Vec<_>>());

    // The same for a stop followed by a start.
    runner.done.lock().unwrap().clear();
    queue.start("a").unwrap();
    until(&events, |e| matches!(e.kind, JobEventKind::Progress(_)));
    queue.cancel("a").unwrap();
    queue.start("a").unwrap();
    let seen = until(&events, |e| {
        e.project == "a" && matches!(e.kind, JobEventKind::Finished { .. })
    });
    assert_eq!(
        kinds(&seen, "a"),
        ["Cancelled", "Queued", "Started", "Finished"]
    );
    assert!(queue.status().is_empty());
}
