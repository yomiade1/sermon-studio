//! Model pack tests. They follow 1.1.1's (`tests/test_distribution.py`),
//! with small made-up model files and pins, and a signing key made in the
//! test.

use std::hash::{BuildHasher, Hasher};

use ed25519_dalek::{Signer, SigningKey};

use super::*;

static TEST_MODEL: PinnedModel = PinnedModel {
    id: "ggml-test",
    file_name: "ggml-test.bin",
    kind: ModelKind::WhisperGgml,
    bytes: 25,
    sha256: "05edd365ee1dbbdca760e8595a3b95647c10de7805972c1341b189d9c0c709ba",
};
const TEST_MODEL_BYTES: &[u8] = b"test speech model weights";

static TEST_VAD: PinnedModel = PinnedModel {
    id: "ggml-test-vad",
    file_name: "ggml-test-vad.bin",
    kind: ModelKind::VadGgml,
    bytes: 27,
    sha256: "18bada9ba10f0a8cda2521c14ba383ab6a483f1a65bd92b0e9cf6898f382ec76",
};
const TEST_VAD_BYTES: &[u8] = b"test voice activity weights";

static OTHER_MODEL: PinnedModel = PinnedModel {
    id: "ggml-other",
    file_name: "ggml-other.bin",
    kind: ModelKind::WhisperGgml,
    bytes: 16,
    sha256: "5cc64e5def380e30ac5a575f1e9cd94003f95eb087d505e365af0da19d777120",
};
const OTHER_MODEL_BYTES: &[u8] = b"test other model";

static PINS: &[&PinnedModel] = &[&TEST_MODEL, &TEST_VAD, &OTHER_MODEL];

/// A signing key made fresh for each test from the process's random hash
/// keys; no key is stored anywhere.
fn signing_key() -> SigningKey {
    let mut seed = [0u8; 32];
    for chunk in seed.chunks_mut(8) {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u8(0);
        chunk.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    SigningKey::from_bytes(&seed)
}

fn verifier_for(key: &SigningKey) -> Ed25519Verifier {
    Ed25519Verifier::new(&[key.verifying_key().to_bytes()]).unwrap()
}

/// One ZIP entry, written exactly as given.
#[derive(Clone)]
struct Entry {
    name: String,
    data: Vec<u8>,
    /// Unix mode; 0o100644 for a plain file.
    mode: u32,
    /// General-purpose flags; bit 0 means encrypted.
    flags: u16,
    /// 0 stored, 8 deflated.
    method: u16,
}

fn entry(name: &str, data: &[u8]) -> Entry {
    Entry {
        name: name.to_owned(),
        data: data.to_vec(),
        mode: 0o100_644,
        flags: 0,
        method: 0,
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A ZIP file, written by hand so tests can make archives a normal writer
/// refuses to (duplicate names, links, encrypted flags).
fn zip_bytes(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for e in entries {
        let offset = u32::try_from(out.len()).unwrap();
        let crc = crc32(&e.data);
        let size = u32::try_from(e.data.len()).unwrap();
        let name_len = u16::try_from(e.name.len()).unwrap();
        // Local header.
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&e.flags.to_le_bytes());
        out.extend_from_slice(&e.method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // time
        out.extend_from_slice(&0x0021u16.to_le_bytes()); // 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(e.name.as_bytes());
        out.extend_from_slice(&e.data);
        // Central directory record.
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&((3u16 << 8) | 20).to_le_bytes()); // made on Unix
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&e.flags.to_le_bytes());
        central.extend_from_slice(&e.method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x0021u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&[0; 8]); // extra, comment, disk, internal
        central.extend_from_slice(&(e.mode << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(e.name.as_bytes());
    }
    let central_offset = u32::try_from(out.len()).unwrap();
    let count = u16::try_from(entries.len()).unwrap();
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&u32::try_from(central.len()).unwrap().to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn manifest_for(model: &str, files: &[(&PinnedModel, &[u8])]) -> Vec<u8> {
    let files: serde_json::Map<String, serde_json::Value> = files
        .iter()
        .map(|(pin, data)| {
            (
                pin.file_name.to_owned(),
                serde_json::json!({"sha256": models::sha256_hex(data), "size": data.len()}),
            )
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "format": PACK_FORMAT, "model": model, "files": files
    }))
    .unwrap()
}

fn sign(key: &SigningKey, manifest: &[u8]) -> Vec<u8> {
    let mut message = SIGNED_PREFIX.to_vec();
    message.extend_from_slice(manifest);
    key.sign(&message).to_bytes().to_vec()
}

/// The entries of a good, signed pack: the test model and its VAD.
fn good_entries(key: &SigningKey) -> Vec<Entry> {
    let manifest = manifest_for(
        TEST_MODEL.id,
        &[(&TEST_MODEL, TEST_MODEL_BYTES), (&TEST_VAD, TEST_VAD_BYTES)],
    );
    vec![
        entry(MANIFEST_NAME, &manifest),
        entry(SIGNATURE_NAME, &sign(key, &manifest)),
        entry(TEST_MODEL.file_name, TEST_MODEL_BYTES),
        entry(TEST_VAD.file_name, TEST_VAD_BYTES),
    ]
}

struct Setup {
    dir: tempfile::TempDir,
    key: SigningKey,
}

impl Setup {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            key: signing_key(),
        }
    }

    fn write_pack(&self, name: &str, entries: &[Entry]) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, zip_bytes(entries)).unwrap();
        path
    }

    fn models(&self) -> PathBuf {
        self.dir.path().join("models")
    }

    fn install(&self, pack: &Path) -> Result<Installed, PackError> {
        install_with(
            pack,
            &self.models(),
            &verifier_for(&self.key),
            PINS,
            &|_| Ok(u64::MAX),
        )
    }

    fn inspect(&self, pack: &Path) -> Result<PackContents, PackError> {
        open(pack, &verifier_for(&self.key), PINS).map(|o| o.contents)
    }

    /// Every path under the models folder, sorted, with file contents.
    fn tree(&self) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        fn walk(dir: &Path, out: &mut Vec<(PathBuf, Option<Vec<u8>>)>) {
            let Ok(read) = std::fs::read_dir(dir) else {
                return;
            };
            for item in read {
                let path = item.unwrap().path();
                if path.is_dir() {
                    out.push((path.clone(), None));
                    walk(&path, out);
                } else {
                    out.push((path.clone(), Some(std::fs::read(&path).unwrap())));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.models(), &mut out);
        out.sort();
        out
    }
}

#[test]
fn a_signed_pack_installs_offline_and_a_second_install_does_nothing() {
    let setup = Setup::new();
    let pack = setup.write_pack("good.ssmodel", &good_entries(&setup.key));
    let before = std::fs::read(&pack).unwrap();

    let contents = setup.inspect(&pack).unwrap();
    assert_eq!(contents.model, &TEST_MODEL);
    assert_eq!(
        contents.files,
        [
            PackFile {
                pin: &TEST_MODEL,
                size: 25
            },
            PackFile {
                pin: &TEST_VAD,
                size: 27
            }
        ]
    );

    let installed = setup.install(&pack).unwrap();
    assert_eq!(installed.model, &TEST_MODEL);
    assert_eq!(installed.unpacked, 2);
    let model_path = installed_path(&setup.models(), &TEST_MODEL);
    assert_eq!(installed.files[0], (&TEST_MODEL, model_path.clone()));
    assert_eq!(std::fs::read(&model_path).unwrap(), TEST_MODEL_BYTES);
    models::verify_file(&installed.files[1].1, &TEST_VAD).unwrap();
    // No staging folder is left behind.
    let names: Vec<_> = std::fs::read_dir(setup.models())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(names.iter().all(|n| !n.starts_with('.')), "{names:?}");

    let again = setup.install(&pack).unwrap();
    assert_eq!(again.unpacked, 0);
    assert_eq!(again.files, installed.files);
    // The pack is only read.
    assert_eq!(std::fs::read(&pack).unwrap(), before);
}

#[test]
fn unexpected_paths_are_refused_and_nothing_is_installed() {
    // test_pack_rejects_unexpected_paths
    for attack in [
        "../outside",
        "/absolute",
        "C:/drive",
        "nested/ggml-test.bin",
        "..\\ggml-test.bin",
        "ggml-test.bin ",
        "GGML-TEST.BIN",
    ] {
        let setup = Setup::new();
        let mut entries = good_entries(&setup.key);
        entries.pop(); // keep within the entry count
        entries.push(entry(attack, b"bad"));
        let pack = setup.write_pack("bad.ssmodel", &entries);
        let result = setup.install(&pack);
        assert!(
            matches!(result, Err(PackError::UnexpectedEntries(_))),
            "{attack}: {result:?}"
        );
        assert!(setup.tree().is_empty(), "{attack}");
    }
}

#[test]
fn duplicate_names_links_folders_encrypted_and_compressed_entries_are_refused() {
    let setup = Setup::new();
    let good = good_entries(&setup.key);

    let mut duplicate = good.clone();
    duplicate[3] = entry(TEST_MODEL.file_name, TEST_MODEL_BYTES);
    let pack = setup.write_pack("duplicate.ssmodel", &duplicate);
    assert!(matches!(
        setup.install(&pack),
        Err(PackError::UnexpectedEntries(_))
    ));

    type Change = fn(&mut Entry);
    let changes: [(&str, Change); 4] = [
        ("link", |e| e.mode = 0o120_777),
        ("folder", |e| e.mode = 0o040_755),
        ("encrypted", |e| e.flags = 1),
        ("compressed", |e| e.method = 8),
    ];
    for (what, change) in changes {
        let mut entries = good.clone();
        change(&mut entries[2]);
        let pack = setup.write_pack("bad.ssmodel", &entries);
        let result = setup.install(&pack);
        assert!(
            matches!(result, Err(PackError::UnsupportedEntry(_))),
            "{what}: {result:?}"
        );
    }
    assert!(setup.tree().is_empty());
}

#[test]
fn a_tampered_file_never_publishes_a_partial_model() {
    // test_pack_tampering_never_publishes_partial_model: the manifest and
    // signature are good, one file's bytes are not. The speech model unpacks
    // first; when the voice-activity model is the bad one, the good speech
    // model is not published either.
    for bad in [2, 3] {
        let setup = Setup::new();
        let mut entries = good_entries(&setup.key);
        let last = entries[bad].data.len() - 1;
        entries[bad].data[last] ^= 1;
        let pack = setup.write_pack("bad.ssmodel", &entries);
        let result = setup.install(&pack);
        assert!(
            matches!(result, Err(PackError::FileChanged(_))),
            "{bad}: {result:?}"
        );
        assert_eq!(std::fs::read_dir(setup.models()).unwrap().count(), 0);
    }
}

#[test]
fn the_signature_is_required_and_checked() {
    let setup = Setup::new();
    let good = good_entries(&setup.key);

    // No signature.
    let unsigned: Vec<_> = good
        .iter()
        .filter(|e| e.name != SIGNATURE_NAME)
        .cloned()
        .collect();
    let pack = setup.write_pack("unsigned.ssmodel", &unsigned);
    assert!(matches!(setup.inspect(&pack), Err(PackError::NotSigned)));

    // Signed by another key.
    let mut other = good.clone();
    other[1].data = sign(&signing_key(), &other[0].data);
    let pack = setup.write_pack("other.ssmodel", &other);
    assert!(matches!(setup.inspect(&pack), Err(PackError::NotSigned)));

    // The manifest changed after signing (a file swapped for another pinned
    // file, with its real hash).
    let mut swapped = good.clone();
    swapped[0].data = manifest_for(
        OTHER_MODEL.id,
        &[
            (&OTHER_MODEL, OTHER_MODEL_BYTES),
            (&TEST_VAD, TEST_VAD_BYTES),
        ],
    );
    swapped[2] = entry(OTHER_MODEL.file_name, OTHER_MODEL_BYTES);
    let pack = setup.write_pack("swapped.ssmodel", &swapped);
    assert!(matches!(setup.inspect(&pack), Err(PackError::NotSigned)));

    // A signature of the manifest alone, without the prefix.
    let mut bare = good.clone();
    bare[1].data = setup.key.sign(&bare[0].data).to_bytes().to_vec();
    let pack = setup.write_pack("bare.ssmodel", &bare);
    assert!(matches!(setup.inspect(&pack), Err(PackError::NotSigned)));

    // A short signature.
    let mut short = good.clone();
    short[1].data.truncate(63);
    let pack = setup.write_pack("short.ssmodel", &short);
    assert!(matches!(setup.inspect(&pack), Err(PackError::NotSigned)));

    // The build's own keys do not know the test key.
    let pack = setup.write_pack("good.ssmodel", &good);
    assert!(matches!(
        open(&pack, &Ed25519Verifier::publisher(), PINS),
        Err(PackError::NotSigned)
    ));
    assert!(setup.inspect(&pack).is_ok());
    assert!(setup.tree().is_empty());
}

#[test]
fn the_manifest_must_be_valid_and_match_the_archive_and_the_pins() {
    let setup = Setup::new();
    let signed = |manifest: serde_json::Value, files: &[(&PinnedModel, &[u8])]| {
        let manifest = serde_json::to_vec(&manifest).unwrap();
        let mut entries = vec![
            entry(MANIFEST_NAME, &manifest),
            entry(SIGNATURE_NAME, &sign(&setup.key, &manifest)),
        ];
        entries.extend(files.iter().map(|(pin, data)| entry(pin.file_name, data)));
        setup.write_pack("pack.ssmodel", &entries)
    };
    let model = (&TEST_MODEL, TEST_MODEL_BYTES);
    let record =
        |data: &[u8]| serde_json::json!({"sha256": models::sha256_hex(data), "size": data.len()});
    let good_files = serde_json::json!({"ggml-test.bin": record(TEST_MODEL_BYTES)});

    // test_pack_requires_space_and_valid_manifest: a negative size.
    let pack = signed(
        serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test",
            "files": {"ggml-test.bin": {"sha256": TEST_MODEL.sha256, "size": -1}}}),
        &[model],
    );
    assert!(matches!(
        setup.inspect(&pack),
        Err(PackError::ManifestInvalid(_))
    ));

    type Expect = fn(&PackError) -> bool;
    let cases: Vec<(&str, serde_json::Value, Expect)> = vec![
        (
            "the 1.1.1 format",
            serde_json::json!({"format": "sermon-model-pack-v1", "model": "ggml-test", "files": good_files}),
            |e| matches!(e, PackError::LegacyPack),
        ),
        (
            "another format",
            serde_json::json!({"format": "sermon-model-pack-v3", "model": "ggml-test", "files": good_files}),
            |e| matches!(e, PackError::ManifestInvalid(_)),
        ),
        (
            "an unknown model",
            serde_json::json!({"format": PACK_FORMAT, "model": "ggml-large", "files": good_files}),
            |e| matches!(e, PackError::UnknownModel(_)),
        ),
        (
            "a voice-activity model as the model",
            serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test-vad", "files": good_files}),
            |e| matches!(e, PackError::UnknownModel(_)),
        ),
        (
            "a file missing from the list",
            serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test", "files": {}}),
            |e| matches!(e, PackError::ManifestInvalid(_)),
        ),
        (
            "a wrong size",
            serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test",
                "files": {"ggml-test.bin": {"sha256": TEST_MODEL.sha256, "size": 24}}}),
            |e| matches!(e, PackError::ManifestInvalid(_)),
        ),
        (
            "an upper-case checksum",
            serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test",
                "files": {"ggml-test.bin": {"sha256": TEST_MODEL.sha256.to_uppercase(), "size": 25}}}),
            |e| matches!(e, PackError::ManifestInvalid(_)),
        ),
        (
            "a checksum that is not the pin",
            serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test",
                "files": {"ggml-test.bin": {"sha256": OTHER_MODEL.sha256, "size": 25}}}),
            |e| matches!(e, PackError::FileChanged(_)),
        ),
        (
            "an unknown field",
            serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test", "files": good_files, "run": "x"}),
            |e| matches!(e, PackError::ManifestInvalid(_)),
        ),
    ];
    for (what, manifest, expected) in cases {
        let pack = signed(manifest, &[model]);
        let result = setup.inspect(&pack);
        match result {
            Err(ref error) if expected(error) => {}
            other => panic!("{what}: {other:?}"),
        }
    }

    // A second speech model.
    let pack = signed(
        serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test", "files": {
            "ggml-test.bin": record(TEST_MODEL_BYTES), "ggml-other.bin": record(OTHER_MODEL_BYTES)}}),
        &[model, (&OTHER_MODEL, OTHER_MODEL_BYTES)],
    );
    assert!(matches!(
        setup.inspect(&pack),
        Err(PackError::UnexpectedEntries(_))
    ));

    // A manifest over 64 KiB.
    let big = serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test", "files": good_files,
        "padding": "x".repeat(70_000)});
    let pack = signed(big, &[model]);
    assert!(matches!(
        setup.inspect(&pack),
        Err(PackError::ManifestInvalid(_))
    ));

    // Only the model, no voice-activity model: fine.
    let pack = signed(
        serde_json::json!({"format": PACK_FORMAT, "model": "ggml-test", "files": good_files}),
        &[model],
    );
    assert_eq!(setup.inspect(&pack).unwrap().files.len(), 1);
}

#[test]
fn a_legacy_pack_is_refused_with_its_own_message() {
    // The layout 1.1.1's create_pack writes.
    let setup = Setup::new();
    let manifest = br#"{"files":{},"format":"sermon-model-pack-v1","model":"tiny"}"#;
    let pack = setup.write_pack(
        "legacy.ssmodel",
        &[
            entry("config.json", b"{}"),
            entry("model.bin", b"weights"),
            entry(MANIFEST_NAME, manifest),
            entry("tokenizer.json", b"{}"),
            entry("vocabulary.json", b"{}"),
        ],
    );
    let result = setup.install(&pack);
    assert!(matches!(result, Err(PackError::LegacyPack)), "{result:?}");
    assert!(result.unwrap_err().to_string().contains("1.1.1"));
}

#[test]
fn not_a_zip_is_refused() {
    let setup = Setup::new();
    let path = setup.dir.path().join("notes.ssmodel");
    std::fs::write(&path, b"not a zip file").unwrap();
    assert!(matches!(setup.inspect(&path), Err(PackError::NotAPack(_))));
    assert!(matches!(
        setup.inspect(&setup.dir.path().join("missing.ssmodel")),
        Err(PackError::Io(_))
    ));
}

#[test]
fn existing_models_are_kept_and_space_is_checked() {
    // test_failed_final_verification_and_existing_models_are_preserved and
    // test_pack_requires_space_and_valid_manifest.
    let setup = Setup::new();
    let pack = setup.write_pack("good.ssmodel", &good_entries(&setup.key));

    let no_space = install_with(
        &pack,
        &setup.models(),
        &verifier_for(&setup.key),
        PINS,
        &|_| Ok(1024),
    );
    assert!(
        matches!(no_space, Err(PackError::NotEnoughSpace { .. })),
        "{no_space:?}"
    );
    assert!(no_space.unwrap_err().to_string().contains("disk space"));
    assert!(setup.tree().is_empty());

    let installed = setup.install(&pack).unwrap();
    std::fs::write(&installed.files[0].1, b"new unrelated data").unwrap();
    let snapshot = setup.tree();
    let result = setup.install(&pack);
    assert!(
        matches!(result, Err(PackError::DifferentModelInstalled(_))),
        "{result:?}"
    );
    assert_eq!(setup.tree(), snapshot);
}

#[test]
fn the_publisher_verifier_and_bad_keys() {
    // Until the owner adds the publisher key, every pack is refused.
    assert!(!Ed25519Verifier::publisher().verify(b"message", &[0; 64]));
    // Not every 32 bytes are a public key.
    let mut not_a_point = [0xffu8; 32];
    not_a_point[31] = 0x7f;
    assert!(
        Ed25519Verifier::new(&[not_a_point]).is_none() || {
            // Some encodings decode; then nothing verifies against them.
            !Ed25519Verifier::new(&[not_a_point])
                .unwrap()
                .verify(b"m", &[0; 64])
        }
    );
    let key = signing_key();
    let verifier = verifier_for(&key);
    let signature = key.sign(b"message").to_bytes();
    assert!(verifier.verify(b"message", &signature));
    assert!(!verifier.verify(b"messagf", &signature));
}
