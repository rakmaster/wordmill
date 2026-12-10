//! Construct the public issue-form link without accessing the open book.

use std::fmt::Write as _;

const FORM: &str = "https://github.com/rakmaster/wordmill/issues/new?template=bug.yml";

fn encode(value: &str) -> String {
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            result.push(char::from(byte));
        } else {
            write!(result, "%{byte:02X}").unwrap();
        }
    }
    result
}

fn os_version() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(output) = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        && output.status.success()
        && let Ok(version) = String::from_utf8(output.stdout)
        && !version.trim().is_empty()
    {
        return format!("macOS {}", version.trim());
    }
    #[cfg(target_os = "windows")]
    if let Ok(output) = std::process::Command::new("cmd").args(["/C", "ver"]).output()
        && output.status.success()
    {
        let version = String::from_utf8_lossy(&output.stdout);
        if !version.trim().is_empty() {
            return version.trim().into();
        }
    }
    #[cfg(target_os = "linux")]
    if let Ok(release) = std::fs::read_to_string("/etc/os-release")
        && let Some(name) = release.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="))
    {
        return name.trim_matches('"').into();
    }
    std::env::consts::OS.into()
}

pub(super) fn report_url() -> String {
    format!(
        "{FORM}&wordmill_version={}&os_version={}",
        encode(crate::VERSION),
        encode(&os_version())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_issue_form_query_values() {
        assert_eq!(encode("macOS 27.3 & á"), "macOS%2027.3%20%26%20%C3%A1");
    }
}
