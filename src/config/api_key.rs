use std::fmt;
use std::fs::File;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow, bail};

const TIMEOUT: Duration = Duration::from_secs(30);

const MAX_OUTPUT_BYTES: u64 = 64 * 1024;

const POLL_INTERVAL: Duration = Duration::from_millis(10);

const READ_CHUNK_BYTES: usize = 4096;

#[derive(Clone)]
pub struct ApiKey(String);

impl ApiKey {
	pub fn expose(&self) -> &str {
		&self.0
	}

	#[cfg(test)]
	pub fn for_tests(key: &str) -> Self {
		Self(key.to_owned())
	}
}

impl fmt::Debug for ApiKey {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str("ApiKey(<redacted>)")
	}
}

pub fn fetch(command: &[String], home: Option<&Path>, config_dir: &Path) -> Result<ApiKey> {
	fetch_within(command, home, config_dir, TIMEOUT)
}

fn fetch_within(
	command: &[String],
	home: Option<&Path>,
	config_dir: &Path,
	timeout: Duration,
) -> Result<ApiKey> {
	let command_line = quoted_command_line(command);
	let command_error =
		|reason: String| anyhow!("provider.api_key_command `{command_line}` {reason}");

	let expanded_words: Vec<String> =
		command.iter().map(|word| with_home_expanded(word, home)).collect();
	let (program, args) =
		expanded_words.split_first().ok_or_else(|| command_error("is empty".to_owned()))?;

	let mut child = spawn_key_command(&program_path(program, config_dir), args, config_dir)
		.map_err(|err| command_error(format!("couldn't be started: {err}")))?;

	let printed =
		read_first_line(&mut child, timeout).map_err(|reason| command_error(reason.to_string()))?;

	let printed_text = String::from_utf8(printed)
		.map_err(|_| command_error("printed something that isn't text".into()))?;

	let key = printed_text.lines().next().unwrap_or_default().trim();

	if key.is_empty() {
		return Err(command_error("printed nothing".to_owned()));
	}

	if !key.bytes().all(|b| b.is_ascii_graphic()) {
		return Err(command_error("printed a first line that can't be an API key".to_owned()));
	}

	Ok(ApiKey(key.to_owned()))
}

fn spawn_key_command(program: &Path, args: &[String], config_dir: &Path) -> std::io::Result<Child> {
	let mut command = Command::new(program);
	command.args(args).current_dir(config_dir).stdout(Stdio::piped());

	match File::options().read(true).write(true).open("/dev/tty").ok() {
		Some(tty) => command.stdin(tty.try_clone()?).stderr(tty),
		None => command.stdin(Stdio::null()).stderr(Stdio::null()),
	};

	command.spawn()
}

fn read_first_line(child: &mut Child, timeout: Duration) -> Result<Vec<u8>> {
	let deadline = Instant::now() + timeout;
	let stdout = child.stdout.take().context("its output wasn't captured")?;
	let (chunk_sender, output_chunks) = mpsc::channel::<Vec<u8>>();

	std::thread::spawn(move || {
		let mut stdout = stdout.take(MAX_OUTPUT_BYTES);
		let mut buffer = [0_u8; READ_CHUNK_BYTES];

		while let Ok(read_len @ 1..) = stdout.read(&mut buffer) {
			if chunk_sender.send(buffer.get(..read_len).unwrap_or_default().to_vec()).is_err() {
				break;
			}
		}
	});

	let mut printed = Vec::new();
	let mut is_output_closed = false;

	loop {
		if is_output_closed {
			std::thread::sleep(POLL_INTERVAL);
		} else {
			match output_chunks.recv_timeout(POLL_INTERVAL) {
				Ok(chunk) => printed.extend_from_slice(&chunk),
				Err(mpsc::RecvTimeoutError::Timeout) => {}
				Err(mpsc::RecvTimeoutError::Disconnected) => is_output_closed = true,
			}
		}

		if let Some(status) = child.try_wait()? {
			if !status.success() {
				bail!("failed ({status})");
			}
			if is_output_closed || printed.contains(&b'\n') {
				return Ok(printed);
			}
		}

		if Instant::now() >= deadline {
			let _ = child.kill();
			let _ = child.wait();

			bail!("didn't finish within {} seconds", timeout.as_secs());
		}
	}
}

fn program_path(program: &str, config_dir: &Path) -> PathBuf {
	if program.contains('/') { config_dir.join(program) } else { PathBuf::from(program) }
}

fn with_home_expanded(word: &str, home: Option<&Path>) -> String {
	let Some(home) = home else { return word.to_owned() };

	if word == "~" {
		return home.display().to_string();
	}

	match word.strip_prefix("~/") {
		Some(rest) => home.join(rest).display().to_string(),
		None => word.to_owned(),
	}
}

pub fn quoted_command_line(command: &[String]) -> String {
	command
		.iter()
		.map(|word| {
			let needs_no_quotes = !word.is_empty()
				&& word.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@~+,%".contains(c));
			if needs_no_quotes {
				word.clone()
			} else {
				format!("'{}'", word.replace('\'', r"'\''"))
			}
		})
		.collect::<Vec<_>>()
		.join(" ")
}

#[cfg(test)]
mod tests {
	use super::*;

	fn words(words: &[&str]) -> Vec<String> {
		words.iter().map(|&w| w.to_owned()).collect()
	}

	fn run(command: &[&str]) -> Result<ApiKey> {
		fetch_within(&words(command), None, Path::new("/"), Duration::from_secs(5))
	}

	fn error(command: &[&str]) -> String {
		format!("{:#}", run(command).unwrap_err())
	}

	#[test]
	fn the_first_printed_line_is_the_key() {
		assert_eq!(run(&["printf", "sk-test\n"]).unwrap().expose(), "sk-test");
		assert_eq!(run(&["printf", "  sk-test  "]).unwrap().expose(), "sk-test");

		assert_eq!(run(&["printf", "sk-test\nuser: me\n"]).unwrap().expose(), "sk-test");
	}

	#[test]
	fn reads_the_key_from_a_file() {
		let dir = tempfile::tempdir().unwrap();
		std::fs::write(dir.path().join("key"), "sk-from-file\n").unwrap();

		let key = fetch_within(
			&words(&["cat", "~/key"]),
			Some(dir.path()),
			Path::new("/"),
			Duration::from_secs(5),
		)
		.unwrap();

		assert_eq!(key.expose(), "sk-from-file");
	}

	#[test]
	fn a_relative_path_is_next_to_the_settings() {
		let config_dir = tempfile::tempdir().unwrap();
		std::fs::write(config_dir.path().join("key.txt"), "sk-next-to-settings\n").unwrap();

		let key = fetch_within(
			&words(&["cat", "key.txt"]),
			None,
			config_dir.path(),
			Duration::from_secs(5),
		)
		.unwrap();

		assert_eq!(key.expose(), "sk-next-to-settings");
	}

	#[test]
	fn a_relative_program_is_next_to_the_settings() {
		let config_dir = tempfile::tempdir().unwrap();
		std::os::unix::fs::symlink("/bin/sh", config_dir.path().join("key-shell")).unwrap();

		let key = fetch_within(
			&words(&["./key-shell", "-c", "echo sk-from-program"]),
			None,
			config_dir.path(),
			Duration::from_secs(5),
		)
		.unwrap();

		assert_eq!(key.expose(), "sk-from-program");
	}

	#[test]
	fn a_program_path_is_resolved_only_when_relative() {
		let config_dir = Path::new("/cfg");

		assert_eq!(program_path("./key.sh", config_dir), Path::new("/cfg/./key.sh"));
		assert_eq!(program_path("bin/key", config_dir), Path::new("/cfg/bin/key"));
		assert_eq!(program_path("/usr/bin/pass", config_dir), Path::new("/usr/bin/pass"));
		assert_eq!(program_path("pass", config_dir), Path::new("pass"));
	}

	#[test]
	fn runs_without_a_shell() {
		assert_eq!(run(&["echo", "$HOME;~"]).unwrap().expose(), "$HOME;~");
	}

	#[test]
	fn a_failing_command_is_named_without_its_output() {
		let message = error(&["sh", "-c", "echo sk-$0; exit 3", "secret"]);

		assert!(
			message.contains("provider.api_key_command `sh -c 'echo sk-$0; exit 3' secret`"),
			"{message}"
		);

		assert!(message.contains("failed"), "{message}");
		assert!(!message.contains("sk-secret"), "{message}");
	}

	#[test]
	fn a_missing_program_is_named() {
		let message = error(&["no-such-program-anywhere"]);
		assert!(message.contains("`no-such-program-anywhere` couldn't be started"), "{message}");
	}

	#[test]
	fn empty_output_is_an_error() {
		assert!(error(&["true"]).contains("printed nothing"));
		assert!(error(&["printf", "\n\n"]).contains("printed nothing"));
	}

	#[test]
	fn a_slow_command_times_out() {
		let message = format!(
			"{:#}",
			fetch_within(&words(&["sleep", "5"]), None, Path::new("/"), Duration::from_millis(200))
				.unwrap_err()
		);
		assert!(message.contains("didn't finish within"), "{message}");
	}

	#[test]
	fn a_helper_holding_the_output_open_doesnt_block() {
		let started = Instant::now();
		let key = run(&["sh", "-c", "echo sk-test; sleep 3 &"]).unwrap();

		assert_eq!(key.expose(), "sk-test");
		assert!(started.elapsed() < Duration::from_secs(2));
	}

	#[test]
	fn waiting_for_a_command_that_closed_its_output_takes_no_cpu() {
		let cpu_time_before = thread_cpu_time();
		let message = error(&["sh", "-c", "exec >/dev/null; sleep 1"]);
		let cpu_time_used = thread_cpu_time().saturating_sub(cpu_time_before);

		assert!(message.contains("printed nothing"), "{message}");
		assert!(cpu_time_used < Duration::from_millis(200), "{cpu_time_used:?}");
	}

	fn thread_cpu_time() -> Duration {
		let time = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
		Duration::from_secs(time.tv_sec.try_into().unwrap())
			+ Duration::from_nanos(time.tv_nsec.try_into().unwrap())
	}

	#[test]
	fn a_line_that_cant_be_a_key_is_rejected_without_showing_it() {
		let message = error(&["sh", "-c", "echo sk $0", "test"]);

		assert!(message.contains("can't be an API key"), "{message}");
		assert!(!message.contains("sk test"));
	}

	#[test]
	fn debug_never_shows_the_key() {
		let key = ApiKey("sk-secret".to_owned());
		assert_eq!(format!("{key:?}"), "ApiKey(<redacted>)");
	}

	#[test]
	fn expands_only_a_leading_tilde() {
		let home = Path::new("/home/u");

		assert_eq!(with_home_expanded("~", Some(home)), "/home/u");
		assert_eq!(with_home_expanded("~/key", Some(home)), "/home/u/key");
		assert_eq!(with_home_expanded("a~/key", Some(home)), "a~/key");
		assert_eq!(with_home_expanded("~other/key", Some(home)), "~other/key");
		assert_eq!(with_home_expanded("~/key", None), "~/key");
	}
}
