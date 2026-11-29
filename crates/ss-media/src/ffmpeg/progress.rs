//! FFmpeg's `-progress` output: `key=value` lines, one block per report.
//!
//! 1.1.1 reads `out_time_us`, `out_time_ms` (also microseconds, despite the
//! name) and `out_time` (`core/ffmpeg.py` `_parse_out_time`). This parser does
//! the same, ignores `N/A` and negative times, and reports only when the time
//! moves forward or FFmpeg says `progress=end`, so a stuck FFmpeg that keeps
//! repeating the same time does not count as progress for the watchdog.

use ss_core::Millis;

/// What one chunk of progress output said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProgressUpdate {
    /// The newest output time, if it moved forward in this chunk.
    pub out_time: Option<Millis>,
    /// FFmpeg reported `progress=end`.
    pub ended: bool,
}

impl ProgressUpdate {
    /// Whether this counts as progress for the watchdog.
    pub fn advanced(&self) -> bool {
        self.out_time.is_some() || self.ended
    }
}

/// Reads `-progress` output in whatever pieces the pipe delivers it.
#[derive(Debug, Default)]
pub struct ProgressParser {
    line: Vec<u8>,
    last: Option<Millis>,
}

/// Longest line kept; anything longer is not a progress line.
const MAX_LINE: usize = 256;

impl ProgressParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// The newest output time seen so far.
    pub fn last(&self) -> Option<Millis> {
        self.last
    }

    /// Feed bytes from the pipe.
    pub fn feed(&mut self, bytes: &[u8]) -> ProgressUpdate {
        let mut update = ProgressUpdate::default();
        for &byte in bytes {
            if byte == b'\n' {
                let line = std::mem::take(&mut self.line);
                self.line_done(&line, &mut update);
            } else if self.line.len() < MAX_LINE {
                self.line.push(byte);
            }
        }
        update
    }

    fn line_done(&mut self, line: &[u8], update: &mut ProgressUpdate) {
        let Ok(text) = std::str::from_utf8(line) else {
            return;
        };
        let text = text.trim();
        let Some((key, value)) = text.split_once('=') else {
            return;
        };
        let value = value.trim();
        let time = match key.trim() {
            "out_time_us" | "out_time_ms" => value
                .parse::<i64>()
                .ok()
                .filter(|us| *us >= 0)
                .map(|us| Millis::from_millis(us / 1000)),
            "out_time" => parse_clock(value),
            "progress" => {
                if value == "end" {
                    update.ended = true;
                }
                None
            }
            _ => None,
        };
        if let Some(time) = time
            && self.last.is_none_or(|last| time > last)
        {
            self.last = Some(time);
            update.out_time = Some(time);
        }
    }
}

/// `HH:MM:SS.ffffff`, as FFmpeg writes `out_time`. Negative times are ignored.
fn parse_clock(value: &str) -> Option<Millis> {
    if value.starts_with('-') {
        return None;
    }
    let mut parts = value.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let s = parts.next()?;
    if parts.next().is_some() || h < 0 || !(0..60).contains(&m) {
        return None;
    }
    let (whole, frac) = s.split_once('.').unwrap_or((s, ""));
    let whole: i64 = whole.parse().ok()?;
    if !(0..60).contains(&whole) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut ms = 0;
    for (i, digit) in frac.bytes().take(3).enumerate() {
        ms += i64::from(digit - b'0') * [100, 10, 1][i];
    }
    Some(Millis::from_millis(((h * 60 + m) * 60 + whole) * 1000 + ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: i64) -> Option<Millis> {
        Some(Millis::from_millis(v))
    }

    #[test]
    fn reads_a_report_block() {
        let mut p = ProgressParser::new();
        let u = p.feed(
            b"bitrate=  64.0kbits/s\ntotal_size=12345\nout_time_us=1500000\nout_time_ms=1500000\nout_time=00:00:01.500000\nspeed=95.2x\nprogress=continue\n",
        );
        assert_eq!(u.out_time, ms(1500));
        assert!(!u.ended);
    }

    #[test]
    fn lines_split_across_reads_are_joined() {
        let mut p = ProgressParser::new();
        assert_eq!(p.feed(b"out_ti").out_time, None);
        assert_eq!(p.feed(b"me_us=2500").out_time, None);
        assert_eq!(p.feed(b"000\n").out_time, ms(2500));
    }

    #[test]
    fn a_repeated_time_is_not_progress() {
        let mut p = ProgressParser::new();
        assert!(p.feed(b"out_time_us=1000000\n").advanced());
        let again = p.feed(b"out_time_us=1000000\nprogress=continue\n");
        assert!(!again.advanced());
        assert!(p.feed(b"progress=end\n").ended);
    }

    #[test]
    fn unknown_negative_and_damaged_values_are_ignored() {
        let mut p = ProgressParser::new();
        for line in [
            &b"out_time_us=N/A\n"[..],
            b"out_time_us=-23000\n",
            b"out_time=-00:00:00.023000\n",
            b"out_time=00:61:00\n",
            b"out_time=1:2\n",
            b"frame=12\n",
            b"\xff\xfe=\n",
            b"no equals sign\n",
        ] {
            assert_eq!(p.feed(line), ProgressUpdate::default(), "{line:?}");
        }
        assert_eq!(p.last(), None);
    }

    #[test]
    fn clock_times_parse_like_the_legacy_regex() {
        assert_eq!(parse_clock("01:02:03.456789"), ms(3_723_456));
        assert_eq!(parse_clock("00:00:07"), ms(7000));
        assert_eq!(parse_clock("10:00:00.5"), ms(36_000_500));
    }

    #[test]
    fn overlong_lines_do_not_grow_without_bound() {
        let mut p = ProgressParser::new();
        p.feed(&[b'x'; 10_000]);
        assert!(p.line.len() <= MAX_LINE);
        p.feed(b"\nout_time_us=1000\n");
        assert_eq!(p.last(), ms(1));
    }
}
