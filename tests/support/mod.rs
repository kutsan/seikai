use std::fs;
use std::path::Path;
use std::process::{Command, Output};

pub const BIN: &str = env!("CARGO_BIN_EXE_seikai");

pub fn seikai(home: &Path) -> Command {
	let mut command = Command::new(BIN);

	command
		.env_clear()
		.env("PATH", std::env::var_os("PATH").unwrap_or_default())
		.env("HOME", home)
		.env("XDG_CONFIG_HOME", home.join("config"))
		.env("XDG_RUNTIME_DIR", home.join("run"));

	command
}

pub fn run(home: &Path, args: &[&str]) -> Output {
	seikai(home).args(args).output().unwrap()
}

pub fn stdout(output: &Output) -> String {
	String::from_utf8(output.stdout.clone()).unwrap()
}

pub fn stderr(output: &Output) -> String {
	String::from_utf8(output.stderr.clone()).unwrap()
}

pub fn home() -> tempfile::TempDir {
	let home = tempfile::tempdir().unwrap();

	fs::create_dir(home.path().join("run")).unwrap();
	home
}
