mod agent;
mod cli;
mod config;
mod platform;
mod providers;
mod runner;
mod runtime;
mod shells;
mod store;
mod ui;

use std::fmt::Display;
use std::io::{self, IsTerminal as _, Write as _};
use std::os::unix::process::ExitStatusExt as _;
use std::process::{ExitCode, ExitStatus};

use anyhow::{Context as _, Result};

use crate::cli::Command;
use crate::cli::assistant::Opening;

const APP_NAME: &str = env!("CARGO_PKG_NAME");

const USAGE_ERROR_STATUS: u8 = 2;

const TRANSCRIPT_KEPT_STATUS: u8 = 3;

const NOTHING_PICKED_STATUS: u8 = 130;

fn main() -> ExitCode {
	let command = match cli::parse(std::env::args_os().skip(1)) {
		Ok(command) => command,
		Err(err) => {
			report_error(format_args!("{err}\n\n{}", cli::usage()));
			return ExitCode::from(USAGE_ERROR_STATUS);
		}
	};

	match run(command) {
		Ok(code) => code,
		Err(err) => {
			report_error(format_args!("{err:#}"));
			ExitCode::FAILURE
		}
	}
}

fn run(command: Command) -> Result<ExitCode> {
	match command {
		Command::Help => write_stdout(&format!("{}\n", cli::usage()))?,
		Command::Version => write_stdout(&format!("{APP_NAME} {}\n", env!("CARGO_PKG_VERSION")))?,
		Command::Init(shell) => write_stdout(&cli::init::script(shell)?)?,
		Command::Pick if !io::stdin().is_terminal() => {
			let Some(status) = cli::fill::run()? else {
				return Ok(ExitCode::from(NOTHING_PICKED_STATUS));
			};

			return Ok(exit_code(status));
		}
		Command::Pick => {
			let Some(command) = cli::assistant::run(Opening::Pick)?.command else {
				return Ok(ExitCode::from(NOTHING_PICKED_STATUS));
			};

			write_stdout(&format!("{command}\n"))?;
		}
		Command::Widget => {
			let handover = cli::assistant::run(Opening::Widget)?;

			if let Some(command) = handover.command {
				write_stdout(&format!("{command}\n"))?;
			}

			if handover.is_transcript_kept {
				return Ok(ExitCode::from(TRANSCRIPT_KEPT_STATUS));
			}
		}
	}

	Ok(ExitCode::SUCCESS)
}

fn exit_code(status: ExitStatus) -> ExitCode {
	let code = status.code().or_else(|| status.signal().map(|signal| 128 + signal));
	ExitCode::from(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

fn write_stdout(text: &str) -> Result<()> {
	let mut stdout = io::stdout().lock();
	stdout
		.write_all(text.as_bytes())
		.and_then(|()| stdout.flush())
		.context("couldn't write to standard output")
}

fn report_error(message: impl Display) {
	if writeln!(io::stderr().lock(), "{APP_NAME}: {message}").is_err() {
		log::error!("{message}");
	}
}
