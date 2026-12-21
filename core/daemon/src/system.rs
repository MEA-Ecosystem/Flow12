//! Membaca kondisi sistem untuk TriggerSystemEvent (baterai).

use std::process::{Command, Stdio};

/// (persen, sedang_dicas_atau_tersambung_listrik). `None` kalau perangkat
/// tidak punya baterai atau pembacaannya gagal.
pub fn battery() -> Option<(u8, bool)> {
    if cfg!(windows) {
        battery_windows()
    } else if cfg!(target_os = "macos") {
        battery_macos()
    } else {
        battery_linux()
    }
}

fn battery_linux() -> Option<(u8, bool)> {
    for entry in std::fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let dir = entry.path();
        let kind = std::fs::read_to_string(dir.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        let percent: u8 = std::fs::read_to_string(dir.join("capacity")).ok()?.trim().parse().ok()?;
        let status = std::fs::read_to_string(dir.join("status")).unwrap_or_default();
        return Some((percent.min(100), status.trim() != "Discharging"));
    }
    None
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let output = command.output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn battery_macos() -> Option<(u8, bool)> {
    parse_pmset(&run("pmset", &["-g", "batt"])?)
}

fn battery_windows() -> Option<(u8, bool)> {
    let script = "$b = Get-CimInstance Win32_Battery | Select-Object -First 1; \
                  if ($b) { \"$($b.EstimatedChargeRemaining),$($b.BatteryStatus)\" }";
    parse_windows(&run("powershell", &["-NoProfile", "-Command", script])?)
}

/// Contoh: `Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t57%; discharging; 3:10 remaining`
pub fn parse_pmset(text: &str) -> Option<(u8, bool)> {
    let percent_at = text.find('%')?;
    let digits: String = text[..percent_at].chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    let percent: u8 = digits.parse::<u8>().ok()?.min(100);
    let discharging = text.contains("discharging") || text.contains("'Battery Power'");
    Some((percent, !discharging))
}

/// Format `persen,status`; status 1 (discharging), 4 (low), 5 (critical)
/// berarti memakai baterai, yang lain berarti tersambung listrik.
pub fn parse_windows(text: &str) -> Option<(u8, bool)> {
    let (percent, status) = text.trim().split_once(',')?;
    let percent: u8 = percent.trim().parse::<u8>().ok()?.min(100);
    let status: u8 = status.trim().parse().ok()?;
    Some((percent, !matches!(status, 1 | 4 | 5)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pmset_dibaca() {
        let batt = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t57%; discharging; 3:10 remaining";
        assert_eq!(parse_pmset(batt), Some((57, false)));
        let ac = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining";
        assert_eq!(parse_pmset(ac), Some((100, true)));
        assert_eq!(parse_pmset("tanpa baterai"), None);
    }

    #[test]
    fn windows_dibaca() {
        assert_eq!(parse_windows("18,1\r\n"), Some((18, false)));
        assert_eq!(parse_windows("90,2"), Some((90, true)));
        assert_eq!(parse_windows("x"), None);
    }
}
