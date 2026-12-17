#![expect(clippy::unwrap_used, reason = "test code: a panic is a test failure")]

mod support;

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Output, Stdio};
use std::thread;

use self::support::{home, run, seikai, stderr, stdout};

fn run_piped(home: &Path, input: Vec<u8>) -> Output {
	let mut child = seikai(home)
		.stdin(Stdio::piped())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
		.unwrap();
	let mut stdin = child.stdin.take().unwrap();

	let writer = thread::spawn(move || stdin.write_all(&input));
	let output = child.wait_with_output().unwrap();
	let _written = writer.join().unwrap();

	output
}

#[test]
fn version_names_the_program() {
	let output = run(Path::new("/nonexistent"), &["--version"]);

	assert!(output.status.success());
	assert_eq!(stdout(&output), format!("seikai {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn help_lists_the_commands() {
	let output = run(Path::new("/nonexistent"), &["--help"]);
	assert!(output.status.success());
	let help = stdout(&output);

	assert!(help.contains("init"), "{help}");
	assert!(help.contains("widget"), "{help}");
}

#[test]
fn an_unknown_command_is_a_usage_error() {
	let output = run(Path::new("/nonexistent"), &["chat"]);

	assert_eq!(output.status.code(), Some(2));
	assert!(stderr(&output).contains("init"), "{}", stderr(&output));
	assert_eq!(stdout(&output), "");
}

#[test]
fn missing_settings_name_the_file_to_create() {
	let home = home();
	let output = run(home.path(), &[]);

	assert_eq!(output.status.code(), Some(1));
	let message = stderr(&output);
	let expected = home.path().join("config/seikai/config.toml");

	assert!(message.contains(&expected.display().to_string()), "{message}");
	assert_eq!(stdout(&output), "");
}

#[test]
fn a_failing_key_command_is_named() {
	let home = home();
	let dir = home.path().join("config/seikai");

	fs::create_dir_all(&dir).unwrap();

	fs::write(
		dir.join("config.toml"),
		"[provider]\nbase_url = \"http://127.0.0.1:9/v1\"\napi_key_command = [\"false\"]\nmodel = \"m\"\n",
	)
	.unwrap();
	let output = run(home.path(), &["widget"]);
	assert_eq!(output.status.code(), Some(1));
	let message = stderr(&output);
	assert!(message.contains("provider.api_key_command `false` failed"), "{message}");
}

#[test]
fn piped_input_over_the_limit_is_refused_before_anything_else() {
	let output = run_piped(home().path(), vec![b'x'; 65 * 1024 * 1024]);

	assert_eq!(output.status.code(), Some(1));
	assert!(stderr(&output).contains("over 64 MB"), "{}", stderr(&output));
	assert_eq!(stdout(&output), "");
}
