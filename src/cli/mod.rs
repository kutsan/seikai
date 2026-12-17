pub mod assistant;
pub mod fill;
pub mod init;

use std::ffi::OsString;
use std::fmt;

use crate::APP_NAME;
use crate::shells::Shell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
	Help,
	Version,
	Init(Shell),
	Pick,
	Widget,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UsageError(String);

impl fmt::Display for UsageError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(&self.0)
	}
}

pub fn usage() -> String {
	format!(
		"Usage:
  {APP_NAME}                        Ask for a command; Tab prints it and closes, as fzf prints a pick
  … | {APP_NAME} | …                Ask for the command to fill in; Tab asks, and y runs it on the input
  {APP_NAME} init <zsh|bash|fish>   Print the shell widget, {APP_NAME}-widget, to bind to a key
  {APP_NAME} widget                 Open the assistant for the shell widget, which runs this
  {APP_NAME} --help | --version"
	)
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, UsageError> {
	let args: Vec<String> = args
		.into_iter()
		.map(|arg| arg.into_string().map_err(|arg| unexpected_argument(&arg.to_string_lossy())))
		.collect::<Result<_, _>>()?;

	let words: Vec<&str> = args.iter().map(String::as_str).collect();

	match words.as_slice() {
		["-h" | "--help" | "help"] => Ok(Command::Help),
		["-V" | "--version"] => Ok(Command::Version),
		[] => Ok(Command::Pick),
		["widget"] => Ok(Command::Widget),
		["init", shell] => Shell::from_name(shell)
			.map(Command::Init)
			.ok_or_else(|| UsageError(format!("unknown shell `{shell}`; use zsh, bash or fish"))),
		["init"] => Err(UsageError("`init` needs a shell: zsh, bash or fish".to_owned())),
		[first, ..] => Err(unexpected_argument(first)),
	}
}

fn unexpected_argument(arg: &str) -> UsageError {
	UsageError(format!("unexpected argument `{arg}`"))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn parse_words(words: &[&str]) -> Result<Command, UsageError> {
		parse(words.iter().map(OsString::from))
	}

	#[test]
	fn parses_every_command() {
		assert_eq!(parse_words(&[]), Ok(Command::Pick));
		assert_eq!(parse_words(&["widget"]), Ok(Command::Widget));
		assert_eq!(parse_words(&["init", "zsh"]), Ok(Command::Init(Shell::Zsh)));
		assert_eq!(parse_words(&["init", "bash"]), Ok(Command::Init(Shell::Bash)));
		assert_eq!(parse_words(&["init", "fish"]), Ok(Command::Init(Shell::Fish)));
		assert_eq!(parse_words(&["--help"]), Ok(Command::Help));
		assert_eq!(parse_words(&["-V"]), Ok(Command::Version));
	}

	#[test]
	fn rejects_anything_else() {
		assert!(parse_words(&["init"]).is_err());
		assert!(parse_words(&["init", "nu"]).is_err());
		assert!(parse_words(&["inline"]).is_err());
		assert!(parse_words(&["list files"]).is_err());
		assert!(parse_words(&["widget", "--api-token", "secret"]).is_err());
	}
}
