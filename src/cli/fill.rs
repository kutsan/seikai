use std::io::{self, IsTerminal as _, Read};
use std::process::ExitStatus;

use anyhow::{Context as _, Result, bail};

use super::assistant::{self, Opening};
use crate::APP_NAME;
use crate::agent::prompt::Pipeline;
use crate::platform::process_env;
use crate::{runner, shells};

const INPUT_LIMIT_BYTES: u64 = 64 * 1024 * 1024;

pub fn is_in_pipeline() -> bool {
	!io::stdin().is_terminal() || !io::stdout().is_terminal()
}

pub fn run() -> Result<Option<ExitStatus>> {
	let stdin = io::stdin();
	let piped_input = if stdin.is_terminal() { None } else { Some(read_input(stdin.lock())?) };
	let pipeline = Pipeline {
		input: piped_input.as_deref(),
		is_output_on_terminal: io::stdout().is_terminal(),
	};
	let handover = assistant::run(Opening::Fill(pipeline))?;

	let Some(command) = handover.command else { return Ok(None) };

	runner::run_in_pipeline(&shells::user_shell(&process_env), &command, piped_input.as_deref())
		.map(Some)
		.context("couldn't run the command")
}

pub fn read_input(reader: impl Read) -> Result<Vec<u8>> {
	let mut input = Vec::new();

	reader
		.take(INPUT_LIMIT_BYTES + 1)
		.read_to_end(&mut input)
		.context("couldn't read the piped input")?;

	if u64::try_from(input.len()).unwrap_or(u64::MAX) > INPUT_LIMIT_BYTES {
		bail!(
			"the piped input is over {} MB, more than {APP_NAME} keeps in memory",
			INPUT_LIMIT_BYTES / (1024 * 1024)
		);
	}

	Ok(input)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_the_input_up_to_the_limit() {
		let input = read_input(io::repeat(b'x').take(INPUT_LIMIT_BYTES)).unwrap();

		assert_eq!(input.len(), usize::try_from(INPUT_LIMIT_BYTES).unwrap());
	}

	#[test]
	fn refuses_input_over_the_limit() {
		let err = read_input(io::repeat(b'x').take(INPUT_LIMIT_BYTES + 1)).unwrap_err();

		assert!(err.to_string().contains("over 64 MB"), "{err}");
	}
}
