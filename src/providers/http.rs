use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::APP_NAME;
use crate::config::api_key::ApiKey;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

const SILENCE_TIMEOUT: Duration = Duration::from_secs(120);

const MAX_ERROR_BODY_BYTES: u64 = 64 * 1024;

const MAX_ERROR_CHARS: usize = 300;

const MIN_REDACTED_KEY_BYTES: usize = 8;

pub fn build_http_agent() -> ureq::Agent {
	let tls = ureq::tls::TlsConfig::builder()
		.root_certs(ureq::tls::RootCerts::PlatformVerifier)
		.unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
		.build();

	ureq::Agent::config_builder()
		.timeout_connect(Some(CONNECT_TIMEOUT))
		.timeout_recv_response(Some(SILENCE_TIMEOUT))
		.timeout_per_read(Some(SILENCE_TIMEOUT))
		.http_status_as_error(false)
		.user_agent(format!("{APP_NAME}/{}", env!("CARGO_PKG_VERSION")))
		.tls_config(tls)
		.build()
		.new_agent()
}

pub fn read_error_body(body: ureq::Body) -> String {
	body.into_with_config().limit(MAX_ERROR_BODY_BYTES).read_to_string().unwrap_or_default()
}

pub fn status_error(status: u16, body: &str, base_url: &str, model: &str) -> String {
	let detail = error_detail(body).map_or_else(String::new, |text| format!(": {text}"));

	match status {
		401 | 403 => format!(
			"the provider rejected the API key ({status}{detail}); check that \
			 `provider.api_key_command` prints a valid key for {base_url}"
		),
		404 => format!(
			"the provider returned 404 Not Found{detail}; check `provider.base_url` ({base_url}) \
			 and `provider.model` ({model})"
		),
		429 => {
			format!("the provider is limiting requests (429){detail}; wait a moment and try again")
		}
		_ => format!("the provider returned an error ({status}){detail}"),
	}
}

pub fn transport_error(err: &ureq::Error, base_url: &str, api_key: &ApiKey) -> String {
	match err {
		ureq::Error::Timeout(_) => format!(
			"{base_url} didn't respond within {} seconds; try again",
			SILENCE_TIMEOUT.as_secs()
		),
		ureq::Error::HostNotFound => {
			format!("couldn't find the host of {base_url}; check `provider.base_url`")
		}
		ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
			format!(
				"couldn't connect to {base_url}; check `provider.base_url` and your network ({err})"
			)
		}
		other => format!("couldn't reach {base_url}: {}", redacted(&other.to_string(), api_key)),
	}
}

pub fn redacted(text: &str, api_key: &ApiKey) -> String {
	let key = api_key.expose();
	if key.len() >= MIN_REDACTED_KEY_BYTES {
		text.replace(key, "[redacted]")
	} else {
		text.to_owned()
	}
}

fn error_detail(body: &str) -> Option<String> {
	let body = body.trim();

	if body.is_empty() {
		return None;
	}

	let message = match serde_json::from_str::<Value>(body) {
		Ok(json) => match json.get("error") {
			Some(error) => error_message(error),
			None => error_message(&json),
		},
		Err(_) => body.to_owned(),
	};

	let one_line = message.split_whitespace().collect::<Vec<_>>().join(" ");
	let mut clipped: String = one_line.chars().take(MAX_ERROR_CHARS).collect();

	if one_line.chars().count() > MAX_ERROR_CHARS {
		clipped.push('⋯');
	}

	Some(clipped)
}

pub fn error_message(error: &Value) -> String {
	let message = match error {
		Value::String(text) => Some(text.as_str()),
		Value::Object(fields) => ["message", "detail", "error"]
			.iter()
			.find_map(|key| fields.get(*key).and_then(Value::as_str)),
		_ => None,
	};
	match message {
		Some(text) => text.trim().to_owned(),
		None => error.to_string(),
	}
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn error_messages_come_from_any_common_shape() {
		assert_eq!(error_message(&json!({ "message": " bad " })), "bad");
		assert_eq!(error_message(&json!("model not found")), "model not found");
		assert_eq!(error_message(&json!({ "detail": "nope" })), "nope");
	}
}
