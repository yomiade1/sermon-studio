//! Recognition never opens a network connection (PLAN, rules that do not
//! bend; P2-03 acceptance).
//!
//! How: the test runs recognition in a child process (this same test binary,
//! started again for one test) in which the kernel forbids sockets. A seccomp
//! filter, installed on every thread of the child (`TSYNC`) and inherited by
//! every thread started after it (whisper.cpp's workers), kills the whole
//! process with `SIGSYS` on `socket`, `socketpair`, `connect` or
//! `io_uring_setup`. No network connection can be made without one of those
//! calls, so recognition that finishes proves it made none, even one that
//! would have failed or been swallowed quietly.
//!
//! The child does the whole job the app does: checks the model's hash, loads
//! whisper.cpp and the voice-activity model, and recognises the clip on a
//! below-normal recognition thread. It prints how many words it heard, then
//! opens a socket on purpose. The parent checks both: the words were heard,
//! and the child was then killed by `SIGSYS`, which proves the filter was in
//! force while recognition ran.
//!
//! This is more robust than the alternatives: counting sockets in
//! `/proc/self/fd` before and after misses one opened and closed during the
//! run; `unshare -n` needs user namespaces (not on every CI runner) and only
//! makes connections fail, which code could ignore.
//!
//! Linux only; the speech part needs the `whisper` feature and the smoke
//! models (see `smoke.rs`). The filter check runs in every Linux test run.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Output};

use seccompiler::{BpfProgram, SeccompAction, SeccompFilter};

/// Set in the child process.
const CHILD: &str = "SS_SPEECH_OFFLINE_CHILD";

fn in_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// Kill this process if any thread, now or later, makes a socket.
fn forbid_sockets() {
    let rules = [
        libc::SYS_socket,
        libc::SYS_socketpair,
        libc::SYS_connect,
        libc::SYS_io_uring_setup,
    ]
    .into_iter()
    .map(|call| (call, Vec::new()))
    .collect::<BTreeMap<_, _>>();
    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::KillProcess,
        std::env::consts::ARCH.try_into().unwrap(),
    )
    .unwrap();
    let program: BpfProgram = filter.try_into().unwrap();
    seccompiler::apply_filter_all_threads(&program).unwrap();
}

/// Open a socket on purpose; the filter must kill the process here.
fn open_a_socket() {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0");
    eprintln!("the socket filter did not stop this: {socket:?}");
    std::process::exit(3);
}

/// Run one test of this binary in a child process with sockets forbidden.
fn run_child(test: &str) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .unwrap()
}

fn killed_for_a_socket(output: &Output) -> bool {
    output.status.signal() == Some(libc::SIGSYS)
}

#[test]
fn the_filter_kills_a_process_that_opens_a_socket() {
    if in_child() {
        forbid_sockets();
        // From a thread started after the filter, as whisper.cpp's are.
        std::thread::spawn(open_a_socket).join().unwrap();
        return;
    }
    let output = run_child("the_filter_kills_a_process_that_opens_a_socket");
    assert!(
        killed_for_a_socket(&output),
        "{:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(feature = "whisper")]
mod speech {
    use std::path::{Path, PathBuf};

    use ss_speech::models::{SILERO_V6_2_0, TINY_EN_Q5_1};
    use ss_speech::{
        CancelFlag, DevicePreference, LoadOptions, ModelCache, Recognizer, SampleRange,
        TranscribeOptions, WhisperRecognizer, no_progress,
    };

    use super::*;

    /// What the child prints once recognition has finished.
    const HEARD: &str = "offline-child-heard-words:";

    fn models() -> Option<(PathBuf, PathBuf)> {
        match (
            std::env::var_os("SS_SPEECH_SMOKE_MODEL"),
            std::env::var_os("SS_SPEECH_SMOKE_VAD"),
        ) {
            (Some(m), Some(v)) => Some((m.into(), v.into())),
            _ => {
                assert!(
                    std::env::var_os("SS_SPEECH_SMOKE_REQUIRED").is_none(),
                    "SS_SPEECH_SMOKE_MODEL and SS_SPEECH_SMOKE_VAD must be set"
                );
                eprintln!("skipped: set SS_SPEECH_SMOKE_MODEL and SS_SPEECH_SMOKE_VAD to run");
                None
            }
        }
    }

    fn clip() -> Vec<f32> {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/media/speech-clip.flac");
        let mut reader = claxon::FlacReader::open(path).unwrap();
        reader
            .samples()
            .map(|s| s.unwrap() as f32 / 32768.0)
            .collect()
    }

    /// Everything the app does to recognise a recording, in this process.
    fn recognise(model: &Path, vad: &Path) -> usize {
        let options = LoadOptions {
            model_path: model.to_owned(),
            model: &TINY_EN_Q5_1,
            vad: Some((vad.to_owned(), &SILERO_V6_2_0)),
            device: DevicePreference::Auto,
            threads: 2,
            flash_attention: false,
        };
        let cache = std::sync::Arc::new(ModelCache::<WhisperRecognizer>::new());
        ss_speech::threads::spawn_recognition_thread("ss-offline-test", move || {
            let audio = clip();
            cache
                .with(&options, |recognizer| {
                    recognizer
                        .transcribe(
                            &audio,
                            SampleRange {
                                start: 0,
                                end: audio.len(),
                            },
                            &TranscribeOptions::default(),
                            &CancelFlag::new(),
                            &no_progress(),
                        )
                        .unwrap()
                        .words()
                        .count()
                })
                .unwrap()
        })
        .unwrap()
        .join()
        .unwrap()
    }

    #[test]
    fn recognition_opens_no_network_connection() {
        let Some((model, vad)) = models() else { return };
        if in_child() {
            forbid_sockets();
            let words = recognise(&model, &vad);
            // On a line of its own: libtest has already printed "test … ".
            println!("\n{HEARD}{words}");
            open_a_socket();
            return;
        }
        let output = run_child("speech::recognition_opens_no_network_connection");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let heard: usize = stdout
            .lines()
            .find_map(|line| line.split_once(HEARD).map(|(_, n)| n))
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or_else(|| {
                panic!(
                    "recognition did not finish with sockets forbidden ({:?}; SIGSYS here means \
                     it tried to open one)\n{stdout}\n{stderr}",
                    output.status
                )
            });
        assert!(heard >= 10, "heard only {heard} words\n{stderr}");
        assert!(
            killed_for_a_socket(&output),
            "the filter was not in force: {:?}\n{stderr}",
            output.status
        );
    }
}
