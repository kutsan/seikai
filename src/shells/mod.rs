mod bash;
mod fish;
mod zsh;

use std::ffi::OsString;
use std::path::Path;

use crate::APP_NAME;
use crate::platform::{Env, env_var_name};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
	Zsh,
	Bash,
	Fish,
}

impl Shell {
	pub fn from_name(name: &str) -> Option<Self> {
		match name {
			"zsh" => Some(Self::Zsh),
			"bash" => Some(Self::Bash),
			"fish" => Some(Self::Fish),
			_ => None,
		}
	}

	const fn template(self) -> &'static str {
		match self {
			Self::Zsh => zsh::TEMPLATE,
			Self::Bash => bash::TEMPLATE,
			Self::Fish => fish::TEMPLATE,
		}
	}

	fn session_path_expression(self, dir: &str, file_suffix: &str) -> String {
		match self {
			Self::Zsh => zsh::session_path_expression(dir, file_suffix),
			Self::Bash => bash::session_path_expression(dir, file_suffix),
			Self::Fish => fish::session_path_expression(dir, file_suffix),
		}
	}
}

pub fn filled_template(shell: Shell, conversations_dir: &Path, token: &str) -> String {
	let dir = format!("{}/", conversations_dir.display());
	let file_suffix = format!("-{token}.json");

	shell
		.template()
		.replace("@SESSION@", &shell.session_path_expression(&dir, &file_suffix))
		.replace("@VAR@_", &env_var_name(""))
		.replace("@FN@", &APP_NAME.replace('-', "_"))
		.replace("@BIN@", APP_NAME)
}

pub fn user_shell(env: Env<'_>) -> OsString {
	env(&env_var_name("SHELL"))
		.filter(|shell| !shell.is_empty())
		.or_else(|| env("SHELL").filter(|shell| !shell.is_empty()))
		.unwrap_or_else(|| OsString::from("sh"))
}

fn posix_quoted(text: &str) -> String {
	format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_shell_defines_the_widget_binds_nothing_and_names_its_conversation() {
		let definitions = [
			(Shell::Zsh, "zle -N seikai-widget"),
			(Shell::Bash, "seikai-widget() {"),
			(Shell::Fish, "function seikai-widget"),
		];
		for (shell, definition) in definitions {
			let script = filled_template(shell, Path::new("/run/user/1/seikai"), "0123abcd");

			assert!(script.contains(definition), "{shell:?}");
			assert!(script.contains("SEIKAI_SESSION="), "{shell:?}");
			assert!(script.contains("'/run/user/1/seikai/'"), "{shell:?}");
			assert!(script.contains("'-0123abcd.json'"), "{shell:?}");
			assert!(script.contains("command seikai widget"), "{shell:?}");

			let binding_lines: Vec<&str> = script
				.lines()
				.map(str::trim_start)
				.filter(|line| {
					["bindkey ", "bind '", "bind -x", "bind -M"]
						.iter()
						.any(|binding| line.starts_with(binding))
				})
				.collect();
			assert_eq!(binding_lines, [] as [&str; 0], "{shell:?}");

			for placeholder in ["@VAR@", "@FN@", "@BIN@", "@SESSION@"] {
				assert!(!script.contains(placeholder), "{shell:?}: {placeholder} unfilled");
			}
		}
	}

	#[test]
	fn each_shell_uses_its_own_process_id() {
		assert!(
			filled_template(Shell::Zsh, Path::new("/t"), "0123abcd")
				.contains("'/t/'\"$$\"'-0123abcd.json'")
		);
		assert!(
			filled_template(Shell::Fish, Path::new("/t"), "0123abcd")
				.contains("'/t/'$fish_pid'-0123abcd.json'")
		);
	}

	#[test]
	fn the_integration_names_the_shell_before_the_login_shell() {
		let env = |name: &str| match name {
			"SEIKAI_SHELL" => Some(OsString::from("fish")),
			"SHELL" => Some(OsString::from("/bin/zsh")),
			_ => None,
		};
		assert_eq!(user_shell(&env), "fish");

		let env = |name: &str| (name == "SHELL").then(|| OsString::from("/bin/zsh"));
		assert_eq!(user_shell(&env), "/bin/zsh");

		assert_eq!(user_shell(&|_| None), "sh");
	}

	#[test]
	fn paths_are_quoted_for_posix_shells() {
		assert_eq!(posix_quoted("/it's here/"), r"'/it'\''s here/'");
	}
}
