mod assembler;

use std::io::BufReader;
use std::ops::ControlFlow;

use serde_json::{Value, json};

use self::assembler::ReplyAssembler;
use super::{CANCELLED_ERROR, Provider, http, sse};
use crate::agent::conversation::{Message, Progress, Reply};
use crate::agent::tools;
use crate::config::Settings;
use crate::config::api_key::ApiKey;

#[derive(Debug)]
pub struct Client {
	http: ureq::Agent,
	base_url: String,
	model: String,
	api_key: ApiKey,
}

impl Client {
	pub fn new(settings: &Settings, api_key: ApiKey) -> Self {
		Self {
			http: http::build_http_agent(),
			base_url: settings.base_url.clone(),
			model: settings.model.clone(),
			api_key,
		}
	}

	fn redacted(&self, text: &str) -> String {
		http::redacted(text, &self.api_key)
	}
}

impl Provider for Client {
	fn fetch_reply(
		&self,
		system_prompt: &str,
		messages: &[Message],
		on_progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
	) -> Result<Reply, String> {
		let url = chat_url(&self.base_url);
		let body = request_body(&self.model, system_prompt, messages).to_string();

		log::debug!("POST {url} ({} messages, {} bytes)", messages.len(), body.len());
		log::trace!("request body: {body}");

		let response = self
			.http
			.post(&url)
			.header("Authorization", &format!("Bearer {}", self.api_key.expose()))
			.header("Content-Type", "application/json")
			.header("Accept", "text/event-stream")
			.send(body.as_str())
			.map_err(|err| http::transport_error(&err, &self.base_url, &self.api_key))?;

		let status = response.status().as_u16();
		log::debug!("response status {status}");

		if status != 200 {
			let error_body = http::read_error_body(response.into_body());

			log::trace!("error body: {error_body}");
			return Err(self.redacted(&http::status_error(
				status,
				&error_body,
				&self.base_url,
				&self.model,
			)));
		}

		let reader = BufReader::new(response.into_body().into_reader());
		let mut assembler = ReplyAssembler::default();

		for event in sse::Events::new(reader) {
			let chunk_json = event.map_err(|err| {
				format!(
					"the connection to the provider broke mid-reply: {}",
					self.redacted(&err.to_string())
				)
			})?;

			log::trace!("event: {chunk_json}");

			if chunk_json.trim() == "[DONE]" {
				break;
			}

			for progress in
				assembler.push_chunk(&chunk_json).map_err(|message| self.redacted(&message))?
			{
				if on_progress(progress).is_break() {
					return Err(CANCELLED_ERROR.to_owned());
				}
			}
		}

		let reply = assembler.into_reply();

		if reply.content.trim().is_empty() && reply.tool_calls.is_empty() {
			return Err("the provider sent an empty reply".to_owned());
		}

		Ok(reply)
	}
}

pub fn chat_url(base_url: &str) -> String {
	format!("{}/chat/completions", base_url.trim_end_matches('/'))
}

pub fn request_body(model: &str, system_prompt: &str, messages: &[Message]) -> Value {
	let mut wire_messages = vec![json!({ "role": "system", "content": system_prompt })];
	wire_messages.extend(messages.iter().map(Message::to_wire));

	json!({
		"model": model,
		"stream": true,
		"messages": wire_messages,
		"tools": tools::definitions(),
	})
}

#[cfg(test)]
mod tests;
