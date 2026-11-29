//! Joining the parts with speech into one buffer, and mapping times back.
//!
//! With voice-activity detection, only the parts with speech are recognised,
//! as 1.1.1 does through faster-whisper. The speech parts are copied into one
//! buffer with a short silence between them, and every time the engine
//! reports in that buffer is mapped back to the recording. whisper.cpp's own
//! VAD option maps segment times but not word times (checked in whisper.cpp
//! 1.8.3, `whisper_full_get_token_data_from_state`), so the adapter does the
//! joining itself.

use crate::recognizer::SAMPLE_RATE;

/// The silence put between two speech parts: 0.1 s, as whisper.cpp uses.
pub const GAP_SAMPLES: usize = (SAMPLE_RATE / 10) as usize;

/// One speech part: where it is in the recording and in the joined buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    original: usize,
    joined: usize,
    len: usize,
}

/// The joined buffer and how to map its times back.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechMap {
    pieces: Vec<Piece>,
    joined_len: usize,
}

impl SpeechMap {
    /// Join `parts` (sample ranges in `audio`, sorted, not overlapping) into
    /// one buffer. Parts are clipped to the audio; empty ones are dropped.
    pub fn join(audio: &[f32], parts: &[(usize, usize)]) -> (Self, Vec<f32>) {
        let mut pieces = Vec::with_capacity(parts.len());
        let mut buffer = Vec::new();
        for &(start, end) in parts {
            let end = end.min(audio.len());
            let start = start.min(end);
            if start == end {
                continue;
            }
            if !pieces.is_empty() {
                buffer.resize(buffer.len() + GAP_SAMPLES, 0.0);
            }
            pieces.push(Piece {
                original: start,
                joined: buffer.len(),
                len: end - start,
            });
            buffer.extend_from_slice(&audio[start..end]);
        }
        let joined_len = buffer.len();
        (Self { pieces, joined_len }, buffer)
    }

    /// The whole of `range` as one piece: no voice-activity detection.
    pub fn whole(start: usize, end: usize) -> Self {
        Self {
            pieces: vec![Piece {
                original: start,
                joined: 0,
                len: end.saturating_sub(start),
            }],
            joined_len: end.saturating_sub(start),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.joined_len == 0
    }

    /// Map a sample offset in the joined buffer back to the recording. A time
    /// inside a gap maps to the end of the speech before it.
    pub fn to_original(&self, joined: usize) -> usize {
        let index = self.pieces.partition_point(|p| p.joined <= joined);
        let Some(piece) = index.checked_sub(1).and_then(|i| self.pieces.get(i)) else {
            return self.pieces.first().map_or(joined, |p| p.original);
        };
        piece.original + (joined - piece.joined).min(piece.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_map_back_through_the_gaps() {
        let audio: Vec<f32> = (0..100_000).map(|i| i as f32).collect();
        let (map, buffer) = SpeechMap::join(&audio, &[(1_000, 2_000), (50_000, 50_500)]);
        assert_eq!(buffer.len(), 1_000 + GAP_SAMPLES + 500);
        assert_eq!(buffer[0], 1_000.0);
        assert_eq!(buffer[1_000 + GAP_SAMPLES], 50_000.0);

        assert_eq!(map.to_original(0), 1_000);
        assert_eq!(map.to_original(999), 1_999);
        // In the gap: the end of the first part.
        assert_eq!(map.to_original(1_000 + GAP_SAMPLES / 2), 2_000);
        assert_eq!(map.to_original(1_000 + GAP_SAMPLES), 50_000);
        assert_eq!(map.to_original(1_000 + GAP_SAMPLES + 499), 50_499);
        // Past the end stays at the end of the last part.
        assert_eq!(map.to_original(10_000_000), 50_500);
    }

    #[test]
    fn empty_and_out_of_range_parts_are_dropped() {
        let audio = vec![0.0_f32; 1_000];
        let (map, buffer) = SpeechMap::join(&audio, &[(10, 10), (900, 5_000), (2_000, 3_000)]);
        assert_eq!(buffer.len(), 100);
        assert_eq!(map.to_original(0), 900);
        assert!(SpeechMap::join(&audio, &[]).0.is_empty());
    }

    #[test]
    fn whole_maps_by_offset() {
        let map = SpeechMap::whole(16_000, 32_000);
        assert_eq!(map.to_original(0), 16_000);
        assert_eq!(map.to_original(8_000), 24_000);
    }
}
