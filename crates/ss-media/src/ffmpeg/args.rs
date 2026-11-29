//! Building FFmpeg command lines that can only do what Sermon Studio means.
//!
//! PLAN section 5, item 4. Every input is opened with
//! `-protocol_whitelist file,pipe` and `-format_whitelist` set to the
//! containers 1.1.1 accepts (`core/fileutil.py` `SUPPORTED`), so a file cannot
//! make FFmpeg open a network address, another file through a playlist or
//! concat list, or a device. Every path is made absolute and given the
//! `file:` prefix, so a name that starts with `-` is never read as an option
//! and a name with a `:` is never read as a protocol.

use std::ffi::{OsStr, OsString};
use std::path::Path;

use super::error::{MediaError, Result};

/// The containers Sermon Studio reads, by FFmpeg demuxer name. `mov` covers
/// MP4, M4A and MOV; `matroska` covers MKV.
pub const ALLOWED_DEMUXERS: &[&str] = &["mp3", "mov", "wav", "flac", "matroska"];

/// The protocols FFmpeg may use: local files and the pipes to this process.
pub const PROTOCOL_WHITELIST: &str = "file,pipe";

/// A container FFmpeg found and Sermon Studio accepts. Later steps pass it
/// with `-f`, so FFmpeg cannot guess differently a second time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(transparent)]
pub struct Demuxer(&'static str);

impl Demuxer {
    pub const MP3: Self = Self("mp3");

    /// The accepted demuxer behind an FFmpeg `format_name`, such as
    /// `mov,mp4,m4a,3gp,3g2,mj2` or `matroska,webm`. FFmpeg's demuxer name is
    /// the list's first entry.
    pub fn from_format_name(format_name: &str) -> Option<Self> {
        let first = format_name.split(',').next()?.trim();
        ALLOWED_DEMUXERS
            .iter()
            .find(|name| **name == first)
            .map(|name| Self(name))
    }

    pub fn name(self) -> &'static str {
        self.0
    }
}

impl<'de> serde::Deserialize<'de> for Demuxer {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Self::from_format_name(&name)
            .ok_or_else(|| serde::de::Error::custom("not an accepted container"))
    }
}

/// The `file:` address of a path: absolute, so it never starts with `-`.
///
/// # Errors
///
/// The current folder cannot be found (for a relative path).
pub fn file_url(path: &Path) -> Result<OsString> {
    let absolute = std::path::absolute(path).map_err(|e| MediaError::io(path, e))?;
    let mut url = OsString::from("file:");
    url.push(absolute.as_os_str());
    Ok(url)
}

/// An FFmpeg or ffprobe argument list, built so that the rules above hold.
#[derive(Debug, Clone, Default)]
pub struct Args {
    args: Vec<OsString>,
}

impl Args {
    /// The start of every FFmpeg run: no banner, no keyboard, errors only,
    /// progress on standard output when `progress` is set.
    pub fn ffmpeg(progress: bool) -> Self {
        let mut a = Self::default();
        a.extend(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
        if progress {
            a.extend(["-progress", "pipe:1", "-nostats", "-stats_period", "0.25"]);
        }
        a
    }

    /// The start of every ffprobe run.
    pub fn ffprobe() -> Self {
        let mut a = Self::default();
        a.extend(["-hide_banner", "-loglevel", "error"]);
        a
    }

    /// Add a media file as an input, restricted as described above. With a
    /// `demuxer`, FFmpeg is told the container instead of guessing it.
    ///
    /// # Errors
    ///
    /// The path cannot be made absolute.
    pub fn input(&mut self, path: &Path, demuxer: Option<Demuxer>) -> Result<&mut Self> {
        self.restrictions();
        if let Some(d) = demuxer {
            self.extend(["-f", d.name()]);
        }
        self.arg("-i");
        self.args.push(file_url(path)?);
        Ok(self)
    }

    /// Add a media file for ffprobe (which takes the file without `-i`).
    ///
    /// # Errors
    ///
    /// The path cannot be made absolute.
    pub fn probe_input(&mut self, path: &Path) -> Result<&mut Self> {
        self.restrictions();
        self.args.push(file_url(path)?);
        Ok(self)
    }

    fn restrictions(&mut self) {
        let formats = ALLOWED_DEMUXERS.join(",");
        self.extend([
            "-protocol_whitelist",
            PROTOCOL_WHITELIST,
            "-format_whitelist",
        ]);
        self.arg(formats);
    }

    /// Write an output to a file.
    ///
    /// # Errors
    ///
    /// The path cannot be made absolute.
    pub fn output_file(&mut self, path: &Path) -> Result<&mut Self> {
        self.args.push(file_url(path)?);
        Ok(self)
    }

    /// Any other argument: codecs, filters, maps. Never a path; use
    /// [`Args::input`] and [`Args::output_file`] for those.
    pub fn arg(&mut self, arg: impl Into<OsString>) -> &mut Self {
        self.args.push(arg.into());
        self
    }

    pub fn extend<I, S>(&mut self, args: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn as_slice(&self) -> &[OsString] {
        &self.args
    }

    /// The arguments with every path left out, for the log.
    pub fn redacted(&self) -> String {
        self.args
            .iter()
            .map(|a| redact(a))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn redact(arg: &OsStr) -> String {
    let text = arg.to_string_lossy();
    if text.starts_with("file:") {
        "file:<path>".to_owned()
    } else {
        text.into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demuxers_come_only_from_the_allow_list() {
        assert_eq!(
            Demuxer::from_format_name("mov,mp4,m4a,3gp,3g2,mj2").map(Demuxer::name),
            Some("mov")
        );
        assert_eq!(
            Demuxer::from_format_name("matroska,webm").map(Demuxer::name),
            Some("matroska")
        );
        assert_eq!(
            Demuxer::from_format_name("wav").map(Demuxer::name),
            Some("wav")
        );
        for refused in [
            "hls", "concat", "ffconcat", "image2", "lavfi", "tee", "", "mp4",
        ] {
            assert_eq!(Demuxer::from_format_name(refused), None, "{refused}");
        }
    }

    #[test]
    fn a_name_starting_with_a_dash_becomes_an_absolute_file_address() {
        let url = file_url(Path::new("-y.wav")).unwrap();
        let text = url.to_string_lossy();
        assert!(text.starts_with("file:"), "{text}");
        let path = Path::new(text.strip_prefix("file:").unwrap());
        assert!(path.is_absolute());
        assert!(text.ends_with("-y.wav"));
    }

    #[test]
    fn every_input_carries_the_restrictions() {
        let mut a = Args::ffmpeg(false);
        a.input(Path::new("/media/a.mp4"), None).unwrap();
        a.input(Path::new("/media/b.wav"), Some(Demuxer::MP3))
            .unwrap();
        let args: Vec<String> = a
            .as_slice()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let inputs: Vec<usize> = args
            .iter()
            .enumerate()
            .filter(|(_, a)| *a == "-i")
            .map(|(i, _)| i)
            .collect();
        assert_eq!(inputs.len(), 2);
        for i in inputs {
            let before = &args[..i];
            let last_whitelist = before
                .iter()
                .rposition(|a| a == "-protocol_whitelist")
                .unwrap();
            assert_eq!(args[last_whitelist + 1], "file,pipe");
            assert_eq!(args[last_whitelist + 2], "-format_whitelist");
            assert_eq!(args[last_whitelist + 3], "mp3,mov,wav,flac,matroska");
            assert!(args[i + 1].starts_with("file:"));
        }
        assert!(!a.redacted().contains("/media/"));
    }
}
