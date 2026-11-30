//! The working-audio receipts (`service/audio`, `service/waveform`) match
//! 1.1.1's, and say when `full_service.mp3` need not be made again.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::read_json;
use ss_media::WorkingAudio;
use ss_media::decode::Artifact;
use ss_media::hash::{FileHash, FileIdentity};
use ss_media::peaks::PeakBuilder;
use ss_pipeline::stages::{self, ProjectFiles, ServiceAudio, keys};
use ss_pipeline::{CheckpointStore, MemoryCheckpoints};

fn sha256(bytes: &[u8]) -> String {
    ss_core::json::sha256_hex(bytes)
}

fn working(
    folder: &std::path::Path,
    audio: &[u8],
    source_sha: &str,
    audio_sha: Option<&str>,
) -> WorkingAudio {
    let audio_path = folder.join("full_service.mp3");
    let peaks_path = folder.join("waveform_peaks.npy");
    std::fs::write(&audio_path, audio).unwrap();
    std::fs::write(&peaks_path, b"peaks").unwrap();
    let mut builder = PeakBuilder::new();
    builder.push_f32(&vec![0.25; 16_000 * 2]);
    let peaks = builder.finish();
    WorkingAudio {
        source: FileHash {
            identity: FileIdentity {
                size: 1,
                mtime_ns: 2,
            },
            sha256: source_sha.into(),
            from_cache: false,
        },
        audio: Artifact {
            path: audio_path,
            size: audio.len() as u64,
            sha256: audio_sha.map_or_else(|| sha256(audio), str::to_owned),
        },
        peaks_file: Artifact {
            path: peaks_path,
            size: 5,
            sha256: sha256(b"peaks"),
        },
        samples: peaks.samples,
        peaks,
    }
}

fn files(dir: &tempfile::TempDir) -> ProjectFiles {
    let source = dir.path().join("service.flac");
    std::fs::write(&source, b"original").unwrap();
    let folder = dir.path().join("service_flac");
    std::fs::create_dir_all(&folder).unwrap();
    ProjectFiles { folder, source }
}

#[test]
fn working_audio_receipts_have_1_1_1_fingerprints() {
    let manifest = read_json("golden/service-a/job_manifest/04-after-transcription.json");
    let records = manifest.get("processing_records").unwrap();
    let golden_audio = records.get(keys::SERVICE_AUDIO).unwrap();
    let golden_peaks = records.get(keys::SERVICE_WAVEFORM).unwrap();
    let inputs = golden_audio.get("inputs").unwrap();

    let dir = tempfile::tempdir().unwrap();
    let files = files(&dir);
    let audio_sha = golden_peaks
        .get("inputs")
        .unwrap()
        .get("audio_sha256")
        .unwrap();
    let working = working(
        &files.folder,
        b"mp3",
        inputs.get("source_sha256").unwrap().as_str().unwrap(),
        audio_sha.as_str(),
    );
    let mut store = MemoryCheckpoints::new();
    stages::record_working_audio(
        &mut store,
        &files,
        &working,
        inputs.get("source_identity").unwrap(),
    )
    .unwrap();
    let audio = store.record(keys::SERVICE_AUDIO).unwrap().unwrap();
    let peaks = store.record(keys::SERVICE_WAVEFORM).unwrap().unwrap();
    for (ours, golden) in [(&audio, golden_audio), (&peaks, golden_peaks)] {
        for key in [
            "status",
            "provenance",
            "input_fingerprint",
            "inputs",
            "data_fingerprint",
        ] {
            assert_eq!(ours.get(key), golden.get(key), "{key}");
        }
    }
    let artifact = &audio.get("artifacts").unwrap().as_array().unwrap()[0];
    assert_eq!(
        artifact.get("path").unwrap().as_str(),
        Some("full_service.mp3")
    );
    assert_eq!(artifact.get("sha256"), Some(audio_sha));

    // The later stages take the length from the sample count.
    let service = ServiceAudio::from_working(&working);
    assert_eq!(service.duration.as_millis(), 2_000);
    assert_eq!(service.peaks.len(), 20);
    assert_eq!(Some(service.sha256.as_str()), audio_sha.as_str());
}

#[test]
fn working_audio_is_reused_only_while_it_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let files = files(&dir);
    let working = working(&files.folder, b"mp3 bytes", &"d".repeat(64), None);
    let mut store = MemoryCheckpoints::new();
    let identity = ss_core::json::parse(r#"{"path": "x", "size": 1, "mtime_ns": 2}"#).unwrap();
    stages::record_working_audio(&mut store, &files, &working, &identity).unwrap();
    assert!(stages::working_audio_valid(&store, &files, &"d".repeat(64)).unwrap());
    // Another original, or a changed working file, makes it again.
    assert!(!stages::working_audio_valid(&store, &files, &"e".repeat(64)).unwrap());
    std::fs::write(files.folder.join("full_service.mp3"), b"mp3 bytez").unwrap();
    assert!(!stages::working_audio_valid(&store, &files, &"d".repeat(64)).unwrap());
    assert!(!stages::working_audio_valid(&MemoryCheckpoints::new(), &files, "d").unwrap());
}
