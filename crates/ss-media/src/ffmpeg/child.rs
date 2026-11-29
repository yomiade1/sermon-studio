//! Running FFmpeg so that it cannot outlive Sermon Studio, cannot block it,
//! and always stops when asked (PLAN section 3.3, "Child processes").
//!
//! - **Contained.** On Windows the child is created suspended, put in its own
//!   job object with kill-on-close, then resumed, so if Sermon Studio exits or
//!   is killed, Windows closes the job and ends FFmpeg with it. On Linux the
//!   child asks the kernel for `SIGKILL` when the thread that started it ends
//!   (`PR_SET_PDEATHSIG`); [`run`] starts and waits on the same thread, so
//!   that thread outlives the child unless the process dies. Both come from
//!   `process-wrap`, so this crate has no `unsafe` code of its own. Dropping a
//!   [`Contained`] kills the child too.
//! - **Never blocking.** Standard output and standard error are each read on
//!   their own thread. Output reaches the caller through a small channel, so
//!   FFmpeg cannot fill a pipe and wait on Sermon Studio while Sermon Studio
//!   waits on FFmpeg.
//! - **Stopping.** The caller's thread wakes every [`POLL`] to check the stop
//!   flag and the watchdog, and kills the child at once; nothing waits for
//!   FFmpeg's cooperation.
//! - **Quiet.** No window on Windows; an empty environment (so `FFREPORT` and
//!   friends cannot make FFmpeg write files); the bundle folder as the current
//!   folder, so Windows finds no library outside it.

use std::io::{self, Read};
use std::path::Path;
use std::process::{ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::cancel::Cancel;
use super::error::{MediaError, Result};

/// How often the running step checks the stop flag and the watchdog.
pub const POLL: Duration = Duration::from_millis(25);

/// Bytes of standard error kept for the error report.
const STDERR_TAIL: usize = 8 * 1024;

/// Bytes read from standard output at a time.
const READ_BLOCK: usize = 64 * 1024;

/// When to give up on a child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Watchdog {
    /// Longest time without progress: new output data, or a progress report
    /// with a later time.
    pub stall: Duration,
    /// Longest time the whole run may take, if limited.
    pub limit: Option<Duration>,
}

impl Default for Watchdog {
    /// Two minutes without progress. A healthy FFmpeg reports four times a
    /// second; a recording on a network share that has gone away does not.
    fn default() -> Self {
        Self {
            stall: Duration::from_secs(120),
            limit: None,
        }
    }
}

/// A finished child.
#[derive(Debug)]
pub struct Finished {
    pub status: ExitStatus,
    /// The end of the child's standard error, as text.
    pub stderr: String,
}

impl Finished {
    /// The exit as a result: [`MediaError::Failed`] unless it exited with 0.
    ///
    /// # Errors
    ///
    /// The child exited with an error or was killed.
    pub fn success(self) -> Result<String> {
        if self.status.success() {
            Ok(self.stderr)
        } else {
            Err(MediaError::Failed {
                code: self.status.code(),
                detail: last_lines(&self.stderr, 8),
            })
        }
    }
}

fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// A child process that ends when Sermon Studio does.
pub struct Contained {
    inner: Inner,
}

#[cfg(any(windows, target_os = "linux"))]
type Inner = Box<dyn process_wrap::std::ChildWrapper>;

#[cfg(not(any(windows, target_os = "linux")))]
type Inner = fallback::KillOnDrop;

impl std::fmt::Debug for Contained {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Contained")
            .field("pid", &self.id())
            .finish()
    }
}

/// Windows: no console window for the child.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Linux: the signal the child gets when its starting thread ends.
#[cfg(target_os = "linux")]
const SIGKILL: i32 = 9;

impl Contained {
    /// Start `command` contained. Its standard streams are as the caller set
    /// them.
    ///
    /// # Errors
    ///
    /// The program could not be started, or could not be contained (then it
    /// is killed before this returns).
    pub fn spawn(command: Command) -> io::Result<Self> {
        #[cfg(windows)]
        let inner = {
            use process_wrap::std::{CommandWrap, CreationFlags, JobObject, KillOnDrop};
            CommandWrap::from(command)
                .wrap(CreationFlags(CREATE_NO_WINDOW))
                .wrap(JobObject)
                .wrap(KillOnDrop)
                .spawn()?
        };
        #[cfg(target_os = "linux")]
        let inner = {
            use process_wrap::std::{CommandWrap, KillOnDrop, PropagateThreadDeath};
            CommandWrap::from(command)
                .wrap(PropagateThreadDeath::new(SIGKILL)?)
                .wrap(KillOnDrop)
                .spawn()?
        };
        #[cfg(not(any(windows, target_os = "linux")))]
        let inner = fallback::KillOnDrop::spawn(command)?;
        Ok(Self { inner })
    }

    pub fn id(&self) -> u32 {
        self.inner.id()
    }

    fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.inner.stdout().take()
    }

    fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.inner.stderr().take()
    }

    /// # Errors
    ///
    /// The operating system could not report on the child.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.inner.try_wait()
    }

    /// Kill the child and wait for it to be gone.
    ///
    /// # Errors
    ///
    /// The operating system refused (the child may already be gone).
    pub fn kill(&mut self) -> io::Result<()> {
        self.inner.kill()
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod fallback {
    //! Other systems (never shipped): kill on drop only.
    use std::io;
    use std::process::{ChildStderr, ChildStdout, Command, ExitStatus};

    pub struct KillOnDrop(std::process::Child);

    impl KillOnDrop {
        pub fn spawn(mut command: Command) -> io::Result<Self> {
            command.spawn().map(Self)
        }
        pub fn id(&self) -> u32 {
            self.0.id()
        }
        pub fn stdout(&mut self) -> &mut Option<ChildStdout> {
            &mut self.0.stdout
        }
        pub fn stderr(&mut self) -> &mut Option<ChildStderr> {
            &mut self.0.stderr
        }
        pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            self.0.try_wait()
        }
        pub fn kill(&mut self) -> io::Result<()> {
            self.0.kill()?;
            self.0.wait().map(|_| ())
        }
    }

    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.kill();
        }
    }
}

/// A command for a bundled program: empty environment, bundle folder as the
/// current folder.
pub fn command(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear().current_dir(folder);
    #[cfg(windows)]
    for key in ["SystemRoot", "windir"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
}

/// Run `command` to the end. Standard output goes to `on_stdout` in pieces
/// as it arrives; it returns whether the piece counts as progress for the
/// watchdog. Returns the exit status and the end of standard error.
///
/// # Errors
///
/// [`MediaError::Cancelled`], [`MediaError::Stalled`],
/// [`MediaError::TimedOut`], an error from `on_stdout`, or a failure to start
/// or read the child. In every error case the child has been killed.
pub fn run(
    mut command: Command,
    on_stdout: &mut dyn FnMut(&[u8]) -> Result<bool>,
    watchdog: Watchdog,
    cancel: &Cancel,
) -> Result<Finished> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if cancel.is_cancelled() {
        return Err(MediaError::Cancelled);
    }
    let mut child = Contained::spawn(command).map_err(MediaError::Spawn)?;

    let (out_tx, out_rx) = mpsc::sync_channel::<io::Result<Vec<u8>>>(8);
    if let Some(mut stdout) = child.take_stdout() {
        spawn_reader("ffmpeg-stdout", move || {
            let mut buffer = vec![0_u8; READ_BLOCK];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        if out_tx.send(Ok(buffer[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => {
                        let _ = out_tx.send(Err(e));
                        break;
                    }
                }
            }
        })?;
    } else {
        drop(out_tx);
    }

    let tail = Arc::new(Mutex::new(Vec::<u8>::new()));
    let (err_done_tx, err_done_rx) = mpsc::channel::<()>();
    if let Some(mut stderr) = child.take_stderr() {
        let tail = Arc::clone(&tail);
        spawn_reader("ffmpeg-stderr", move || {
            let mut buffer = [0_u8; 4096];
            loop {
                match stderr.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Ok(mut t) = tail.lock() {
                            t.extend_from_slice(&buffer[..n]);
                            if t.len() > STDERR_TAIL * 2 {
                                let cut = t.len() - STDERR_TAIL;
                                t.drain(..cut);
                            }
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = err_done_tx.send(());
        })?;
    } else {
        drop(err_done_tx);
    }

    let outcome = drive(&mut child, &out_rx, on_stdout, watchdog, cancel);
    let status = match outcome {
        Ok(status) => status,
        Err(e) => {
            if let Err(kill) = child.kill() {
                tracing::warn!(error = %kill, "could not kill FFmpeg; it may have already exited");
            }
            return Err(e);
        }
    };
    // The child has exited, so standard error is at its end or about to be.
    let _ = err_done_rx.recv_timeout(Duration::from_secs(2));
    let stderr = tail
        .lock()
        .map(|t| {
            let start = t.len().saturating_sub(STDERR_TAIL);
            String::from_utf8_lossy(&t[start..]).into_owned()
        })
        .unwrap_or_default();
    Ok(Finished { status, stderr })
}

fn spawn_reader(name: &str, f: impl FnOnce() + Send + 'static) -> Result<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(f)
        .map(|_| ())
        .map_err(MediaError::Spawn)
}

fn drive(
    child: &mut Contained,
    out_rx: &mpsc::Receiver<io::Result<Vec<u8>>>,
    on_stdout: &mut dyn FnMut(&[u8]) -> Result<bool>,
    watchdog: Watchdog,
    cancel: &Cancel,
) -> Result<ExitStatus> {
    let started = Instant::now();
    let mut last_progress = started;
    let mut stdout_open = true;
    loop {
        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled);
        }
        let now = Instant::now();
        if now.duration_since(last_progress) > watchdog.stall {
            tracing::warn!(
                stall_ms = watchdog.stall.as_millis(),
                "FFmpeg made no progress; stopping it"
            );
            return Err(MediaError::Stalled {
                after: watchdog.stall,
            });
        }
        if let Some(limit) = watchdog.limit
            && now.duration_since(started) > limit
        {
            tracing::warn!(
                limit_ms = limit.as_millis(),
                "FFmpeg ran too long; stopping it"
            );
            return Err(MediaError::TimedOut { after: limit });
        }
        if stdout_open {
            match out_rx.recv_timeout(POLL) {
                Ok(Ok(bytes)) => {
                    if on_stdout(&bytes)? {
                        last_progress = Instant::now();
                    }
                }
                Ok(Err(e)) => return Err(MediaError::io("<ffmpeg output>", e)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => stdout_open = false,
            }
        } else {
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Ok(None) => thread::sleep(POLL),
                Err(e) => return Err(MediaError::io("<ffmpeg>", e)),
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    //! These tests run this test program again as the child, so they need no
    //! FFmpeg and run the same on Windows and Linux.
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    const HELPER_ENV: &str = "SS_MEDIA_CHILD_HELPER";
    const HELPER_TEST: &str = "ffmpeg::child::tests::helper";
    /// A byte the test harness never prints.
    const SPEW: u8 = 0x01;

    /// Not a test: the child side of the tests below. Does nothing unless
    /// started by one of them.
    #[test]
    fn helper() {
        let Ok(mode) = std::env::var(HELPER_ENV) else {
            return;
        };
        match mode.as_str() {
            "sleep" => thread::sleep(Duration::from_secs(60)),
            "spew" => {
                // Fill both pipes well past their buffers.
                let mut err = io::stderr().lock();
                for _ in 0..256 {
                    err.write_all(&[b'e'; 4096]).unwrap();
                }
                err.write_all(b"\nlast error line\n").unwrap();
                let mut out = io::stdout().lock();
                for _ in 0..2048 {
                    out.write_all(&[SPEW; 16 * 1024]).unwrap();
                }
                out.flush().unwrap();
            }
            "fail" => {
                eprintln!("something went wrong");
                std::process::exit(3);
            }
            "parent" => {
                let mut child = Contained::spawn(helper_command("sleep")).unwrap();
                println!("child-pid={}", child.id());
                io::stdout().flush().unwrap();
                thread::sleep(Duration::from_secs(60));
                let _ = child.kill();
            }
            other => panic!("unknown helper mode {other}"),
        }
    }

    pub(crate) fn helper_command(mode: &str) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", HELPER_TEST, "--nocapture", "--test-threads", "1"])
            .env(HELPER_ENV, mode)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// Whether a process with this id is still running (a zombie counts as
    /// gone: it runs nothing).
    pub(crate) fn is_running(pid: u32) -> bool {
        #[cfg(target_os = "linux")]
        {
            match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                Err(_) => false,
                Ok(stat) => {
                    let state = stat
                        .rsplit(')')
                        .next()
                        .and_then(|s| s.trim().chars().next());
                    !matches!(state, Some('Z' | 'X') | None)
                }
            }
        }
        #[cfg(windows)]
        {
            let out = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = pid;
            false
        }
    }

    pub(crate) fn wait_until_gone(pid: u32, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if !is_running(pid) {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        !is_running(pid)
    }

    #[test]
    fn cancel_stops_a_silent_child_within_a_second() {
        let cancel = Cancel::new();
        let stopper = cancel.clone();
        let stopped_at = Arc::new(Mutex::new(None));
        let at = Arc::clone(&stopped_at);
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            *at.lock().unwrap() = Some(Instant::now());
            stopper.cancel();
        });
        let result = run(
            helper_command("sleep"),
            &mut |_| Ok(true),
            Watchdog::default(),
            &cancel,
        );
        let returned = Instant::now();
        t.join().unwrap();
        assert!(matches!(result, Err(MediaError::Cancelled)), "{result:?}");
        let took = returned - stopped_at.lock().unwrap().unwrap();
        eprintln!("cancel returned after {} ms", took.as_millis());
        assert!(took < Duration::from_secs(1), "took {took:?}");
    }

    #[test]
    fn the_watchdog_stops_a_child_that_makes_no_progress() {
        let started = Instant::now();
        let result = run(
            helper_command("sleep"),
            &mut |_| Ok(true),
            Watchdog {
                stall: Duration::from_millis(300),
                limit: None,
            },
            &Cancel::new(),
        );
        assert!(
            matches!(result, Err(MediaError::Stalled { .. })),
            "{result:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_time_limit_stops_a_child_that_runs_too_long() {
        let result = run(
            helper_command("sleep"),
            &mut |_| Ok(true),
            Watchdog {
                stall: Duration::from_secs(60),
                limit: Some(Duration::from_millis(300)),
            },
            &Cancel::new(),
        );
        assert!(
            matches!(result, Err(MediaError::TimedOut { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn both_pipes_are_drained_so_a_chatty_child_never_blocks() {
        let mut command = helper_command("spew");
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut received = 0_usize;
        let finished = run(
            command,
            &mut |bytes| {
                received += bytes.iter().filter(|b| **b == SPEW).count();
                Ok(true)
            },
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap();
        assert!(finished.status.success());
        assert_eq!(received, 2048 * 16 * 1024);
        assert!(finished.stderr.contains("last error line"));
        assert!(finished.stderr.len() <= STDERR_TAIL);
    }

    #[test]
    fn a_failure_keeps_the_end_of_the_error_output() {
        let err = run(
            helper_command("fail"),
            &mut |_| Ok(true),
            Watchdog::default(),
            &Cancel::new(),
        )
        .unwrap()
        .success()
        .unwrap_err();
        // The message shown to people never carries FFmpeg's own output.
        assert!(!err.to_string().contains("something went wrong"));
        match err {
            MediaError::Failed { code, detail } => {
                assert_eq!(code, Some(3));
                assert!(detail.contains("something went wrong"), "{detail}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn an_error_from_the_reader_kills_the_child() {
        let mut command = helper_command("spew");
        command.stdout(Stdio::piped());
        let result = run(
            command,
            &mut |_| Err(MediaError::NoAudio),
            Watchdog::default(),
            &Cancel::new(),
        );
        assert!(matches!(result, Err(MediaError::NoAudio)));
    }

    /// Acceptance (P2-01): a killed parent leaves no child process. The
    /// parent here is this test program run again; it starts a contained
    /// child and is then killed outright (`SIGKILL`, or `TerminateProcess`
    /// on Windows), with no chance to clean up.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_killed_parent_leaves_no_child_running() {
        let mut parent = helper_command("parent");
        parent.stdout(Stdio::piped());
        let mut parent = parent.spawn().unwrap();
        let stdout = parent.stdout.take().unwrap();
        let mut pid = None;
        for line in BufReader::new(stdout).lines() {
            let line = line.unwrap();
            // The test harness prints its own words before ours on the line.
            if let Some((_, p)) = line.split_once("child-pid=") {
                pid = Some(p.trim().parse::<u32>().unwrap());
                break;
            }
        }
        let pid = pid.expect("the parent did not report its child");
        assert!(
            is_running(pid),
            "the child should be running before the parent is killed"
        );
        parent.kill().unwrap();
        parent.wait().unwrap();
        assert!(
            wait_until_gone(pid, Duration::from_secs(5)),
            "child {pid} outlived its killed parent"
        );
    }
}
