use crate::words::{self, n_of, t};

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "";
    for next in UNITS {
        value /= 1000.0;
        unit = next;
        if value < 999.95 {
            break;
        }
    }
    let decimals = usize::from(value < 99.95);
    let text = format!("{value:.decimals$} {unit}");
    // Every other language here writes a comma.
    if words::current().code == "en" {
        text
    } else {
        text.replace('.', ",")
    }
}

pub fn files(n: usize) -> String {
    n_of(n, "1 file|{n} files")
}

pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 5 => ext.to_uppercase(),
        _ => "FILE".into(),
    }
}

pub fn time_left(ends: u64, now: u64) -> String {
    const MINUTE: u64 = 60_000;
    let minutes = ends.saturating_sub(now).div_ceil(MINUTE);
    // Rounded to the nearest, so a share made for 3 days starts at 3 days.
    match minutes {
        0..=1 => t("Less than a minute left").into(),
        2..60 => n_of(minutes as usize, "1 minute left|{n} minutes left"),
        60..1410 => n_of(((minutes + 30) / 60) as usize, "1 hour left|{n} hours left"),
        _ => n_of(
            ((minutes + 720) / 1440) as usize,
            "1 day left|{n} days left",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_left_reads_naturally() {
        const HOUR: u64 = 3_600_000;
        for (left, text) in [
            (0, "Less than a minute left"),
            (90_000, "2 minutes left"),
            (HOUR, "1 hour left"),
            (23 * HOUR, "23 hours left"),
            (24 * HOUR - 1000, "1 day left"),
            (72 * HOUR - 1000, "3 days left"),
            (30 * 24 * HOUR, "30 days left"),
        ] {
            assert_eq!(time_left(1000 + left, 1000), text);
        }
        assert_eq!(time_left(0, 1000), "Less than a minute left");
    }

    #[test]
    fn sizes_read_naturally_at_the_edges() {
        for (bytes, text) in [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1.0 KB"),
            (99_940, "99.9 KB"),
            (999_949, "1000 KB"),
            (999_950, "1.0 MB"),
            (1_400_000_000, "1.4 GB"),
        ] {
            assert_eq!(size(bytes), text);
        }
        assert!(size(u64::MAX).ends_with("PB"));
    }

    #[test]
    fn extensions() {
        assert_eq!(extension("a.tar.gz"), "GZ");
        assert_eq!(extension(".bashrc"), "FILE");
        assert_eq!(extension("README"), "FILE");
    }
}
