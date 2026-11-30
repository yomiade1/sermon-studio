//! Waveform peaks for the interface (P3-03).
//!
//! [`peaks_get`] answers one question: the loudness of a stretch of a
//! sermon's service at one zoom level. The interface asks for a level and a
//! range; it never learns where the file is. The answer is small: at most
//! [`MAX_BINS`] bins, each a byte from 0 (silence) to 255 (full scale).
//!
//! The peaks come from the project's `waveform_peaks.npy` (10 bins a second,
//! as 1.1.1 writes it), read from the folder this build writes to, or else
//! from the project's own folder, which is only read. Coarser levels (one bin
//! a second, one bin in ten seconds) are the maximum over finer bins, as
//! [`ss_media::peaks::PeakBuilder`] makes them. A finer level than the file
//! holds is answered with the finest there is, and the answer says which.
//!
//! The last few files read are kept in memory, keyed by size and change time,
//! so scrolling through a service does not read the file again.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use ss_media::decode::PEAKS_FILE;
use tauri::State;

use crate::library::{Library, LibraryError};

/// The most bins one answer carries.
pub const MAX_BINS: u32 = 4096;

/// The bin lengths kept, finest first, in milliseconds. The file holds the
/// first; the rest are made from it.
pub const LEVELS_MS: [u32; 3] = [100, 1000, 10_000];

/// How many files are kept in memory.
const CACHED: usize = 4;

/// A stretch of a service's waveform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PeakSlice {
    /// The length of one bin, in milliseconds: the level asked for, or the
    /// finest there is when that is finer.
    pub bin_ms: u32,
    /// The index of the first bin in `values`.
    pub first_bin: u32,
    /// How many bins this level has for the whole service.
    pub total_bins: u32,
    /// The loudest sample in each bin, 0 (silence) to 255 (full scale).
    pub values: Vec<u8>,
}

/// One file's levels, finest first.
#[derive(Debug)]
struct Levels(Vec<(u32, Vec<u8>)>);

impl Levels {
    fn from_peaks(peaks: &[f32]) -> Self {
        let finest: Vec<u8> = peaks.iter().map(|&v| quantise(v)).collect();
        let mut levels = Vec::with_capacity(LEVELS_MS.len());
        for &bin_ms in &LEVELS_MS[1..] {
            let group = (bin_ms / LEVELS_MS[0]) as usize;
            let values = finest
                .chunks(group)
                .map(|c| c.iter().copied().max().unwrap_or(0))
                .collect();
            levels.push((bin_ms, values));
        }
        levels.insert(0, (LEVELS_MS[0], finest));
        Self(levels)
    }

    /// The coarsest level whose bins are no longer than `bin_ms`, or the
    /// finest there is.
    fn level(&self, bin_ms: u32) -> &(u32, Vec<u8>) {
        let mut chosen = &self.0[0];
        for level in &self.0 {
            if level.0 <= bin_ms {
                chosen = level;
            }
        }
        chosen
    }

    fn slice(&self, bin_ms: u32, from_ms: u32, to_ms: u32) -> PeakSlice {
        let (bin_ms, values) = {
            let level = self.level(bin_ms);
            (level.0, &level.1)
        };
        let total = u32::try_from(values.len()).unwrap_or(u32::MAX);
        let first = (from_ms / bin_ms).min(total);
        let last = to_ms.div_ceil(bin_ms).clamp(first, total);
        let last = last.min(first.saturating_add(MAX_BINS));
        PeakSlice {
            bin_ms,
            first_bin: first,
            total_bins: total,
            values: values[first as usize..last as usize].to_vec(),
        }
    }
}

/// 0 to 1 as a byte, rounding; anything out of range is clamped.
fn quantise(v: f32) -> u8 {
    let scaled = (v.clamp(0.0, 1.0) * 255.0).round();
    // In 0..=255 after the clamp.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = scaled as u8;
    byte
}

/// Which file, as it was when read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileKey {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

impl FileKey {
    fn of(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        meta.is_file().then(|| Self {
            path: path.to_owned(),
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

/// The last few peaks files read.
#[derive(Debug, Default)]
pub struct PeaksCache(Mutex<VecDeque<(FileKey, Arc<Levels>)>>);

impl PeaksCache {
    fn get(&self, path: &Path) -> Result<Arc<Levels>, LibraryError> {
        let key = FileKey::of(path).ok_or_else(not_ready)?;
        {
            let cached = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, levels)) = cached.iter().find(|(k, _)| *k == key) {
                return Ok(Arc::clone(levels));
            }
        }
        let peaks = ss_media::peaks::read_npy(path).map_err(|error| {
            tracing::warn!(%error, "the waveform could not be read");
            LibraryError::Unavailable {
                message: "The waveform could not be read. Check this recording’s files.".into(),
            }
        })?;
        let levels = Arc::new(Levels::from_peaks(&peaks));
        let mut cached = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        cached.retain(|(k, _)| k.path != key.path);
        cached.push_front((key, Arc::clone(&levels)));
        cached.truncate(CACHED);
        Ok(levels)
    }
}

fn not_ready() -> LibraryError {
    LibraryError::Unavailable {
        message: "The waveform is not ready yet.".into(),
    }
}

/// The peaks file: where this build writes the project's files, or else the
/// project's own folder.
fn peaks_path(folder: &str, work_folder: Option<&str>) -> Option<PathBuf> {
    work_folder
        .into_iter()
        .chain(std::iter::once(folder))
        .map(|f| Path::new(f).join(PEAKS_FILE))
        .find(|p| p.is_file())
}

/// The waveform of `project` between `from_ms` and `to_ms`, at about
/// `bin_ms` milliseconds a bin. `None` while the sermon has no waveform yet.
/// At most [`MAX_BINS`] bins come back; ask again from where it stopped.
///
/// # Errors
///
/// [`LibraryError`] if the library cannot be read, has no such sermon, or the
/// waveform file is damaged.
#[tauri::command]
#[specta::specta]
pub async fn peaks_get(
    library: State<'_, Library>,
    cache: State<'_, Arc<PeaksCache>>,
    project: String,
    bin_ms: u32,
    from_ms: u32,
    to_ms: u32,
) -> Result<Option<PeakSlice>, LibraryError> {
    let cache = Arc::clone(&cache);
    library
        .read(move |reader| {
            let record =
                reader
                    .project_record(&project)?
                    .ok_or_else(|| LibraryError::Unavailable {
                        message: "This sermon is not in the library.".into(),
                    })?;
            let Some(path) = peaks_path(&record.folder, record.work_folder.as_deref()) else {
                return Ok(None);
            };
            let levels = cache.get(&path)?;
            Ok(Some(levels.slice(bin_ms, from_ms, to_ms)))
        })
        .await
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use ss_core::{ProjectId, SermonMetadata};
    use ss_store::{Change, Durability, NewProject, SourceFile};
    use tauri::Manager;

    use super::*;
    use crate::tests::{app, invoke, window};

    fn ramp(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let v = (i % 100) as f32 / 99.0;
                v
            })
            .collect()
    }

    #[test]
    fn levels_are_maxima_and_slices_are_clamped() {
        let levels = Levels::from_peaks(&ramp(250));
        assert_eq!(levels.0.len(), 3);
        assert_eq!(levels.0[1].1.len(), 25);
        assert_eq!(levels.0[2].1.len(), 3);
        assert_eq!(levels.0[1].1[9], 255, "bins 90..99 hold the 1.0");
        assert_eq!(levels.0[1].1[0], quantise(9.0 / 99.0));

        // Finer than the file: the finest there is.
        let s = levels.slice(10, 1000, 2000);
        assert_eq!((s.bin_ms, s.first_bin, s.total_bins), (100, 10, 250));
        assert_eq!(s.values.len(), 10);
        // Between levels: the coarsest no longer than asked.
        assert_eq!(levels.slice(5000, 0, 25_000).bin_ms, 1000);
        assert_eq!(levels.slice(60_000, 0, 25_000).bin_ms, 10_000);
        // A partial last bin is included; past the end is empty.
        let s = levels.slice(100, 24_950, 99_000);
        assert_eq!((s.first_bin, s.values.len()), (249, 1));
        assert!(levels.slice(100, 30_000, 40_000).values.is_empty());
        assert!(levels.slice(100, 5000, 1000).values.is_empty());
    }

    #[test]
    fn an_answer_is_never_more_than_the_cap() {
        let levels = Levels::from_peaks(&vec![0.5; 54_000]);
        let s = levels.slice(100, 0, 5_400_000);
        assert_eq!(s.values.len(), MAX_BINS as usize);
        assert_eq!(s.total_bins, 54_000);
        assert!(s.values.iter().all(|&v| v == 128));
    }

    #[test]
    fn quantising_rounds_and_clamps() {
        assert_eq!(quantise(0.0), 0);
        assert_eq!(quantise(1.0), 255);
        assert_eq!(quantise(2.0), 255);
        assert_eq!(quantise(-1.0), 0);
        assert_eq!(quantise(0.5), 128);
    }

    fn add(app: &tauri::App<tauri::test::MockRuntime>, folder: &Path) -> String {
        use ss_pipeline::queue::recording::StoreSource;
        let id = ProjectId::generate().as_str().to_owned();
        app.state::<Library>()
            .handle()
            .open()
            .unwrap()
            .store()
            .apply(
                vec![Change::AddProject {
                    project: NewProject {
                        id: id.clone(),
                        folder: folder.to_string_lossy().into_owned(),
                        source: SourceFile {
                            path: folder.join("service.wav").to_string_lossy().into_owned(),
                            size: 11,
                            mtime_ns: 1,
                            sha256: None,
                        },
                        duration_ms: Some(25_000),
                        metadata: SermonMetadata::default(),
                    },
                }],
                Durability::Full,
            )
            .unwrap();
        id
    }

    #[test]
    fn the_interface_gets_bytes_not_paths() {
        let dir = tempfile::tempdir().unwrap();
        let app = app(&dir);
        let w = window(&app, "main");
        let folder = dir.path().join("project");
        std::fs::create_dir_all(&folder).unwrap();
        // Opens the library.
        invoke(&w, "library_count", json!({})).unwrap();
        let id = add(&app, &folder);

        let ask = |from: u32, to: u32| {
            invoke(
                &w,
                "peaks_get",
                json!({ "project": id, "binMs": 1000, "fromMs": from, "toMs": to }),
            )
        };
        // No waveform yet.
        assert_eq!(ask(0, 25_000).unwrap(), serde_json::Value::Null);

        ss_media::peaks::write_npy(&folder.join(PEAKS_FILE), &ramp(250)).unwrap();
        let answer = ask(2000, 5000).unwrap();
        assert_eq!(answer["binMs"], 1000);
        assert_eq!(answer["firstBin"], 2);
        assert_eq!(answer["totalBins"], 25);
        assert_eq!(answer["values"].as_array().unwrap().len(), 3);
        let text = answer.to_string();
        assert!(!text.contains(&*folder.to_string_lossy()), "{text}");

        // A changed file is read again.
        ss_media::peaks::write_npy(&folder.join(PEAKS_FILE), &vec![0.0; 300]).unwrap();
        let answer = ask(0, 30_000).unwrap();
        assert_eq!(answer["totalBins"], 30);
        assert!(answer["values"].as_array().unwrap().iter().all(|v| v == 0));

        // A damaged file says so in plain words.
        std::fs::write(folder.join(PEAKS_FILE), b"not numpy at all").unwrap();
        let error = ask(0, 1000).unwrap_err();
        assert_eq!(error["kind"], "unavailable");

        // An unknown sermon.
        let error = invoke(
            &w,
            "peaks_get",
            json!({ "project": "nope", "binMs": 100, "fromMs": 0, "toMs": 1 }),
        )
        .unwrap_err();
        assert_eq!(error["message"], "This sermon is not in the library.");
    }

    #[test]
    fn the_work_folder_is_read_first() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        ss_media::peaks::write_npy(&old.join(PEAKS_FILE), &[0.5]).unwrap();
        let old_s = old.to_string_lossy().into_owned();
        let new_s = new.to_string_lossy().into_owned();
        assert_eq!(
            peaks_path(&old_s, Some(&new_s)),
            Some(old.join(PEAKS_FILE)),
            "falls back to the project's own folder"
        );
        ss_media::peaks::write_npy(&new.join(PEAKS_FILE), &[0.25]).unwrap();
        assert_eq!(peaks_path(&old_s, Some(&new_s)), Some(new.join(PEAKS_FILE)));
        assert_eq!(
            peaks_path(&dir.path().join("none").to_string_lossy(), None),
            None
        );
    }
}
