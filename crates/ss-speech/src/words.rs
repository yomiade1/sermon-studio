//! Building words from an engine's tokens.
//!
//! Whisper-family engines produce sub-word tokens. A token whose text starts
//! with a space begins a new word; punctuation and word pieces join the word
//! before them. A word's probability is the mean of its tokens'
//! probabilities, as faster-whisper (1.1.1's engine) computes it.

use ss_core::Millis;

use crate::recognizer::Word;

/// One text token, with times already in the recording's milliseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    /// Raw bytes: a token can hold part of a multi-byte character.
    pub bytes: Vec<u8>,
    pub start: Millis,
    pub end: Millis,
    pub probability: f32,
}

/// Group tokens into words.
pub fn words_from_tokens(tokens: &[Token]) -> Vec<Word> {
    let mut words = Vec::new();
    let mut current: Option<(Vec<u8>, Millis, Millis, f32, u32)> = None;
    for token in tokens {
        if token.bytes.is_empty() {
            continue;
        }
        let starts_word = token.bytes[0] == b' ';
        match current.as_mut() {
            Some((bytes, _, end, sum, count)) if !starts_word => {
                bytes.extend_from_slice(&token.bytes);
                *end = (*end).max(token.end);
                *sum += token.probability;
                *count += 1;
            }
            _ => {
                if let Some(word) = current.take() {
                    words.push(finish(word));
                }
                current = Some((
                    token.bytes.clone(),
                    token.start,
                    token.end,
                    token.probability,
                    1,
                ));
            }
        }
    }
    if let Some(word) = current.take() {
        words.push(finish(word));
    }
    words
}

fn finish((bytes, start, end, sum, count): (Vec<u8>, Millis, Millis, f32, u32)) -> Word {
    Word {
        start,
        end: end.max(start),
        text: String::from_utf8_lossy(&bytes).into_owned(),
        // `count` is small; the conversion is exact.
        probability: sum / count as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &[u8], start: i64, end: i64, p: f32) -> Token {
        Token {
            bytes: text.to_vec(),
            start: Millis::from_millis(start),
            end: Millis::from_millis(end),
            probability: p,
        }
    }

    #[test]
    fn pieces_and_punctuation_join_the_word_before() {
        let words = words_from_tokens(&[
            token(b" Bar", 0, 100, 0.5),
            token(b"jona", 100, 300, 1.0),
            token(b",", 300, 310, 0.9),
            token(b" son", 400, 600, 0.8),
        ]);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, " Barjona,");
        assert_eq!(words[0].start, Millis::from_millis(0));
        assert_eq!(words[0].end, Millis::from_millis(310));
        assert!((words[0].probability - 0.8).abs() < 1e-6);
        assert_eq!(words[1].text, " son");
    }

    #[test]
    fn a_character_split_across_tokens_is_rebuilt() {
        // "é" is 0xC3 0xA9; engines can split it across two tokens.
        let words = words_from_tokens(&[
            token(b" caf", 0, 10, 1.0),
            token(&[0xC3], 10, 20, 1.0),
            token(&[0xA9], 20, 30, 1.0),
        ]);
        assert_eq!(words[0].text, " café");
    }

    #[test]
    fn a_first_token_without_a_space_still_makes_a_word() {
        let words = words_from_tokens(&[token(b"Amen", 0, 10, 1.0), token(b".", 10, 20, 1.0)]);
        assert_eq!(words.len(), 1);
        assert_eq!(words[0].text, "Amen.");
    }
}
