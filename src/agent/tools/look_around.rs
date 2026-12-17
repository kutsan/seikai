use serde_json::{Value, json};

use super::{command_parameters, suggest_command};
use crate::agent::outcome::COMMAND_TIMEOUT;

pub const NAME: &str = "look_around";

pub fn definition() -> Value {
	json!({
		"type": "function",
		"function": {
			"name": NAME,
			"description": format!(
				"Run a command that only reads, changing nothing, on the user's machine, and get \
				back its output. The user sees the command and your reason, and must approve it \
				first; they may decline. Use it when your answer needs facts from their machine, \
				such as the files in the current folder or the state of a git repository. A \
				command that would change something is suggested with {} instead, and so is one \
				the user could just as well run themselves. It runs in their shell, in the \
				current folder, with no input, and is stopped after {} seconds.",
				suggest_command::NAME,
				COMMAND_TIMEOUT.as_secs()
			),
			"parameters": command_parameters(
				"The read-only command to run, kept short and easy to read.",
				"One short sentence telling the user why you want to run it.",
			),
		}
	})
}
