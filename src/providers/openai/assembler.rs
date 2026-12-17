use serde_json::{Map, Value};

use crate::agent::conversation::{Progress, Reply, ToolCall};
use crate::providers::http::error_message;

#[derive(Debug, Default)]
pub struct ReplyAssembler {
	content: String,
	partial_calls: Vec<PartialCall>,
}

#[derive(Debug, Default)]
struct PartialCall {
	index: Option<u64>,
	id: String,
	name: String,
	arguments: String,
	extra: Map<String, Value>,
}

const STANDARD_CALL_KEYS: &[&str] = &["index", "id", "type", "function"];

impl ReplyAssembler {
	pub fn push_chunk(&mut self, chunk_json: &str) -> Result<Vec<Progress>, String> {
		let chunk: Value = serde_json::from_str(chunk_json)
			.map_err(|err| format!("the provider sent a response that isn't valid JSON ({err})"))?;

		if let Some(error) = chunk.get("error") {
			return Err(error_message(error));
		}

		let mut progress_updates = Vec::new();
		let choices = chunk.get("choices").and_then(Value::as_array).map(Vec::as_slice);

		for delta in choices.unwrap_or_default().iter().filter_map(|choice| choice.get("delta")) {
			if let Some(text) =
				delta.get("content").and_then(Value::as_str).filter(|t| !t.is_empty())
			{
				self.content.push_str(text);
				progress_updates.push(Progress::Text(text.to_owned()));
			}

			let has_reasoning = ["reasoning_content", "reasoning", "thinking"].iter().any(|key| {
				delta.get(key).and_then(Value::as_str).is_some_and(|text| !text.is_empty())
			});

			if has_reasoning {
				progress_updates.push(Progress::Thinking);
			}

			for call in delta.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
				self.merge_call_fragment(call);
			}
		}

		Ok(progress_updates)
	}

	fn merge_call_fragment(&mut self, call: &Value) {
		let index = call.get("index").and_then(Value::as_u64);
		let id = call.get("id").and_then(Value::as_str).filter(|id| !id.is_empty());

		let continues_call = |last: &PartialCall| match index {
			Some(index) => last.index == Some(index),
			None => last.index.is_none() && id.is_none_or(|id| id == last.id),
		};

		let position = self.partial_calls.iter().rposition(continues_call).unwrap_or_else(|| {
			self.partial_calls.push(PartialCall { index, ..PartialCall::default() });
			self.partial_calls.len() - 1
		});

		let Some(partial) = self.partial_calls.get_mut(position) else { return };

		if let Some(id) = id
			&& partial.id.is_empty()
		{
			id.clone_into(&mut partial.id);
		}

		if let Some(function) = call.get("function") {
			if let Some(name) = function.get("name").and_then(Value::as_str)
				&& partial.name.is_empty()
			{
				name.clone_into(&mut partial.name);
			}
			match function.get("arguments") {
				Some(Value::String(fragment)) => partial.arguments.push_str(fragment),
				Some(object @ Value::Object(_)) => partial.arguments = object.to_string(),
				_ => {}
			}
		}

		if let Some(fields) = call.as_object() {
			for (key, value) in fields {
				if !STANDARD_CALL_KEYS.contains(&key.as_str()) {
					partial.extra.insert(key.clone(), value.clone());
				}
			}
		}
	}

	pub fn into_reply(self) -> Reply {
		let tool_calls = self
			.partial_calls
			.into_iter()
			.filter(|call| !call.name.is_empty())
			.map(|call| ToolCall {
				id: call.id,
				name: call.name,
				arguments: call.arguments,
				extra: call.extra,
			})
			.collect();
		Reply { content: self.content, tool_calls }
	}
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	fn assemble(chunks: &[Value]) -> (Vec<Progress>, Reply) {
		let mut assembler = ReplyAssembler::default();
		let mut progress = Vec::new();

		for chunk in chunks {
			progress.extend(assembler.push_chunk(&chunk.to_string()).unwrap());
		}

		(progress, assembler.into_reply())
	}

	fn delta(delta: &Value) -> Value {
		json!({ "choices": [{ "index": 0, "delta": delta }] })
	}

	#[test]
	fn text_streams_through() {
		let (progress, reply) = assemble(&[
			delta(&json!({ "role": "assistant", "content": "Hel" })),
			delta(&json!({ "content": "lo" })),
			json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] }),
		]);

		assert_eq!(progress, [Progress::Text("Hel".into()), Progress::Text("lo".into())]);
		assert_eq!(reply, Reply { content: "Hello".into(), tool_calls: vec![] });
	}

	#[test]
	fn tool_call_fragments_join_by_index() {
		let (_, reply) = assemble(&[
			delta(&json!({ "tool_calls": [{ "index": 0, "id": "a", "type": "function",
				"function": { "name": "suggest_command", "arguments": "{\"comm" } }] })),
			delta(&json!({ "tool_calls": [{ "index": 1, "id": "b", "type": "function",
				"function": { "name": "look_around", "arguments": "{}" } }] })),
			delta(
				&json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "and\":\"ls\"}" } }] }),
			),
		]);

		let names: Vec<_> = reply.tool_calls.iter().map(|c| c.name.as_str()).collect();

		assert_eq!(names, ["suggest_command", "look_around"]);
		assert_eq!(reply.tool_calls.first().unwrap().arguments, r#"{"command":"ls"}"#);
	}

	#[test]
	fn calls_without_an_index_join_by_id() {
		let (_, reply) = assemble(&[
			delta(
				&json!({ "tool_calls": [{ "id": "a", "function": { "name": "x", "arguments": "{" } }] }),
			),
			delta(&json!({ "tool_calls": [{ "function": { "arguments": "\"k\":" } }] })),
			delta(&json!({ "tool_calls": [{ "id": "", "function": { "arguments": "1}" } }] })),
			delta(
				&json!({ "tool_calls": [{ "id": "b", "function": { "name": "y", "arguments": "{}" } }] }),
			),
		]);

		let first = reply.tool_calls.first().unwrap();

		assert_eq!(reply.tool_calls.len(), 2);
		assert_eq!((first.id.as_str(), first.arguments.as_str()), ("a", r#"{"k":1}"#));
	}

	#[test]
	fn repeated_names_and_object_arguments_are_tolerated() {
		let (_, reply) = assemble(&[
			delta(
				&json!({ "tool_calls": [{ "index": 0, "function": { "name": "x", "arguments": "" } }] }),
			),
			delta(
				&json!({ "tool_calls": [{ "index": 0, "function": { "name": "x", "arguments": { "command": "ls" } } }] }),
			),
		]);

		let call = reply.tool_calls.first().unwrap();

		assert_eq!(call.name, "x");
		assert_eq!(call.arguments, r#"{"command":"ls"}"#);
	}

	#[test]
	fn provider_extras_are_kept() {
		let (_, reply) = assemble(&[delta(&json!({ "tool_calls": [{
			"index": 0, "id": "a", "type": "function",
			"function": { "name": "x", "arguments": "{}" },
			"extra_content": { "google": { "thought_signature": "sig" } }
		}] }))]);

		let call = reply.tool_calls.first().unwrap();

		assert_eq!(
			call.extra.get("extra_content"),
			Some(&json!({ "google": { "thought_signature": "sig" } }))
		);

		assert!(!call.extra.contains_key("index"));
	}

	#[test]
	fn reasoning_shows_as_thinking_and_isnt_kept() {
		let (progress, reply) = assemble(&[
			delta(&json!({ "reasoning_content": "Let me think" })),
			delta(&json!({ "reasoning": "more" })),
			delta(&json!({ "content": "Done" })),
		]);

		assert_eq!(
			progress,
			[Progress::Thinking, Progress::Thinking, Progress::Text("Done".into())]
		);

		assert_eq!(reply.content, "Done");
	}

	#[test]
	fn usage_only_chunks_are_ignored() {
		let (progress, reply) =
			assemble(&[json!({ "choices": [], "usage": { "total_tokens": 3 } })]);

		assert_eq!(progress, []);
		assert_eq!(reply, Reply::default());
	}

	#[test]
	fn an_error_chunk_is_reported() {
		let mut assembler = ReplyAssembler::default();

		let error = assembler
			.push_chunk(r#"{"error":{"message":"Model overloaded","code":529}}"#)
			.unwrap_err();

		assert_eq!(error, "Model overloaded");
		assert!(assembler.push_chunk("not json").is_err());
	}
}
