#![expect(clippy::unwrap_used, clippy::panic, reason = "test code: a panic is a test failure")]

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use self::support::{BIN, home, run, stderr, stdout};

fn shell(name: &str) -> Command {
	let found = std::env::var_os("PATH")
		.iter()
		.flat_map(std::env::split_paths)
		.map(|dir| dir.join(name))
		.find(|path| path.is_file());

	let Some(path) = found else {
		panic!("{name} is needed for this test; run it in the development shell (`nix develop`)");
	};

	Command::new(path)
}

fn run_script(name: &str, home: &Path, script: &str) -> String {
	let output = shell(name)
		.arg("-c")
		.arg(script)
		.env("HOME", home)
		.env("XDG_RUNTIME_DIR", home.join("run"))
		.env_remove("SEIKAI_SESSION")
		.output()
		.unwrap();

	assert!(output.status.success(), "{name}: {}", stderr(&output));
	stdout(&output)
}

fn integration(name: &str) -> String {
	match name {
		"fish" => format!("'{BIN}' init fish | source"),
		_ => format!(r#"eval "$('{BIN}' init {name})""#),
	}
}

fn stand_in_program_dir(home: &Path) -> PathBuf {
	let dir = home.join("stand-in");
	let program = dir.join("seikai");

	fs::create_dir(&dir).unwrap();
	fs::write(
		&program,
		"#!/bin/sh\nprintf '%s\\n' \"$SEIKAI_SESSION\" >> \"$HOME/sessions\"\n: > \"$SEIKAI_SESSION\"\n",
	)
	.unwrap();
	fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();

	dir
}

fn put_first_on_path(name: &str, dir: &Path) -> String {
	match name {
		"fish" => format!("set PATH '{}' $PATH", dir.display()),
		_ => format!("PATH='{}':$PATH", dir.display()),
	}
}

const PRESS_TWICE: &str = "seikai-widget 2>/dev/null\nseikai-widget 2>/dev/null\ntrue";

fn sessions_named(home: &Path) -> Vec<PathBuf> {
	let named = fs::read_to_string(home.join("sessions")).unwrap_or_default();
	named.lines().map(PathBuf::from).collect()
}

#[test]
fn every_shell_accepts_its_integration() {
	let home = home();
	for (name, check) in [("zsh", "-n"), ("bash", "-n"), ("fish", "--no-execute")] {
		let script = stdout(&run(home.path(), &["init", name]));
		let file = home.path().join(format!("init.{name}"));

		fs::write(&file, script).unwrap();
		let output = shell(name).arg(check).arg(&file).output().unwrap();
		assert!(output.status.success(), "{name}: {}", stderr(&output));
	}
}

#[test]
fn loading_the_integration_only_defines_the_widget() {
	let home = home();
	let checks = [
		(
			"zsh",
			r#"before="$(bindkey '?')"
@INTEGRATION@
[[ "$(bindkey '?')" == "$before" ]] && print "? unchanged"
(( ${+SEIKAI_SESSION} )) || print "no conversation"
(( ${#zshexit_functions} == 0 )) && print "no exit hook"
(( ${+functions[seikai-widget]} )) && print "widget defined""#,
		),
		(
			"bash",
			r#"@INTEGRATION@
echo "? unchanged"
[[ -z "${SEIKAI_SESSION+set}" ]] && echo "no conversation"
[[ -z "$(trap -p EXIT)" ]] && echo "no exit hook"
declare -F seikai-widget >/dev/null && echo "widget defined""#,
		),
		(
			"fish",
			r#"@INTEGRATION@
bind '?' 2>/dev/null | string match -q '*seikai*'; or echo "? unchanged"
set -q SEIKAI_SESSION; or echo "no conversation"
functions --handlers | string match -q '*seikai*'; or echo "no exit hook"
functions -q seikai-widget; and echo "widget defined""#,
		),
	];

	for (name, check) in checks {
		let script = check.replace("@INTEGRATION@", &integration(name));

		assert_eq!(
			run_script(name, home.path(), &script),
			"? unchanged\nno conversation\nno exit hook\nwidget defined\n",
			"{name}"
		);
	}
}

#[test]
fn the_widget_names_a_conversation_that_closing_the_shell_deletes() {
	let home = home();
	let stand_in = stand_in_program_dir(home.path());
	fs::create_dir(home.path().join("run/seikai")).unwrap();

	for name in ["zsh", "bash", "fish"] {
		fs::remove_file(home.path().join("sessions")).ok();

		let script =
			format!("{}\n{}\n{PRESS_TWICE}", integration(name), put_first_on_path(name, &stand_in));
		run_script(name, home.path(), &script);

		let sessions = sessions_named(home.path());
		let Some(session) = sessions.first() else { panic!("{name} named no conversation") };

		assert_eq!(sessions.len(), 2, "{name}");
		assert_eq!(sessions.last(), Some(session), "{name}: one conversation per shell");
		assert!(session.starts_with(home.path().join("run/seikai")), "{name}: {session:?}");
		assert!(!session.exists(), "{name} left {session:?} behind");
	}
}

#[test]
fn every_shell_start_gets_a_new_conversation() {
	let home = home();
	let first = stdout(&run(home.path(), &["init", "zsh"]));
	let second = stdout(&run(home.path(), &["init", "zsh"]));

	assert_ne!(first, second);
}

const EARLIER_TRAP: &str = r#"trap "echo \"it's the earlier trap\"" EXIT"#;

#[test]
fn bash_keeps_an_exit_trap_set_before_it() {
	let home = home();
	let stand_in = stand_in_program_dir(home.path());
	fs::create_dir(home.path().join("run/seikai")).unwrap();

	let script = format!(
		"{EARLIER_TRAP}\n{}\n{}\n{PRESS_TWICE}",
		integration("bash"),
		put_first_on_path("bash", &stand_in)
	);

	let printed = run_script("bash", home.path(), &script);
	let sessions = sessions_named(home.path());

	assert_eq!(printed, "it's the earlier trap\n");
	assert!(sessions.iter().all(|session| !session.exists()), "{sessions:?}");
}
