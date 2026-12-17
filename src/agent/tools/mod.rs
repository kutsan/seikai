mod look_around;
mod suggest_command;

use serde::Deserialize;
use serde_json::{Value, json};

pub use self::look_around::NAME as LOOK_AROUND;
pub use self::suggest_command::NAME as SUGGEST_COMMAND;

pub fn definitions() -> Value {
	json!([suggest_command::definition(), look_around::definition()])
}

fn command_parameters(command_help: &str, description_help: &str) -> Value {
	json!({
		"type": "object",
		"properties": {
			"command": { "type": "string", "description": command_help },
			"description": { "type": "string", "description": description_help }
		},
		"required": ["command", "description"],
		"additionalProperties": false
	})
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolRequest {
	Suggest(CommandRequest),
	LookAround(CommandRequest),
	Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CommandRequest {
	pub command: String,
	pub description: Option<String>,
}

pub fn parse(name: &str, arguments: &str) -> ToolRequest {
	let tool_request: fn(CommandRequest) -> ToolRequest = match name {
		SUGGEST_COMMAND => ToolRequest::Suggest,
		LOOK_AROUND => ToolRequest::LookAround,

		other => {
			return ToolRequest::Invalid(format!(
				"There is no tool named `{other}`. The only tools are {SUGGEST_COMMAND} and \
				 {LOOK_AROUND}."
			));
		}
	};

	let arguments = if arguments.trim().is_empty() { "{}" } else { arguments };

	match serde_json::from_str::<CommandRequest>(arguments) {
		Ok(request) if request.command.trim().is_empty() => {
			ToolRequest::Invalid(format!("{name} needs a non-empty `command`."))
		}
		Ok(request) => tool_request(CommandRequest {
			command: request.command.trim().to_owned(),
			description: request
				.description
				.as_deref()
				.map(str::trim)
				.filter(|description| !description.is_empty())
				.map(str::to_owned),
		}),
		Err(err) => ToolRequest::Invalid(format!(
			"The arguments for {name} aren't valid: {err}. Call it again with a JSON object \
			 holding `command` and `description`."
		)),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn parses_both_tools() {
		let request = CommandRequest { command: "ls -la".into(), description: Some("List".into()) };

		assert_eq!(
			parse(SUGGEST_COMMAND, r#"{"command": " ls -la ", "description": "List"}"#),
			ToolRequest::Suggest(request.clone())
		);

		assert_eq!(
			parse(LOOK_AROUND, r#"{"command": "ls -la", "description": "List"}"#),
			ToolRequest::LookAround(request)
		);
	}

	#[test]
	fn a_missing_or_blank_description_is_none() {
		for arguments in [r#"{"command": "ls"}"#, r#"{"command": "ls", "description": "  "}"#] {
			let request = CommandRequest { command: "ls".into(), description: None };
			assert_eq!(parse(SUGGEST_COMMAND, arguments), ToolRequest::Suggest(request));
		}
	}

	#[test]
	fn invalid_calls_explain_themselves() {
		for (name, arguments) in [
			("web_search", r#"{"query": "x"}"#),
			(SUGGEST_COMMAND, ""),
			(SUGGEST_COMMAND, r#"{"command": "  "}"#),
			(LOOK_AROUND, "{not json"),
		] {
			assert!(
				matches!(parse(name, arguments), ToolRequest::Invalid(_)),
				"{name} {arguments}"
			);
		}
	}

	#[test]
	fn every_tool_is_well_formed() {
		let tools = definitions();

		let names: Vec<&str> = tools
			.as_array()
			.unwrap()
			.iter()
			.map(|tool| tool["function"]["name"].as_str().unwrap())
			.collect();

		assert_eq!(names, [SUGGEST_COMMAND, LOOK_AROUND]);
	}
}
