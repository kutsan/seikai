use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const CONTEXT_BUDGET_BYTES: usize = 200_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Message {
	User {
		content: String,
	},
	Assistant {
		content: String,
		#[serde(default, skip_serializing_if = "Vec::is_empty")]
		tool_calls: Vec<ToolCall>,
	},
	Tool {
		tool_call_id: String,
		content: String,
	},
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
	pub id: String,
	pub name: String,
	pub arguments: String,
	#[serde(default, skip_serializing_if = "Map::is_empty")]
	pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reply {
	pub content: String,
	pub tool_calls: Vec<ToolCall>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
	Text(String),
	Thinking,
}

impl Message {
	pub fn to_wire(&self) -> Value {
		match self {
			Self::User { content } => json!({ "role": "user", "content": content }),
			Self::Assistant { content, tool_calls } if tool_calls.is_empty() => {
				json!({ "role": "assistant", "content": content })
			}
			Self::Assistant { content, tool_calls } => {
				let calls: Vec<Value> = tool_calls.iter().map(ToolCall::to_wire).collect();
				let mut message = Map::new();

				message.insert("role".to_owned(), json!("assistant"));

				if !content.is_empty() {
					message.insert("content".to_owned(), json!(content));
				}

				message.insert("tool_calls".to_owned(), Value::Array(calls));
				Value::Object(message)
			}
			Self::Tool { tool_call_id, content } => {
				json!({ "role": "tool", "tool_call_id": tool_call_id, "content": content })
			}
		}
	}

	fn byte_len(&self) -> usize {
		match self {
			Self::User { content } | Self::Tool { content, .. } => content.len(),
			Self::Assistant { content, tool_calls } => {
				content.len()
					+ tool_calls
						.iter()
						.map(|call| call.name.len() + call.arguments.len())
						.sum::<usize>()
			}
		}
	}
}

impl ToolCall {
	fn to_wire(&self) -> Value {
		let mut call = self.extra.clone();

		call.insert("id".to_owned(), json!(self.id));
		call.insert("type".to_owned(), json!("function"));

		call.insert(
			"function".to_owned(),
			json!({ "name": self.name, "arguments": self.arguments }),
		);

		Value::Object(call)
	}
}

pub fn recent_turns(messages: &[Message], budget_bytes: usize) -> &[Message] {
	let mut total_bytes = 0;
	let mut start = messages.len();

	for (index, message) in messages.iter().enumerate().rev() {
		total_bytes += message.byte_len();
		if matches!(message, Message::User { .. }) {
			if total_bytes > budget_bytes && start < messages.len() {
				break;
			}
			start = index;
		}
	}

	messages.get(start..).unwrap_or_default()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn user(text: &str) -> Message {
		Message::User { content: text.to_owned() }
	}

	fn assistant(text: &str) -> Message {
		Message::Assistant { content: text.to_owned(), tool_calls: Vec::new() }
	}

	fn call(id: &str) -> ToolCall {
		ToolCall {
			id: id.to_owned(),
			name: "look_around".to_owned(),
			arguments: r#"{"command":"ls"}"#.to_owned(),
			extra: Map::new(),
		}
	}

	#[test]
	fn user_and_assistant_messages_translate_directly() {
		assert_eq!(user("hi").to_wire(), json!({ "role": "user", "content": "hi" }));
		assert_eq!(assistant("yo").to_wire(), json!({ "role": "assistant", "content": "yo" }));
	}

	#[test]
	fn tool_calls_translate_with_their_results() {
		let message = Message::Assistant { content: String::new(), tool_calls: vec![call("c1")] };

		assert_eq!(
			message.to_wire(),
			json!({
				"role": "assistant",
				"tool_calls": [{
					"id": "c1",
					"type": "function",
					"function": { "name": "look_around", "arguments": "{\"command\":\"ls\"}" }
				}]
			})
		);

		let tool_result =
			Message::Tool { tool_call_id: "c1".to_owned(), content: "a b".to_owned() };

		assert_eq!(
			tool_result.to_wire(),
			json!({ "role": "tool", "tool_call_id": "c1", "content": "a b" })
		);
	}

	#[test]
	fn provider_extras_go_back_verbatim() {
		let mut with_signature = call("c1");

		with_signature.extra.insert(
			"extra_content".to_owned(),
			json!({ "google": { "thought_signature": "sig" } }),
		);

		let message = Message::Assistant {
			content: "Checking.".to_owned(),
			tool_calls: vec![with_signature],
		};

		let wire = message.to_wire();

		assert_eq!(wire["content"], "Checking.");
		assert_eq!(wire["tool_calls"][0]["extra_content"]["google"]["thought_signature"], "sig");
	}

	#[test]
	fn messages_survive_a_round_trip_through_json() {
		let mut with_extra = call("c1");
		with_extra.extra.insert("x".to_owned(), json!(1));

		let messages = vec![
			user("q"),
			Message::Assistant { content: String::new(), tool_calls: vec![with_extra] },
			Message::Tool { tool_call_id: "c1".to_owned(), content: "out".to_owned() },
			assistant("a"),
		];

		let text = serde_json::to_string(&messages).unwrap();
		assert_eq!(serde_json::from_str::<Vec<Message>>(&text).unwrap(), messages);
	}

	#[test]
	fn a_short_conversation_is_sent_whole() {
		let messages = vec![user("a"), assistant("b"), user("c")];
		assert_eq!(recent_turns(&messages, 100), messages.as_slice());
	}

	#[test]
	fn the_oldest_turns_are_dropped_first() {
		let messages = vec![
			user(&"1".repeat(40)),
			assistant(&"1".repeat(40)),
			user(&"2".repeat(40)),
			assistant(&"2".repeat(40)),
			user("3"),
		];

		let kept = recent_turns(&messages, 100);

		assert_eq!(kept.first(), Some(&user(&"2".repeat(40))));
		assert_eq!(kept.len(), 3);
	}

	#[test]
	fn a_turn_keeps_its_tool_calls_and_results_together() {
		let messages = vec![
			user(&"x".repeat(50)),
			Message::Assistant { content: String::new(), tool_calls: vec![call("c1")] },
			Message::Tool { tool_call_id: "c1".to_owned(), content: "y".repeat(50) },
			assistant("done"),
			user("next"),
		];

		let kept = recent_turns(&messages, 60);
		assert_eq!(kept, &messages[4..]);
	}

	#[test]
	fn the_last_turn_is_kept_even_when_too_long() {
		let messages = vec![user("old"), assistant("old"), user(&"x".repeat(500))];
		assert_eq!(recent_turns(&messages, 10), &messages[2..]);
	}
}
