//! Round trips between time formatting and parsing, and agreement between
//! the millisecond formatters and the 1.1.1 float formatters.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use proptest::prelude::*;
use ss_core::time::{self, Millis, legacy};

/// Up to about 31 years: far past any recording, well inside exact floats.
const MAX_MS: i64 = 1_000_000_000_000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn time_input_reads_back(ms in 0..MAX_MS) {
        let shown = Millis::from_millis(ms).time_input();
        prop_assert_eq!(time::parse_time(&shown), Ok(Millis::from_millis(ms)));
    }

    #[test]
    fn srt_text_reads_back_as_a_time(ms in 0..MAX_MS) {
        // The cue table shows SRT times with a dot and reads them back.
        let shown = Millis::from_millis(ms).srt_timestamp().replace(',', ".");
        prop_assert_eq!(time::parse_time(&shown), Ok(Millis::from_millis(ms)));
    }

    #[test]
    fn timestamp_reads_back_as_whole_seconds(ms in 0..MAX_MS) {
        let shown = Millis::from_millis(ms).timestamp();
        let secs = u64::try_from(ms / 1000).unwrap();
        prop_assert_eq!(time::to_seconds(&shown), Ok(secs));
    }

    #[test]
    fn typed_seconds_round_trip(h in 0u64..1000, m in 0u64..60, s in 0u64..60) {
        let text = format!("{h}:{m:02}:{s:02}");
        let secs = h * 3600 + m * 60 + s;
        prop_assert_eq!(time::to_seconds(&text), Ok(secs));
        prop_assert_eq!(time::parse_time(&text), Ok(Millis::from_secs(secs)));
        prop_assert_eq!(Millis::from_secs(secs).timestamp(), format!("{h:02}:{m:02}:{s:02}"));
    }

    #[test]
    fn millis_formatters_agree_with_legacy(ms in 0..MAX_MS) {
        let value = Millis::from_millis(ms);
        #[allow(clippy::cast_precision_loss)]
        let secs = ms as f64 / 1000.0;
        prop_assert_eq!(value.timestamp(), legacy::timestamp(secs).unwrap());
        prop_assert_eq!(value.srt_timestamp(), legacy::srt_timestamp(secs).unwrap());
        prop_assert_eq!(value.human_duration(), legacy::human_duration(Some(secs)).unwrap());
        prop_assert_eq!(value.clock(), legacy::clock(secs).unwrap());
        prop_assert_eq!(Millis::from_secs_f64(secs), Ok(value));
    }

    #[test]
    fn negative_times_show_as_zero(ms in i64::MIN..0) {
        let value = Millis::from_millis(ms);
        prop_assert_eq!(value.timestamp(), "00:00:00");
        prop_assert_eq!(value.srt_timestamp(), "00:00:00,000");
        prop_assert_eq!(value.clock(), "0:00");
        prop_assert_eq!(value.human_duration(), "0 sec");
    }

    #[test]
    fn float_seconds_round_half_to_even(secs in 0.0f64..1e9) {
        let ms = Millis::from_secs_f64(secs).unwrap();
        // The same rule as 1.1.1 srt_timestamp.
        prop_assert_eq!(ms.srt_timestamp(), legacy::srt_timestamp(secs).unwrap());
    }

    #[test]
    fn any_text_is_handled_without_panicking(text in "\\PC{0,24}") {
        let _ = time::to_seconds(&text);
        let _ = time::parse_time(&text);
    }

    #[test]
    fn time_like_text_is_handled_without_panicking(text in "[0-9:._+\\- ]{0,16}") {
        if let Ok(secs) = time::parse_time_secs(&text) {
            prop_assert!(secs >= 0.0);
        }
    }
}
