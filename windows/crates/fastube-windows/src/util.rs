//! Small shared helpers (ported from TubeFast's util module).

/// "3:45" / "1:02:30" from milliseconds.
pub fn format_duration_ms(ms: u32) -> String {
    let total_secs = u64::from(ms / 1000);
    format_secs(total_secs)
}

/// The same, from whole seconds (the engine reports seconds).
pub fn format_duration_secs(secs: u64) -> String {
    format_secs(secs)
}

fn format_secs(total_secs: u64) -> String {
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_format() {
        assert_eq!(format_duration_ms(0), "0:00");
        assert_eq!(format_duration_ms(78_000), "1:18");
        assert_eq!(format_duration_ms(228_000), "3:48");
        assert_eq!(format_duration_ms(3_725_000), "1:02:05");
        assert_eq!(format_duration_secs(228), "3:48");
    }
}
