mod http;
mod openai;
mod sse;

use std::fmt;
use std::ops::ControlFlow;

use crate::agent::conversation::{Message, Progress, Reply};
use crate::config::Settings;
use crate::config::api_key::ApiKey;

pub const CANCELLED_ERROR: &str = "cancelled";

pub trait Provider: fmt::Debug + Send + Sync {
	fn fetch_reply(
		&self,
		system_prompt: &str,
		messages: &[Message],
		on_progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
	) -> Result<Reply, String>;
}

pub fn from_settings(settings: &Settings, api_key: ApiKey) -> Box<dyn Provider> {
	Box::new(openai::Client::new(settings, api_key))
}
