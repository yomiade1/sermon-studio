//! The speech models Sermon Studio accepts, pinned by SHA-256.
//!
//! PLAN section 5, item 2: model hashes are trust anchors compiled into the
//! binary. A file is used only if its size and SHA-256 match an entry here.
//! [`read_verified`] reads the whole file once, hashes those bytes and hands
//! the same bytes to the engine, so the file cannot change between the check
//! and the load.
//!
//! The ggml files are from <https://huggingface.co/ggerganov/whisper.cpp> at
//! revision `5359861c739e955e79d9a303bcbc70fb988958b1`; the voice-activity
//! model is from <https://huggingface.co/ggml-org/whisper-vad> at
//! `9ffd54a1e1ee413ddf265af9913beaf518d1639b`. Both are MIT licensed. The
//! hashes match the repositories' own LFS object ids.

use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::SpeechError;

/// What a pinned file is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    /// A whisper.cpp (ggml) speech model.
    WhisperGgml,
    /// The Silero voice-activity model in ggml form, for whisper.cpp.
    VadGgml,
}

/// One model file the app trusts.
#[derive(Debug, PartialEq, Eq)]
pub struct PinnedModel {
    /// A stable id, also the folder name under the models folder.
    pub id: &'static str,
    pub file_name: &'static str,
    pub kind: ModelKind,
    pub bytes: u64,
    /// Lower-case hex.
    pub sha256: &'static str,
}

/// English-only tiny model, 5-bit. Only for the CI smoke test: small and fast,
/// not accurate enough for services.
pub const TINY_EN_Q5_1: PinnedModel = PinnedModel {
    id: "ggml-tiny.en-q5_1",
    file_name: "ggml-tiny.en-q5_1.bin",
    kind: ModelKind::WhisperGgml,
    bytes: 32_166_155,
    sha256: "c77c5766f1cef09b6b7d47f21b546cbddd4157886b3b5d6d4f709e91e66c7c2b",
};

/// One size down from 1.1.1's model, 8-bit.
pub const BASE_Q8_0: PinnedModel = PinnedModel {
    id: "ggml-base-q8_0",
    file_name: "ggml-base-q8_0.bin",
    kind: ModelKind::WhisperGgml,
    bytes: 81_768_585,
    sha256: "c577b9a86e7e048a0b7eada054f4dd79a56bbfa911fbdacf900ac5b567cbb7d9",
};

/// The same model as 1.1.1 ("small", multilingual), 8-bit like 1.1.1's int8.
pub const SMALL_Q8_0: PinnedModel = PinnedModel {
    id: "ggml-small-q8_0",
    file_name: "ggml-small-q8_0.bin",
    kind: ModelKind::WhisperGgml,
    bytes: 264_464_607,
    sha256: "49c8fb02b65e6049d5fa6c04f81f53b867b5ec9540406812c643f177317f779f",
};

/// The same model at full (16-bit) precision.
pub const SMALL_F16: PinnedModel = PinnedModel {
    id: "ggml-small",
    file_name: "ggml-small.bin",
    kind: ModelKind::WhisperGgml,
    bytes: 487_601_967,
    sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
};

/// One size up, 5-bit.
pub const MEDIUM_Q5_0: PinnedModel = PinnedModel {
    id: "ggml-medium-q5_0",
    file_name: "ggml-medium-q5_0.bin",
    kind: ModelKind::WhisperGgml,
    bytes: 539_212_467,
    sha256: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f",
};

/// Silero voice activity detection 6.2.0 for whisper.cpp.
pub const SILERO_V6_2_0: PinnedModel = PinnedModel {
    id: "ggml-silero-v6.2.0",
    file_name: "ggml-silero-v6.2.0.bin",
    kind: ModelKind::VadGgml,
    bytes: 885_098,
    sha256: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
};

/// Every model file the app accepts.
pub const PINNED: &[&PinnedModel] = &[
    &TINY_EN_Q5_1,
    &BASE_Q8_0,
    &SMALL_Q8_0,
    &SMALL_F16,
    &MEDIUM_Q5_0,
    &SILERO_V6_2_0,
];

/// The pinned model with this id.
pub fn find(id: &str) -> Result<&'static PinnedModel, SpeechError> {
    PINNED
        .iter()
        .copied()
        .find(|m| m.id == id)
        .ok_or(SpeechError::UnknownModel)
}

/// Lower-case hex SHA-256 of some bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

/// Read a model file and check it against its pin. Returns the bytes that
/// were checked, for the engine to load from memory.
pub fn read_verified(path: &Path, model: &'static PinnedModel) -> Result<Vec<u8>, SpeechError> {
    let file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => SpeechError::ModelMissing,
        _ => SpeechError::ModelUnreadable(e),
    })?;
    let size = file.metadata().map_err(SpeechError::ModelUnreadable)?.len();
    if size != model.bytes {
        tracing::warn!(
            model = model.id,
            size,
            expected = model.bytes,
            "speech model has the wrong size"
        );
        return Err(SpeechError::ModelMismatch {
            model: model.id,
            actual: format!("{size} bytes"),
        });
    }
    // Read at most one byte more than pinned, so a file that grows while it
    // is read is caught too.
    let capacity = usize::try_from(model.bytes).unwrap_or(0);
    let mut bytes = Vec::with_capacity(capacity);
    file.take(model.bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(SpeechError::ModelUnreadable)?;
    check(&bytes, model)?;
    Ok(bytes)
}

/// Check a file in place (for engines that only load from a path, and for
/// installed files). The file is hashed as it is read, a piece at a time, so
/// a large model is never held in memory; prefer [`read_verified`] where the
/// engine can load from memory.
pub fn verify_file(path: &Path, model: &'static PinnedModel) -> Result<(), SpeechError> {
    let file = std::fs::File::open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => SpeechError::ModelMissing,
        _ => SpeechError::ModelUnreadable(e),
    })?;
    let mut digest = Sha256::new();
    let mut size: u64 = 0;
    let mut reader = file.take(model.bytes + 1);
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(SpeechError::ModelUnreadable)?;
        if read == 0 {
            break;
        }
        let piece = buffer.get(..read).unwrap_or_default();
        digest.update(piece);
        size += u64::try_from(read).unwrap_or(u64::MAX);
    }
    let actual = hex(&digest.finalize());
    if size != model.bytes || actual != model.sha256 {
        tracing::warn!(model = model.id, size, %actual, "speech model hash does not match its pin");
        return Err(SpeechError::ModelMismatch {
            model: model.id,
            actual,
        });
    }
    Ok(())
}

fn check(bytes: &[u8], model: &'static PinnedModel) -> Result<(), SpeechError> {
    let actual = sha256_hex(bytes);
    if u64::try_from(bytes.len()).ok() != Some(model.bytes) || actual != model.sha256 {
        tracing::warn!(model = model.id, %actual, "speech model hash does not match its pin");
        return Err(SpeechError::ModelMismatch {
            model: model.id,
            actual,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_are_well_formed_and_unique() {
        for (i, m) in PINNED.iter().enumerate() {
            assert_eq!(m.sha256.len(), 64, "{}", m.id);
            assert!(
                m.sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            );
            assert!(m.file_name.starts_with(m.id), "{}", m.id);
            assert!(
                PINNED[i + 1..]
                    .iter()
                    .all(|o| o.id != m.id && o.sha256 != m.sha256)
            );
        }
    }

    #[test]
    fn sha256_hex_matches_a_known_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    static TEST_PIN: PinnedModel = PinnedModel {
        id: "test",
        file_name: "test.bin",
        kind: ModelKind::WhisperGgml,
        bytes: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    #[test]
    fn a_matching_file_is_accepted_and_others_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.bin");

        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(read_verified(&path, &TEST_PIN).unwrap(), b"abc");

        std::fs::write(&path, b"abd").unwrap();
        assert!(matches!(
            read_verified(&path, &TEST_PIN),
            Err(SpeechError::ModelMismatch { .. })
        ));

        std::fs::write(&path, b"abcd").unwrap();
        assert!(matches!(
            read_verified(&path, &TEST_PIN),
            Err(SpeechError::ModelMismatch { .. })
        ));

        assert!(matches!(
            read_verified(&dir.path().join("missing.bin"), &TEST_PIN),
            Err(SpeechError::ModelMissing)
        ));
    }

    #[test]
    fn unknown_ids_are_refused() {
        assert!(find("ggml-small-q8_0").is_ok());
        assert!(matches!(find("ggml-large"), Err(SpeechError::UnknownModel)));
    }
}
