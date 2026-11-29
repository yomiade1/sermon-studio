//! Makes a library of synthetic projects for tests and the start-up timing.
//!
//! Usage: `make-test-library <library.sqlite3> [count]` (count defaults to 1000).
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(path) = args.next().map(PathBuf::from) else {
        eprintln!("Usage: make-test-library <library.sqlite3> [count]");
        return ExitCode::FAILURE;
    };
    let count = match args.next().map(|c| c.to_string_lossy().parse::<usize>()) {
        None => 1_000,
        Some(Ok(count)) => count,
        Some(Err(_)) => {
            eprintln!("The count must be a whole number.");
            return ExitCode::FAILURE;
        }
    };
    match ss_app::testing::make_library(&path, count) {
        Ok(()) => {
            println!("Made a library of {count} synthetic projects.");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("The library could not be made. {error}");
            ExitCode::FAILURE
        }
    }
}
