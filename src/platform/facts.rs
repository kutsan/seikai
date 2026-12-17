use std::ffi::OsStr;
use std::path::Path;

use jiff::civil::Date;

use crate::agent::prompt::Facts;

pub fn detect_facts(user_shell: &OsStr, today: Date) -> Facts {
	let os = os_name(std::env::consts::OS);
	let distro = if os == "Linux" { find_linux_distribution() } else { None };
	let shell = program_name(user_shell).unwrap_or_else(|| "sh".to_owned());

	Facts { os, distro, shell, date: today.to_string() }
}

fn program_name(program: &OsStr) -> Option<String> {
	let name = Path::new(program).file_name()?.to_str()?;
	let name = name.trim_start_matches('-');

	(!name.is_empty()).then(|| name.to_owned())
}

fn os_name(os_id: &str) -> String {
	match os_id {
		"macos" => "macOS".to_owned(),
		"linux" => "Linux".to_owned(),
		"freebsd" => "FreeBSD".to_owned(),
		"openbsd" => "OpenBSD".to_owned(),
		"netbsd" => "NetBSD".to_owned(),
		other => other.to_owned(),
	}
}

fn find_linux_distribution() -> Option<String> {
	["/etc/os-release", "/usr/lib/os-release"]
		.iter()
		.find_map(|path| std::fs::read_to_string(path).ok())
		.and_then(|text| find_pretty_name(&text))
}

fn find_pretty_name(os_release: &str) -> Option<String> {
	os_release.lines().find_map(|line| {
		let name = line.strip_prefix("PRETTY_NAME=")?.trim();
		let name = name.trim_matches(|c| c == '"' || c == '\'');

		(!name.is_empty()).then(|| name.to_owned())
	})
}

#[cfg(test)]
mod tests {
	use jiff::civil::date;

	use super::*;

	const TODAY: Date = date(2026, 3, 9);

	#[test]
	fn the_date_is_written_year_first() {
		assert_eq!(detect_facts(OsStr::new("sh"), TODAY).date, "2026-03-09");
	}

	#[test]
	fn reads_the_distribution_name() {
		let text = "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\nID=ubuntu\n";

		assert_eq!(find_pretty_name(text).as_deref(), Some("Ubuntu 24.04.1 LTS"));
		assert_eq!(find_pretty_name("PRETTY_NAME=NixOS\n").as_deref(), Some("NixOS"));
		assert_eq!(find_pretty_name("ID=x\n"), None);
	}

	#[test]
	fn the_shell_is_named_by_its_program() {
		let shell_name = |program: &str| detect_facts(OsStr::new(program), TODAY).shell;

		assert_eq!(shell_name("fish"), "fish");
		assert_eq!(shell_name("/usr/bin/zsh"), "zsh");
		assert_eq!(shell_name("-bash"), "bash");
		assert_eq!(shell_name("-"), "sh");
	}

	#[test]
	fn names_operating_systems() {
		assert_eq!(os_name("macos"), "macOS");
		assert_eq!(os_name("linux"), "Linux");
	}
}
