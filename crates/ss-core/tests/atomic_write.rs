//! Atomic writes on a real file system, including long paths and, on
//! Windows, files another program holds open.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use ss_core::atomic::{self, RetryPolicy, WriteError};

fn leftovers(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp"))
        .collect()
}

#[test]
fn writes_and_replaces() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("sub").join("output.txt");
    atomic::atomic_write_text(&target, "Hello church volunteers!").unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "Hello church volunteers!"
    );
    atomic::atomic_write(&target, b"second").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"second");
    atomic::atomic_write(&target, b"").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"");
    assert!(leftovers(&dir.path().join("sub")).is_empty());
}

#[test]
fn long_paths_and_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut folder = dir.path().to_owned();
    for n in 0..8 {
        folder.push(format!("{n}-{}", "folder".repeat(8)));
    }
    let name = format!("{}.json", "n".repeat(245));
    let target = folder.join(&name);
    assert!(
        target.as_os_str().len() > 600,
        "path should pass the old 260 limit"
    );
    atomic::atomic_write(&target, b"{}").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"{}");
    atomic::atomic_write(&target, b"[]").unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"[]");
    assert!(leftovers(&folder).is_empty());
}

#[test]
fn a_folder_is_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("taken");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("keep.txt"), b"keep").unwrap();
    let error = atomic::atomic_write_with(&folder, b"x", &RetryPolicy::NONE).unwrap_err();
    assert!(matches!(
        error,
        WriteError::Io { .. } | WriteError::Busy { .. }
    ));
    assert_eq!(error.path(), folder);
    assert!(
        !error.to_string().contains("taken"),
        "messages leave out paths"
    );
    assert_eq!(std::fs::read(folder.join("keep.txt")).unwrap(), b"keep");
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn a_path_without_a_file_name_is_refused() {
    assert!(matches!(
        atomic::atomic_write(Path::new("/"), b"x"),
        Err(WriteError::NoFileName { .. })
    ));
    assert!(matches!(
        atomic::atomic_write(Path::new(".."), b"x"),
        Err(WriteError::NoFileName { .. })
    ));
}

#[test]
fn concurrent_writers_leave_one_whole_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("manifest.json");
    let payloads: Vec<Vec<u8>> = (0..8u8).map(|n| vec![b'a' + n; 64 * 1024]).collect();
    std::thread::scope(|scope| {
        for payload in &payloads {
            let target = &target;
            scope.spawn(move || {
                for _ in 0..10 {
                    atomic::atomic_write(target, payload).unwrap();
                }
            });
        }
    });
    let written = std::fs::read(&target).unwrap();
    assert!(payloads.contains(&written));
    assert!(leftovers(dir.path()).is_empty());
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Duration;

    fn lock(path: &Path) -> std::fs::File {
        // No sharing at all, as some backup programs and virus checkers do.
        OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    }

    #[test]
    fn waits_for_a_file_another_program_holds() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("job_manifest.json");
        std::fs::write(&target, b"old").unwrap();
        let held = lock(&target);
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(held);
        });
        atomic::atomic_write(&target, b"new").unwrap();
        release.join().unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(leftovers(dir.path()).is_empty());
    }

    #[test]
    fn reports_a_file_that_stays_busy() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("job_manifest.json");
        std::fs::write(&target, b"old").unwrap();
        let held = lock(&target);
        let policy = RetryPolicy {
            attempts: 3,
            first_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(5),
        };
        let error = atomic::atomic_write_with(&target, b"new", &policy).unwrap_err();
        assert!(matches!(error, WriteError::Busy { .. }), "{error:?}");
        drop(held);
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        assert!(leftovers(dir.path()).is_empty());
    }
}
