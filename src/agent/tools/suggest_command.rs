use serde_json::{Value, json};

use super::command_parameters;

pub const NAME: &str = "suggest_command";

pub fn definition() -> Value {
	json!({
		"type": "function",
		"function": {
			"name": NAME,
			"description": "Hand the user a shell command. It appears in their terminal, and they \
				can put it on their prompt to edit or run it themselves. Call this only when you \
				have a command for them; answers, explanations and questions go in plain text.",
			"parameters": command_parameters(
				"The command, kept short and easy to read.",
				"One short sentence on what the command does.",
			),
		}
	})
}
