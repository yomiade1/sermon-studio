//! The FFmpeg files Sermon Studio trusts, pinned by SHA-256.
//!
//! PLAN section 5, items 2 and 3: the FFmpeg hash is a trust anchor compiled
//! into the binary. A bundle is used only if every file here is present with
//! this size and SHA-256. There is no other way in: no setting, no
//! environment variable and no search of `PATH`.
//!
//! **Windows** (the shipped app): the bundle 1.1.1 ships, BtbN's Windows x64
//! LGPL shared build `n8.1.3-24-g92611900bb-20261027`. The hashes are the ones
//! in `vendor/ffmpeg-approval.json`, which the legacy integration tool wrote
//! from the files it extracted from the archive whose SHA-256 is in
//! `vendor/ffmpeg/origin.json` (`092b5e24…adb5`). On Windows the libraries are
//! loaded from the same folder as `ffmpeg.exe`, so they are pinned too:
//! a changed library would change what runs as surely as a changed program.
//!
//! **Linux x86-64** (development and CI only; never shipped): BtbN's Linux x64
//! LGPL static build `n8.1.3-1004-g8524289d26-20261128`, the build the golden
//! files were captured with (`fixtures/golden/README.md`). The archive and
//! these hashes are checked by `crates/ss-media/tests/fetch-ffmpeg.sh`.
//!
//! Any other target has no pins, so it has no FFmpeg.

/// One file of the bundle.
#[derive(Debug, PartialEq, Eq)]
pub struct PinnedFile {
    /// The file name inside the bundle folder.
    pub name: &'static str,
    /// The size, where the record of the build gives it. It only lets a
    /// wrong file be refused before it is read; the hash decides.
    pub bytes: Option<u64>,
    /// Lower-case hex.
    pub sha256: &'static str,
}

/// A whole bundle: the two programs and anything they load from beside them.
#[derive(Debug, PartialEq, Eq)]
pub struct PinnedBundle {
    /// A name for the log.
    pub id: &'static str,
    /// The `ffmpeg -version` first line of this build, for the log and the
    /// support report.
    pub version: &'static str,
    pub ffmpeg: PinnedFile,
    pub ffprobe: PinnedFile,
    /// Libraries loaded from the bundle folder.
    pub libraries: &'static [PinnedFile],
}

impl PinnedBundle {
    /// Every pinned file, the programs first.
    pub fn files(&self) -> impl Iterator<Item = &PinnedFile> {
        [&self.ffmpeg, &self.ffprobe]
            .into_iter()
            .chain(self.libraries.iter())
    }
}

/// The bundle 1.1.1 ships for Windows.
pub const WINDOWS_X64_N8_1_3_24: PinnedBundle = PinnedBundle {
    id: "btbn-win64-lgpl-shared-n8.1.3-24-g92611900bb-20261027",
    version: "ffmpeg version n8.1.3-24-g92611900bb-20261027",
    ffmpeg: PinnedFile {
        name: "ffmpeg.exe",
        bytes: None,
        sha256: "31a1a1701b951ba3ce7311f6c668a380dca2aa3906c7cc64d46f2e616867dbde",
    },
    ffprobe: PinnedFile {
        name: "ffprobe.exe",
        bytes: None,
        sha256: "7f8adfe859d0b969aec4ea8e5b84fb5b2c38d6f1584e01f3f29939c0f4fe8269",
    },
    libraries: &[
        PinnedFile {
            name: "avcodec-62.dll",
            bytes: None,
            sha256: "d5d246343fc524906513f91e2c55db832538e169d83c42ca0583fbde957992d1",
        },
        PinnedFile {
            name: "avdevice-62.dll",
            bytes: None,
            sha256: "80921ef3230d1e03e8bd044205e032faa67e20896849fc4eab81af1f533b41bc",
        },
        PinnedFile {
            name: "avfilter-11.dll",
            bytes: None,
            sha256: "14224ea0d765e5fe329c6ea43f5a80261a7fefa59240a19faebd2e9b0e3cd67f",
        },
        PinnedFile {
            name: "avformat-62.dll",
            bytes: None,
            sha256: "96f351b5dbdb90dc1eeab14f289a4697d740e9ff61178ee18bb1cdb9b97e7dc6",
        },
        PinnedFile {
            name: "avutil-60.dll",
            bytes: None,
            sha256: "c125ce1f85860ca6610292946549749d798207bf433594f60c9b477342efb645",
        },
        PinnedFile {
            name: "swresample-6.dll",
            bytes: None,
            sha256: "e0948406079e7ba93a3a84d8f7d1d773ebac624c65155ef418ef93f66ebec5a6",
        },
        PinnedFile {
            name: "swscale-9.dll",
            bytes: None,
            sha256: "52019db4121596767e958e78ef827c5c8507577118e685bfc134d06e882f4520",
        },
    ],
};

/// The Linux build the golden files were captured with. Tests and CI only.
pub const LINUX_X64_N8_1_3_1004: PinnedBundle = PinnedBundle {
    id: "btbn-linux64-lgpl-n8.1.3-1004-g8524289d26-20261128",
    version: "ffmpeg version n8.1.3-1004-g8524289d26-20261128",
    ffmpeg: PinnedFile {
        name: "ffmpeg",
        bytes: Some(142_358_800),
        sha256: "3fe85649a83ac5e41ff028f71a11321dec9293948c84c84d4af41a58b3630e3c",
    },
    ffprobe: PinnedFile {
        name: "ffprobe",
        bytes: Some(142_133_456),
        sha256: "0a2f04fa3757a70f6c1b2dae435f979d0222ef27005252bbc0c24c9708104c58",
    },
    libraries: &[],
};

/// The bundle this build of Sermon Studio accepts, if any.
pub const fn bundled() -> Option<&'static PinnedBundle> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Some(&WINDOWS_X64_N8_1_3_24)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(&LINUX_X64_N8_1_3_1004)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_hex64(s: &str) -> bool {
        s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }

    #[test]
    fn every_pin_is_a_lower_case_sha256() {
        for bundle in [&WINDOWS_X64_N8_1_3_24, &LINUX_X64_N8_1_3_1004] {
            for file in bundle.files() {
                assert!(is_hex64(file.sha256), "{} in {}", file.name, bundle.id);
            }
        }
    }

    /// The Windows pins are the approval record's, file for file.
    #[test]
    fn windows_pins_match_the_approval_record() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../vendor/ffmpeg-approval.json"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let record: serde_json::Value = serde_json::from_str(&text).unwrap();
        let files = record["files"].as_object().unwrap();
        for file in WINDOWS_X64_N8_1_3_24.files() {
            assert_eq!(
                files[file.name].as_str(),
                Some(file.sha256),
                "{} differs from vendor/ffmpeg-approval.json",
                file.name
            );
        }
    }
}
