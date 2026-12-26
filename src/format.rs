//! Numbers as people read them.

use crate::i18n::t;

pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Value and unit, such as `("3.0", "GB")`.
pub fn bytes(bytes: u64) -> (String, &'static str) {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    match value {
        v if v >= KB.powi(4) => (short(v / KB.powi(4)), "TB"),
        v if v >= KB.powi(3) => (short(v / KB.powi(3)), "GB"),
        v if v >= KB.powi(2) => (short(v / KB.powi(2)), "MB"),
        v if v > 0.0 => (format!("{:.0}", (v / KB).max(1.0)), "KB"),
        _ => ("0".into(), "MB"),
    }
}

pub fn bytes_text(value: u64) -> String {
    let (value, unit) = bytes(value);
    format!("{value} {unit}")
}

/// Disk makers count in thousands.
pub fn disk_size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1000.0 { format!("{} TB", short(gb / 1000.0)) } else { format!("{gb:.0} GB") }
}

/// Bytes per second as MB/s.
pub fn disk_rate(rate: f32) -> (String, &'static str) {
    (short(rate as f64 / 1048576.0), "MB/s")
}

/// Bytes per second as bits, the way connections are sold.
pub fn bit_rate(rate: f32) -> (String, &'static str) {
    let megabits = rate as f64 * 8.0 / 1e6;
    if megabits >= 1000.0 { (short(megabits / 1000.0), "Gbps") } else { (short(megabits), "Mbps") }
}

/// One decimal below 100, none above. Tiny values become a plain 0.
fn short(value: f64) -> String {
    match value {
        v if v < 0.05 => "0".into(),
        v if v < 99.95 => format!("{v:.1}"),
        v => format!("{v:.0}"),
    }
}

pub fn percent(value: f32) -> String {
    format!("{value:.0}%")
}

/// `3 d 6 h`, `6 h 12 min`, `12 min`
pub fn duration(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86400, seconds / 3600 % 24, seconds / 60 % 60);
    match () {
        _ if days > 0 => format!("{days} {} {hours} {}", t("d"), t("h")),
        _ if hours > 0 => format!("{hours} {} {minutes} {}", t("h"), t("min")),
        _ => format!("{minutes} {}", t("min")),
    }
}

/// Processor time in 100 ns units as `h:mm:ss`.
pub fn cpu_time(units: u64) -> String {
    let seconds = units / 10_000_000;
    format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(thousands(98412), "98,412");
        assert_eq!(thousands(412), "412");
        assert_eq!(bytes_text(3 << 30), "3.0 GB");
        assert_eq!(bytes_text(412 << 20), "412 MB");
        assert_eq!(disk_size(1_000_204_886_016), "1.0 TB");
        assert_eq!(bit_rate(787_500.0), ("6.3".into(), "Mbps"));
        assert_eq!(cpu_time(36_610_000_000), "1:01:01");
    }
}
