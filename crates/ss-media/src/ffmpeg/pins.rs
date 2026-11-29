//! The FFmpeg files Sermon Studio trusts, pinned by SHA-256.
//!
//! PLAN section 5, items 2 and 3: the FFmpeg hash is a trust anchor compiled
//! into the binary. A bundle is used only if every file here is present with
//! this size and SHA-256. There is no other way in: no setting, no
//! environment variable and no search of `PATH`.
//!
//! **Windows** (the shipped app): BtbN's Windows x64 LGPL shared build
//! `n8.1.3-1004-g8524289d26-20261128`, from release
//! `autobuild-2026-11-28-13-45`: the FFmpeg 8.1 revision the golden files
//! were captured with. The hashes are the ones in `vendor/ffmpeg-approval.json`,
//! taken from the files extracted from the archive whose SHA-256 is in
//! `vendor/ffmpeg/origin.json` (`2e38ba85…dcd3`, checked against the
//! release's `checksums.sha256`). On Windows the libraries are loaded from the
//! same folder as `ffmpeg.exe`, so they are pinned too: a changed library would
//! change what runs as surely as a changed program.
//!
//! The 1.1.1 build (`n8.1.3-24-g92611900bb-20261027`, archive `092b5e24…adb5`)
//! can no longer be downloaded; the owner approved this re-pin on 2026-11-29.
//! Its record is kept in `vendor/ffmpeg/legacy-1.1.1/`.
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

/// The bundle the app ships for Windows.
pub const WINDOWS_X64_N8_1_3_1004: PinnedBundle = PinnedBundle {
    id: "btbn-win64-lgpl-shared-n8.1.3-1004-g8524289d26-20261128",
    version: "ffmpeg version n8.1.3-1004-g8524289d26-20261128",
    ffmpeg: PinnedFile {
        name: "ffmpeg.exe",
        bytes: Some(554_496),
        sha256: "9acb76326810fa754de40fe2d545a19b83e044f94b9033b6769897e656ac1a6e",
    },
    ffprobe: PinnedFile {
        name: "ffprobe.exe",
        bytes: Some(268_800),
        sha256: "de4ecc0b4976f5d0de4b51e78aed9d678e09715be088d105be70fd73ac35553c",
    },
    libraries: &[
        PinnedFile {
            name: "avcodec-62.dll",
            bytes: Some(93_880_832),
            sha256: "c265b9905d41d67337bb1048c563fe770d00a56d11b709fc45a52e4c13edb22a",
        },
        PinnedFile {
            name: "avdevice-62.dll",
            bytes: Some(4_950_016),
            sha256: "56fa1fdc48f4475992cec9ef26aad3e9758c464ac97a30f87413d697a3ee78fd",
        },
        PinnedFile {
            name: "avfilter-11.dll",
            bytes: Some(32_129_536),
            sha256: "b4bff2b39f2ecfd32c617e34503f5e670895d3a8219f44a7c455f8a6a39b3217",
        },
        PinnedFile {
            name: "avformat-62.dll",
            bytes: Some(19_947_520),
            sha256: "c3992e6db057f8c773c98c0a878ed24d1ad4ff54d46156112e371f3e537ed89a",
        },
        PinnedFile {
            name: "avutil-60.dll",
            bytes: Some(3_026_944),
            sha256: "668cc15613f9a9b75ead950205ad6d5fc5187e8a90615b74a25f5f09de71bf33",
        },
        PinnedFile {
            name: "swresample-6.dll",
            bytes: Some(749_568),
            sha256: "79b43f1f4a574ed726df5f3f0b52bfc488393896566e367ccafbd8a23e37bba3",
        },
        PinnedFile {
            name: "swscale-9.dll",
            bytes: Some(12_972_032),
            sha256: "8a2357e993302b86c6863432c474a119523a148dd677066726a34ca5e5270482",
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
        Some(&WINDOWS_X64_N8_1_3_1004)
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
        for bundle in [&WINDOWS_X64_N8_1_3_1004, &LINUX_X64_N8_1_3_1004] {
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
        for file in WINDOWS_X64_N8_1_3_1004.files() {
            assert_eq!(
                files[file.name].as_str(),
                Some(file.sha256),
                "{} differs from vendor/ffmpeg-approval.json",
                file.name
            );
        }
    }

    /// The Windows build is the one `origin.json` names, and the revision
    /// the golden files were captured with.
    #[test]
    fn windows_pins_are_the_build_origin_json_names() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../vendor/ffmpeg/origin.json"
        );
        let text = std::fs::read_to_string(path).unwrap();
        let origin: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            origin["version"].as_str(),
            Some(WINDOWS_X64_N8_1_3_1004.version)
        );
        let revision = |v: &str| v.split("-g").nth(1).map(|r| r[..10].to_owned());
        assert_eq!(
            revision(WINDOWS_X64_N8_1_3_1004.version),
            revision(LINUX_X64_N8_1_3_1004.version)
        );
    }
}
