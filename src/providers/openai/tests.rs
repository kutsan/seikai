use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::ops::ControlFlow;
use std::thread::{self, JoinHandle};

use serde_json::{Value, json};

use super::*;
use crate::agent::conversation::Message;
use crate::agent::prompt::Facts;
use crate::agent::prompt::system_prompt;

const KEY: &str = "sk-test-0123456789";

struct Captured {
	request_line: String,
	headers: Vec<(String, String)>,
	body: String,
}

fn serve(status: &str, content_type: &str, body: &'static str) -> (String, JoinHandle<Captured>) {
	let listener = TcpListener::bind("127.0.0.1:0").unwrap();
	let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
	let status = status.to_owned();
	let content_type = content_type.to_owned();

	let server = thread::spawn(move || {
		let (stream, _) = listener.accept().unwrap();
		let mut reader = BufReader::new(stream.try_clone().unwrap());
		let mut request_line = String::new();

		reader.read_line(&mut request_line).unwrap();
		let mut headers = Vec::new();

		loop {
			let mut line = String::new();
			reader.read_line(&mut line).unwrap();
			let line = line.trim_end();

			if line.is_empty() {
				break;
			}

			let (name, value) = line.split_once(':').unwrap();
			headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
		}

		let length: usize = headers
			.iter()
			.find(|(name, _)| name == "content-length")
			.map_or(0, |(_, value)| value.parse().unwrap());

		let mut request_body = vec![0; length];
		reader.read_exact(&mut request_body).unwrap();

		let mut stream = stream;

		write!(
			stream,
			"HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: \
			 close\r\n\r\n{body}",
			body.len()
		)
		.unwrap();

		Captured {
			request_line: request_line.trim_end().to_owned(),
			headers,
			body: String::from_utf8(request_body).unwrap(),
		}
	});

	(base_url, server)
}

fn client(base_url: &str) -> Client {
	let settings = Settings {
		base_url: base_url.to_owned(),
		api_key_command: vec!["echo".to_owned()],
		model: "test-model".to_owned(),
	};
	Client::new(&settings, ApiKey::for_tests(KEY))
}

fn facts() -> Facts {
	Facts {
		os: "Linux".to_owned(),
		distro: Some("NixOS 26.05".to_owned()),
		shell: "zsh".to_owned(),
		date: "2026-12-16".to_owned(),
	}
}

fn ask(base_url: &str, question: &str) -> (Result<Reply, String>, Vec<Progress>) {
	let messages = [Message::User { content: question.to_owned() }];
	let mut progress = Vec::new();

	let reply = client(base_url).fetch_reply(&system_prompt(&facts(), None), &messages, &mut |p| {
		progress.push(p);
		ControlFlow::Continue(())
	});

	(reply, progress)
}

fn serve_sse(status: &str, body: &'static str) -> (String, JoinHandle<Captured>) {
	serve(status, "text/event-stream", body)
}

#[test]
fn the_request_holds_only_the_allowed_items() {
	let (base_url, server) = serve_sse("200 OK", include_str!("fixtures/openai_text.sse"));
	let (reply, _) = ask(&base_url, "what does ls -a do?");

	reply.unwrap();
	let request = server.join().unwrap();

	assert_eq!(request.request_line, "POST /v1/chat/completions HTTP/1.1");

	let allowed =
		["host", "user-agent", "authorization", "content-type", "accept", "content-length"];

	for (name, _) in &request.headers {
		assert!(allowed.contains(&name.as_str()), "unexpected header `{name}`");
	}

	let header = |name: &str| {
		request.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()).unwrap()
	};

	assert_eq!(header("authorization"), format!("Bearer {KEY}"));
	assert_eq!(header("content-type"), "application/json");
	assert_eq!(header("accept"), "text/event-stream");
	assert_eq!(header("user-agent"), format!("seikai/{}", env!("CARGO_PKG_VERSION")));

	let body: Value = serde_json::from_str(&request.body).unwrap();

	assert_eq!(
		body,
		json!({
			"model": "test-model",
			"stream": true,
			"messages": [
				{ "role": "system", "content": system_prompt(&facts(), None) },
				{ "role": "user", "content": "what does ls -a do?" }
			],
			"tools": tools::definitions()
		})
	);

	let here = std::env::current_dir().unwrap();
	assert!(!request.body.contains(here.to_str().unwrap()), "the request names the current folder");

	if let Some(home) = std::env::var_os("HOME").filter(|home| home.len() > 1) {
		assert!(
			!request.body.contains(home.to_str().unwrap()),
			"the request names the home folder"
		);
	}
}

#[test]
fn a_streamed_answer_arrives_as_text() {
	let (base_url, server) = serve_sse("200 OK", include_str!("fixtures/openai_text.sse"));
	let (reply, progress) = ask(&base_url, "what does ls -a do?");

	server.join().unwrap();

	assert_eq!(
		reply.unwrap(),
		Reply { content: "`-a` shows hidden files too.".into(), tool_calls: vec![] }
	);

	assert_eq!(
		progress,
		[Progress::Text("`-a` shows hidden".into()), Progress::Text(" files too.".into())]
	);
}

#[test]
fn a_streamed_suggestion_arrives_as_a_tool_call() {
	let (base_url, server) = serve_sse("200 OK", include_str!("fixtures/openai_suggestion.sse"));
	let (reply, _) = ask(&base_url, "find files larger than 100MB");

	server.join().unwrap();
	let reply = reply.unwrap();
	let call = reply.tool_calls.first().unwrap();

	assert_eq!(call.id, "call_abc");
	assert_eq!(call.name, "suggest_command");

	assert_eq!(
		tools::parse(&call.name, &call.arguments),
		tools::ToolRequest::Suggest(tools::CommandRequest {
			command: "find . -type f -size +100M".into(),
			description: Some("Find files larger than 100 MB".into()),
		})
	);
}

#[test]
fn gemini_thought_signatures_are_kept() {
	let (base_url, server) = serve_sse("200 OK", include_str!("fixtures/gemini_look_around.sse"));
	let (reply, _) = ask(&base_url, "why is my build failing?");

	server.join().unwrap();
	let reply = reply.unwrap();
	let call = reply.tool_calls.first().unwrap();

	assert_eq!(call.name, "look_around");
	assert_eq!(call.extra["extra_content"]["google"]["thought_signature"], "CiQBVKhc7mO1sQ==");
}

#[test]
fn reasoning_is_shown_as_thinking_only() {
	let (base_url, server) = serve_sse("200 OK", include_str!("fixtures/ollama_reasoning.sse"));
	let (reply, progress) = ask(&base_url, "what uses space here?");

	server.join().unwrap();
	assert_eq!(reply.unwrap().content, "Use `du -sh *`.");
	assert_eq!(progress.first(), Some(&Progress::Thinking));
}

#[test]
fn an_error_mid_stream_is_reported() {
	let (base_url, server) = serve_sse("200 OK", include_str!("fixtures/error_midstream.sse"));
	let (reply, _) = ask(&base_url, "x");

	server.join().unwrap();
	assert_eq!(reply.unwrap_err(), "The model is overloaded");
}

#[test]
fn a_rejected_key_says_what_to_fix_without_showing_the_key() {
	let (base_url, server) = serve(
		"401 Unauthorized",
		"application/json",
		r#"{"error":{"message":"Incorrect API key provided: sk-test-0123456789.","type":"invalid_request_error"}}"#,
	);

	let (reply, _) = ask(&base_url, "x");
	server.join().unwrap();
	let message = reply.unwrap_err();

	assert!(message.contains("rejected the API key"), "{message}");
	assert!(message.contains("api_key_command"), "{message}");
	assert!(!message.contains(KEY), "{message}");
}

#[test]
fn an_unknown_model_names_the_settings_to_check() {
	let (base_url, server) =
		serve("404 Not Found", "application/json", r#"{"error":"model 'test-model' not found"}"#);

	let (reply, _) = ask(&base_url, "x");
	server.join().unwrap();
	let message = reply.unwrap_err();

	assert!(message.contains("model 'test-model' not found"), "{message}");
	assert!(
		message.contains("`provider.base_url`") && message.contains("`provider.model`"),
		"{message}"
	);
}

#[test]
fn other_errors_are_explained_in_plain_words() {
	let (base_url, server) = serve("500 Internal Server Error", "text/plain", "upstream\nbroke");
	let (reply, _) = ask(&base_url, "x");

	server.join().unwrap();
	assert_eq!(reply.unwrap_err(), "the provider returned an error (500): upstream broke");
}

#[test]
fn an_empty_reply_is_an_error() {
	let (base_url, server) = serve_sse("200 OK", "data: [DONE]\n\n");
	let (reply, _) = ask(&base_url, "x");

	server.join().unwrap();
	assert!(reply.unwrap_err().contains("empty reply"));
}

#[test]
fn an_unreachable_provider_names_the_address() {
	let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
	let base_url = format!("http://127.0.0.1:{port}/v1");
	let (reply, _) = ask(&base_url, "x");
	let message = reply.unwrap_err();

	assert!(message.contains(&base_url), "{message}");
}

#[test]
fn a_cancelled_reply_stops_reading() {
	let (base_url, _server) = serve_sse("200 OK", include_str!("fixtures/openai_text.sse"));
	let messages = [Message::User { content: "hi".to_owned() }];
	let mut seen = 0;

	let reply =
		client(&base_url).fetch_reply(&system_prompt(&facts(), None), &messages, &mut |_| {
			seen += 1;
			ControlFlow::Break(())
		});

	assert_eq!(reply, Err(CANCELLED_ERROR.to_owned()));
	assert_eq!(seen, 1);
}

#[test]
fn chat_url_appends_the_endpoint() {
	assert_eq!(chat_url("https://api.openai.com/v1"), "https://api.openai.com/v1/chat/completions");
	assert_eq!(
		chat_url("http://localhost:11434/v1/"),
		"http://localhost:11434/v1/chat/completions"
	);
}
