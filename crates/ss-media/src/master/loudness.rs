//! Loudness measurement with FFmpeg's `loudnorm`, and the numbers written
//! into FFmpeg arguments the way 1.1.1 wrote them.

use serde::{Deserialize, Serialize};

use super::SoundError;

/// One `loudnorm` measurement (1.1.1 `core/mastering.py` `analyze`). A
/// value FFmpeg reports as not finite (silence gives `-inf`) is `None`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Loudness {
    pub integrated_lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub loudness_range_lu: Option<f64>,
    pub threshold_lufs: Option<f64>,
}

/// The measuring filter. `stats_file=-` makes `loudnorm` write its JSON to
/// standard output when it finishes, after the progress reports, so the
/// measurement needs no log parsing and FFmpeg can stay at `-loglevel error`.
/// The targets do not change the input figures, so 1.1.1's default targets
/// are kept.
pub const MEASURE_FILTER: &str = "loudnorm=print_format=json:stats_file=-";

/// The measurement in FFmpeg's output: the last JSON block holding
/// `input_i`.
///
/// # Errors
///
/// [`SoundError::NoMeasurement`] if there is none or it cannot be read.
pub fn parse_measurement(output: &str) -> Result<Loudness, SoundError> {
    let key = output
        .rfind("\"input_i\"")
        .ok_or(SoundError::NoMeasurement)?;
    let open = output[..key].rfind('{').ok_or(SoundError::NoMeasurement)?;
    let close = output[key..]
        .find('}')
        .map(|i| key + i)
        .ok_or(SoundError::NoMeasurement)?;
    let raw: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&output[open..=close]).map_err(|_| SoundError::NoMeasurement)?;
    let number = |name: &str| -> Result<Option<f64>, SoundError> {
        let value = match raw.get(name) {
            Some(serde_json::Value::String(s)) => s
                .trim()
                .parse::<f64>()
                .map_err(|_| SoundError::NoMeasurement)?,
            Some(serde_json::Value::Number(n)) => n.as_f64().ok_or(SoundError::NoMeasurement)?,
            _ => return Err(SoundError::NoMeasurement),
        };
        Ok(value.is_finite().then_some(value))
    };
    Ok(Loudness {
        integrated_lufs: number("input_i")?,
        true_peak_dbtp: number("input_tp")?,
        loudness_range_lu: number("input_lra")?,
        threshold_lufs: number("input_thresh")?,
    })
}

/// The levelling filter for a measured input: 1.1.1's two-pass `loudnorm`
/// with its loudness range of 11 and linear mode, written exactly as 1.1.1
/// wrote it (the string is recorded in the package manifest).
///
/// # Errors
///
/// [`SoundError::TooQuiet`] if any figure is missing.
pub fn normalize_filter(
    target_lufs: f64,
    peak_dbtp: f64,
    input: &Loudness,
) -> Result<String, SoundError> {
    let (Some(i), Some(tp), Some(lra), Some(thresh)) = (
        input.integrated_lufs,
        input.true_peak_dbtp,
        input.loudness_range_lu,
        input.threshold_lufs,
    ) else {
        return Err(SoundError::TooQuiet);
    };
    Ok(format!(
        "loudnorm=I={}:TP={}:LRA=11:measured_I={}:measured_TP={}:measured_LRA={}:measured_thresh={}:linear=true",
        py_float(target_lufs),
        py_float(peak_dbtp),
        py_float(i),
        py_float(tp),
        py_float(lra),
        py_float(thresh),
    ))
}

/// A float as Python's `str` writes it in the range these values take
/// (`-18.0`, `1223.6`, `0.025`): the shortest text that reads back as the
/// same number, with `.0` on whole numbers. Very small and very large values
/// are written in plain decimals instead of with an exponent, because
/// FFmpeg's time options do not read exponents.
pub fn py_float(value: f64) -> String {
    let magnitude = value.abs();
    if value != 0.0 && !(1e-4..1e16).contains(&magnitude) {
        return format!("{value:.6}");
    }
    format!("{value:?}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_are_written_as_python_writes_them() {
        assert_eq!(py_float(-18.0), "-18.0");
        assert_eq!(py_float(-22.86), "-22.86");
        assert_eq!(py_float(11.8), "11.8");
        assert_eq!(py_float(568.0), "568.0");
        assert_eq!(py_float(1791.6 - 568.0), "1223.6");
        assert_eq!(py_float(6.995438), "6.995438");
        assert_eq!(py_float(0.0), "0.0");
        assert_eq!(py_float(0.0001), "0.0001");
        assert_eq!(py_float(0.00001), "0.000010");
    }

    #[test]
    fn the_last_measurement_is_read_among_progress_lines() {
        let out = "out_time_us=1000\nprogress=continue\n{\n\t\"input_i\" : \"-1.0\"\n}\nprogress=end\n{\n\t\"input_i\" : \"-22.86\",\n\t\"input_tp\" : \"-12.04\",\n\t\"input_lra\" : \"11.80\",\n\t\"input_thresh\" : \"-33.35\",\n\t\"output_i\" : \"-20.20\",\n\t\"normalization_type\" : \"dynamic\"\n}\n";
        let l = parse_measurement(out).unwrap();
        assert_eq!(l.integrated_lufs, Some(-22.86));
        assert_eq!(l.true_peak_dbtp, Some(-12.04));
        assert_eq!(l.loudness_range_lu, Some(11.8));
        assert_eq!(l.threshold_lufs, Some(-33.35));
        assert_eq!(
            normalize_filter(-18.0, -2.0, &l).unwrap(),
            "loudnorm=I=-18.0:TP=-2.0:LRA=11:measured_I=-22.86:measured_TP=-12.04:measured_LRA=11.8:measured_thresh=-33.35:linear=true"
        );
    }

    #[test]
    fn silence_gives_no_figures_and_cannot_be_levelled() {
        let out = "{\"input_i\" : \"-inf\", \"input_tp\" : \"-inf\", \"input_lra\" : \"0.00\", \"input_thresh\" : \"-70.00\"}";
        let l = parse_measurement(out).unwrap();
        assert_eq!(l.integrated_lufs, None);
        assert_eq!(l.loudness_range_lu, Some(0.0));
        assert!(matches!(
            normalize_filter(-18.0, -2.0, &l),
            Err(SoundError::TooQuiet)
        ));
        assert!(matches!(
            parse_measurement("progress=end\n"),
            Err(SoundError::NoMeasurement)
        ));
    }
}
