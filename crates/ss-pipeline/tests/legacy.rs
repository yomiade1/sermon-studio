//! A 1.1.1 project stopped half-way continues without redoing finished
//! chunks: one stopped while recognising the service, one while
//! recognising the sermon. Both are made in the 1.1.1 layout from the
//! `clean` fixture library, imported into a store, and processed from the
//! receipts the importer copied. The 1.1.1 files are never written.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{ScriptedRecognizer, Truth, WindowAudio, fixtures, t, texts_of, words_of};
use ss_core::Millis;
use ss_core::json::{self, Object, Value};
use ss_pipeline::chunks::Span;
use ss_pipeline::stages::{
    self, CutInput, ProjectFiles, Recognition, SermonOutcome, ServiceAudio, keys, no_progress,
    recognition_inputs,
};
use ss_pipeline::{CheckpointStore, StoreCheckpoints};
use ss_speech::{CancelFlag, Recognizer, TranscribeOptions, Word};
use ss_store::Store;
use ss_store::legacy::LegacySource;

const RECORDED_ROOT: &str = "/tmp/ss-legacy-fixtures/clean";
const SERVICE_ID: &str = "job_0000000000000000000000000000c0de";
const SERMON_ID: &str = "job_0000000000000000000000000000beef";
const SERVICE_A_AUDIO: &str = "11d1588c04d35adfa4e637eb1de9804a559aaae01a9bd1e5c2f043fa57240a47";

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Every file under `dir` with its bytes, to show nothing was written.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                stack.push(entry.path());
            } else {
                out.push((entry.path(), std::fs::read(entry.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn obj(value: &Value) -> Object {
    value.as_object().unwrap().clone()
}

fn truncated_chunks(record: &Value, keep: usize) -> Value {
    let mut record = obj(record);
    let chunks = record.get("chunks").unwrap().as_array().unwrap()[..keep].to_vec();
    record.insert("chunks", Value::Array(chunks));
    Value::Object(record)
}

/// Two half-done copies of `service-a`, as 1.1.1 leaves them on disk.
fn write_half_done(library: &Path) {
    let done = json::parse_slice(
        &std::fs::read(library.join("output/service-a_flac/job_manifest.json")).unwrap(),
    )
    .unwrap();
    let records = obj(done.get("processing_records").unwrap());

    // Stopped while recognising the service: three of six chunks done.
    let mut service = obj(&done);
    service.insert("id", SERVICE_ID);
    service.insert(
        "folder",
        format!("{RECORDED_ROOT}/output/half-service_flac"),
    );
    service.insert("stage", "analyzing_service");
    service.insert("service_analysis_complete", false);
    service.insert("service_segments", Value::Array(vec![]));
    service.insert("proposals", Value::Array(vec![]));
    service.insert("cuts", Value::Array(vec![]));
    let mut kept = Object::new();
    for key in [keys::SERVICE_AUDIO, keys::SERVICE_WAVEFORM] {
        kept.insert(key, records.get(key).unwrap().clone());
    }
    kept.insert(
        keys::SERVICE_CHUNKS,
        truncated_chunks(records.get(keys::SERVICE_CHUNKS).unwrap(), 3),
    );
    service.insert("processing_records", Value::Object(kept));

    // Stopped while recognising the sermon: two of five chunks done.
    let mut sermon = obj(&done);
    sermon.insert("id", SERMON_ID);
    sermon.insert("folder", format!("{RECORDED_ROOT}/output/half-sermon_flac"));
    sermon.insert("stage", "transcribing_sermon");
    let mut cut = obj(&done.get("cuts").unwrap().as_array().unwrap()[0]);
    cut.insert("segments", Value::Array(vec![]));
    cut.insert("paragraphs", Value::Array(vec![]));
    cut.insert("raw_text", "");
    cut.insert("transcription_complete", false);
    cut.insert("exported", false);
    cut.insert("human_edited", false);
    cut.insert("transcript_state", Value::Object(Object::new()));
    sermon.insert("cuts", Value::Array(vec![Value::Object(cut)]));
    let mut kept = Object::new();
    for (key, record) in records.iter() {
        match key {
            "cut_1/chunks" => {
                kept.insert(key, truncated_chunks(record, 2));
            }
            "cut_1/transcript" | "cut_1/export" => {}
            _ => {
                kept.insert(key, record.clone());
            }
        }
    }
    sermon.insert("processing_records", Value::Object(kept));

    for (name, manifest) in [("half-service_flac", service), ("half-sermon_flac", sermon)] {
        let folder = library.join("output").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let text = json::python_indented_json(&Value::Object(manifest), 2);
        std::fs::write(folder.join("job_manifest.json"), text).unwrap();
    }
}

struct Imported {
    _dir: tempfile::TempDir,
    root: PathBuf,
    library: PathBuf,
    store: Store,
}

fn imported() -> Imported {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("legacy/clean");
    copy_dir(&fixtures().join("legacy/clean"), &library);
    write_half_done(&library);
    let store = Store::open(&dir.path().join("rebuild/library.sqlite3")).unwrap();
    let source = LegacySource::new(library.join("app"))
        .moved(RECORDED_ROOT, &library)
        .moved("/tmp/ss-legacy-fixtures/media", fixtures().join("media"));
    store.import_legacy(&source).unwrap();
    Imported {
        root: dir.path().to_owned(),
        _dir: dir,
        library,
        store,
    }
}

fn audio(truth: &Truth) -> ServiceAudio {
    ServiceAudio {
        // What ss-media makes from service-a.flac (the 1.1.1 receipt's).
        sha256: SERVICE_A_AUDIO.into(),
        duration: truth.duration,
        peaks: truth.peaks(),
    }
}

/// The rebuild's own folder for the project: 1.1.1's is only read.
fn rebuild_files(root: &Path, name: &str) -> ProjectFiles {
    let folder = root.join("rebuild/output").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    ProjectFiles {
        folder,
        source: fixtures().join("media/service-a.flac"),
    }
}

fn midpoint_from(words: &[Word], from: i64) -> Vec<Word> {
    words
        .iter()
        .filter(|w| w.start.as_millis() + w.end.as_millis() >= 2 * from)
        .cloned()
        .collect()
}

#[test]
fn a_half_recognised_service_continues_from_its_last_finished_chunk() {
    let legacy_before = snapshot(&fixtures().join("legacy"));
    let imported = imported();
    let copy_before = snapshot(&imported.library);
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio(&truth);
    let files = rebuild_files(&imported.root, "half-service_flac");
    let mut store = StoreCheckpoints::new(&imported.store, SERVICE_ID).unwrap();
    assert!(store.record(keys::SERVICE_CHUNKS).unwrap().is_some());

    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let options = TranscribeOptions::default();
    let inputs = recognition_inputs(recognizer.model(), &options);
    let out = stages::transcribe_service(
        &mut store,
        &files,
        &audio,
        &mut window,
        Recognition {
            recognizer: &mut recognizer,
            options: &options,
            inputs: inputs.clone(),
        },
        None,
        &no_progress(),
        &CancelFlag::new(),
    )
    .unwrap();

    // The first 900 s were 1.1.1's; only the rest was recognised.
    assert_eq!(out.legacy_chunks, 3);
    assert_eq!(out.recognised, 3);
    let calls = recognizer.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].start, t(895_000));
    assert_eq!(calls[2].end, t(1_800_000));

    // The kept lines are 1.1.1's, and the words after them are neither
    // lost nor doubled.
    let golden = common::read_json("golden/service-a/service_segments.json");
    let golden = golden.as_array().unwrap();
    let kept: Vec<_> = out.segments.iter().filter(|s| s.words.is_empty()).collect();
    for (got, want) in kept.iter().zip(golden) {
        assert_eq!(got.text, want.get("text").unwrap().as_str().unwrap());
    }
    let join = kept.last().unwrap().end.as_millis().max(900_000);
    assert_eq!(
        texts_of(&words_of(&out.segments)),
        texts_of(&midpoint_from(&truth.words, join))
    );

    // The record now carries the kept chunks and the new ones.
    let reader = imported.store.reader().unwrap();
    let record = reader
        .receipt(SERVICE_ID, keys::SERVICE_CHUNKS)
        .unwrap()
        .unwrap();
    assert_eq!(
        record.get("algorithm").unwrap().as_str(),
        Some("word-time-join-v1")
    );
    let chunks = record.get("chunks").unwrap().as_array().unwrap();
    assert_eq!(chunks.len(), 6);
    let legacy: Vec<_> = chunks
        .iter()
        .filter(|c| c.get("provenance").and_then(Value::as_str) == Some("legacy"))
        .collect();
    assert_eq!(legacy.len(), 3);
    assert!(
        reader
            .receipt(SERVICE_ID, keys::SERVICE_TRANSCRIPT)
            .unwrap()
            .is_some()
    );

    // Started again, nothing is recognised.
    let mut again = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let out2 = stages::transcribe_service(
        &mut store,
        &files,
        &audio,
        &mut window,
        Recognition {
            recognizer: &mut again,
            options: &options,
            inputs,
        },
        None,
        &no_progress(),
        &CancelFlag::new(),
    )
    .unwrap();
    assert_eq!(again.call_count(), 0);
    assert_eq!(out2.segments, out.segments);

    // 1.1.1's files, and the fixture, are as they were.
    assert_eq!(snapshot(&imported.library), copy_before);
    assert_eq!(snapshot(&fixtures().join("legacy")), legacy_before);
}

#[test]
fn a_half_recognised_sermon_continues_from_its_last_finished_chunk() {
    let imported = imported();
    let copy_before = snapshot(&imported.library);
    let truth = Arc::new(Truth::of("service-a"));
    let audio = audio(&truth);
    let reader = imported.store.reader().unwrap();
    let manifest = reader.legacy_manifest(SERMON_ID).unwrap();
    let cut = &manifest.get("cuts").unwrap().as_array().unwrap()[0];
    let at = |v: &Value| Millis::from_secs_f64(v.as_f64().unwrap()).unwrap();
    let bounds = cut.get("audio_bounds").unwrap().as_array().unwrap();
    let input = CutInput {
        id: cut.get("id").unwrap().as_str().unwrap().to_owned(),
        start: at(cut.get("start").unwrap()),
        end: at(cut.get("end").unwrap()),
        human_edited: cut.get("human_edited").unwrap().as_bool().unwrap(),
        text_bounds: Some((at(&bounds[0]), at(&bounds[1]))),
    };
    assert_eq!((input.start, input.end), (t(568_000), t(1_791_600)));

    let mut store = StoreCheckpoints::new(&imported.store, SERMON_ID).unwrap();
    let mut window = WindowAudio::new();
    let mut recognizer = ScriptedRecognizer::new(Arc::clone(&truth), &window);
    let options = TranscribeOptions::default();
    let inputs = recognition_inputs(recognizer.model(), &options);
    let out = stages::sermon_transcript(
        &mut store,
        &input,
        &audio,
        &mut window,
        Recognition {
            recognizer: &mut recognizer,
            options: &options,
            inputs,
        },
        &no_progress(),
        &CancelFlag::new(),
    )
    .unwrap();
    let SermonOutcome::New(out) = out else {
        panic!("kept")
    };
    // 1.1.1's service has no word times, so the sermon is recognised, but
    // only after the two chunks 1.1.1 finished (568 s + 600 s).
    assert!(!out.sliced);
    assert_eq!(out.recognised, 2);
    let calls = recognizer.calls.lock().unwrap().clone();
    assert_eq!(calls[0], Span::new(t(1_163_000), t(1_505_000)));
    let kept: Vec<_> = out.segments.iter().filter(|s| s.words.is_empty()).collect();
    assert!(!kept.is_empty());
    let join = (kept.last().unwrap().end.as_millis() + 568_000).max(1_168_000);
    let want: Vec<Word> = midpoint_from(&truth.words, join)
        .into_iter()
        .filter(|w| w.start.as_millis() + w.end.as_millis() < 2 * 1_791_600)
        .collect();
    assert_eq!(texts_of(&words_of(&out.segments)), texts_of(&want));
    assert!(
        reader
            .receipt(SERMON_ID, "cut_1/transcript")
            .unwrap()
            .is_some()
    );
    assert_eq!(snapshot(&imported.library), copy_before);
}
