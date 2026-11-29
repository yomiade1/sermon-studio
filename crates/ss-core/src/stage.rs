//! Where a project is in its work (1.1.1 `core/models.py` `JobStage`).
//! The strings are stored in manifests and the library and never change.

use std::fmt;

/// A stage string that is not one of the thirteen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("This project is at a step Sermon Studio does not know ({0}).")]
pub struct UnknownStage(pub String);

/// The stage of a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "&'static str")]
pub enum Stage {
    Queued,
    /// Making the review audio (`full_service.mp3`).
    PreparingAudio,
    /// Recognising the whole service and measuring its sound.
    AnalyzingService,
    /// Finding where the sermon starts and ends.
    ProposingCuts,
    /// Waiting for a person to check the boundaries.
    AwaitingCutApproval,
    /// Cutting the sermon audio (`sermon.mp3`).
    ExtractingSermon,
    /// Recognising the sermon.
    TranscribingSermon,
    /// Waiting for a person to check the transcript.
    AwaitingTextReview,
    /// Writing the text, subtitle and manifest files.
    Exporting,
    Completed,
    Failed,
    Paused,
    Cancelled,
}

impl Stage {
    /// Every stage, in 1.1.1's order.
    pub const ALL: [Self; 13] = [
        Self::Queued,
        Self::PreparingAudio,
        Self::AnalyzingService,
        Self::ProposingCuts,
        Self::AwaitingCutApproval,
        Self::ExtractingSermon,
        Self::TranscribingSermon,
        Self::AwaitingTextReview,
        Self::Exporting,
        Self::Completed,
        Self::Failed,
        Self::Paused,
        Self::Cancelled,
    ];

    /// The stored string, such as `awaiting_approval`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::PreparingAudio => "preparing_audio",
            Self::AnalyzingService => "analyzing_service",
            Self::ProposingCuts => "proposing_cuts",
            Self::AwaitingCutApproval => "awaiting_approval",
            Self::ExtractingSermon => "extracting_sermon",
            Self::TranscribingSermon => "transcribing_sermon",
            Self::AwaitingTextReview => "awaiting_text_review",
            Self::Exporting => "exporting",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Paused => "paused",
            Self::Cancelled => "cancelled",
        }
    }

    /// Reads a stage string.
    ///
    /// # Errors
    ///
    /// [`UnknownStage`] for any other string.
    pub fn parse(text: &str) -> Result<Self, UnknownStage> {
        Self::ALL
            .into_iter()
            .find(|stage| stage.as_str() == text)
            .ok_or_else(|| UnknownStage(text.to_owned()))
    }

    /// Reads a stage the way 1.1.1 `Job.from_dict` does: anything unknown,
    /// or a missing stage, is `queued`.
    #[must_use]
    pub fn from_legacy(text: Option<&str>) -> Self {
        text.and_then(|t| Self::parse(t).ok())
            .unwrap_or(Self::Queued)
    }

    /// Whether a person needs to act before work goes on.
    #[must_use]
    pub const fn awaits_a_person(self) -> bool {
        matches!(self, Self::AwaitingCutApproval | Self::AwaitingTextReview)
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Stage {
    type Err = UnknownStage;
    fn from_str(s: &str) -> Result<Self, UnknownStage> {
        Self::parse(s)
    }
}

impl TryFrom<String> for Stage {
    type Error = UnknownStage;
    fn try_from(value: String) -> Result<Self, UnknownStage> {
        Self::parse(&value)
    }
}

impl From<Stage> for &'static str {
    fn from(value: Stage) -> &'static str {
        value.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_match_1_1_1() {
        // docs/reference/COMPATIBILITY.md, core/models.py:29-42.
        let strings: Vec<_> = Stage::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(
            strings,
            [
                "queued",
                "preparing_audio",
                "analyzing_service",
                "proposing_cuts",
                "awaiting_approval",
                "extracting_sermon",
                "transcribing_sermon",
                "awaiting_text_review",
                "exporting",
                "completed",
                "failed",
                "paused",
                "cancelled",
            ]
        );
        for stage in Stage::ALL {
            assert_eq!(Stage::parse(stage.as_str()), Ok(stage));
            let text = serde_json::to_string(&stage).unwrap();
            assert_eq!(serde_json::from_str::<Stage>(&text).unwrap(), stage);
        }
    }

    #[test]
    fn unknown_stages() {
        assert!(Stage::parse("Queued").is_err());
        assert!(serde_json::from_str::<Stage>("\"done\"").is_err());
        assert_eq!(Stage::from_legacy(Some("done")), Stage::Queued);
        assert_eq!(Stage::from_legacy(None), Stage::Queued);
        assert_eq!(Stage::from_legacy(Some("paused")), Stage::Paused);
    }
}
