//! The bundled FFmpeg, run as a restricted, contained child process (P2-01).
//!
//! - [`Ffmpeg`] finds the bundle (one folder, never `PATH`) and checks it
//!   against compiled-in SHA-256 pins before every run ([`pins`]).
//! - [`Args`] builds command lines that only open local files of the accepted
//!   kinds, with `-protocol_whitelist file,pipe` and `-format_whitelist`.
//! - Every run is contained (Windows job object with kill-on-close; Linux
//!   parent-death signal), read without blocking, guarded by a [`Watchdog`],
//!   and stopped within one poll of [`Cancel::cancel`].
//! - [`Ffmpeg::probe`] reads a recording once and pins one audio stream and
//!   one timeline that every later step uses ([`MediaInfo`]).

pub mod args;
mod bundle;
mod cancel;
pub(crate) mod child;
mod error;
pub mod pins;
mod probe;
mod progress;

pub use args::{ALLOWED_DEMUXERS, Args, Demuxer, PROTOCOL_WHITELIST};
pub use bundle::{BUNDLE_FOLDER, Ffmpeg};
pub use cancel::Cancel;
pub use child::{POLL, Watchdog};
pub use error::{MediaError, Result};
pub use probe::{AudioStream, MediaInfo};
pub use progress::{ProgressParser, ProgressUpdate};

use ss_core::Millis;

use bundle::Program;

impl Ffmpeg {
    /// Run FFmpeg with `args` (start them with [`Args::ffmpeg`]`(false)`).
    /// Standard output goes to `on_stdout` as it arrives; it returns whether
    /// the data counts as progress for the watchdog. Returns the end of
    /// FFmpeg's error output.
    ///
    /// # Errors
    ///
    /// The bundle fails its check, FFmpeg fails, stalls or is stopped, or
    /// `on_stdout` fails.
    pub fn run(
        &self,
        args: &Args,
        on_stdout: &mut dyn FnMut(&[u8]) -> Result<bool>,
        watchdog: Watchdog,
        cancel: &Cancel,
    ) -> Result<String> {
        self.run_program(Program::Ffmpeg, args, on_stdout, watchdog, cancel)
    }

    /// Run FFmpeg with progress reports on standard output (start `args` with
    /// [`Args::ffmpeg`]`(true)`). `on_progress` gets the fraction of
    /// `expected` done, or `None` when the length is not known.
    ///
    /// # Errors
    ///
    /// As [`Ffmpeg::run`].
    pub fn run_with_progress(
        &self,
        args: &Args,
        expected: Option<Millis>,
        on_progress: &mut dyn FnMut(Option<f64>),
        watchdog: Watchdog,
        cancel: &Cancel,
    ) -> Result<()> {
        let mut parser = ProgressParser::new();
        let mut on_stdout = |bytes: &[u8]| {
            let update = parser.feed(bytes);
            if let Some(t) = update.out_time {
                on_progress(fraction(t, expected));
            }
            Ok(update.advanced())
        };
        self.run_program(Program::Ffmpeg, args, &mut on_stdout, watchdog, cancel)
            .map(|_| ())
    }

    pub(crate) fn run_program(
        &self,
        program: Program,
        args: &Args,
        on_stdout: &mut dyn FnMut(&[u8]) -> Result<bool>,
        watchdog: Watchdog,
        cancel: &Cancel,
    ) -> Result<String> {
        let verified = self.verify(program, cancel)?;
        let mut command = child::command(&verified.program, &verified.folder);
        command.args(args.as_slice());
        tracing::debug!(?program, args = %args.redacted(), "running FFmpeg");
        let finished = child::run(command, on_stdout, watchdog, cancel)?;
        drop(verified);
        finished.success()
    }
}

fn fraction(t: Millis, expected: Option<Millis>) -> Option<f64> {
    let total = expected?.as_millis();
    if total <= 0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let f = t.as_millis() as f64 / total as f64;
    Some(f.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_fractions_are_clamped() {
        let ms = Millis::from_millis;
        assert_eq!(fraction(ms(500), Some(ms(1000))), Some(0.5));
        assert_eq!(fraction(ms(1500), Some(ms(1000))), Some(1.0));
        assert_eq!(fraction(ms(500), None), None);
        assert_eq!(fraction(ms(500), Some(ms(0))), None);
    }
}
