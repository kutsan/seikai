use std::ffi::OsStr;
use std::io::{self, Write as _};
use std::process::{Command, ExitStatus, Stdio};

pub fn run_in_pipeline(
	shell: &OsStr,
	command: &str,
	piped_input: Option<&[u8]>,
) -> io::Result<ExitStatus> {
	let mut shell_command = Command::new(shell);
	shell_command.arg("-c").arg(command);

	let Some(input) = piped_input else { return shell_command.status() };

	let mut child = shell_command.stdin(Stdio::piped()).spawn()?;
	let written = child.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(input));
	let status = child.wait()?;

	match written {
		Err(err) if err.kind() != io::ErrorKind::BrokenPipe => Err(err),
		_ => Ok(status),
	}
}

#[cfg(test)]
mod tests {
	use std::ffi::OsStr;
	use std::fs;

	use super::*;

	#[test]
	fn the_command_reads_the_input_and_its_status_comes_back() {
		let dir = tempfile::tempdir().unwrap();
		let written = dir.path().join("written");
		let command = format!("tr a-z A-Z > '{}'; exit 3", written.display());

		let status = run_in_pipeline(OsStr::new("sh"), &command, Some(b"apple\n")).unwrap();

		assert_eq!(status.code(), Some(3));
		assert_eq!(fs::read_to_string(written).unwrap(), "APPLE\n");
	}

	#[test]
	fn a_command_may_stop_reading_early() {
		let input = vec![b'x'; 4 * 1024 * 1024];
		let status =
			run_in_pipeline(OsStr::new("sh"), "head -c 1 > /dev/null", Some(&input)).unwrap();

		assert!(status.success());
	}

	#[test]
	fn at_the_start_of_a_pipeline_the_command_runs_without_input() {
		let status = run_in_pipeline(OsStr::new("sh"), "exit 4", None).unwrap();

		assert_eq!(status.code(), Some(4));
	}
}
