use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use crossterm::event::KeyCode;
use serde_json::{Map, json};

use super::*;
use crate::agent::SuggestionUse;
use crate::agent::conversation::{Progress, Reply, ToolCall};
use crate::agent::tools;
use crate::ui::Mode;
use crate::ui::scripted::Step::{self, Ctrl, Pause, Press, Type, WaitFor};

const PAST_THE_APPROVAL_PAUSE: Duration = Duration::from_millis(500);

#[derive(Debug)]
struct ScriptedProvider {
	replies: Mutex<VecDeque<Reply>>,
	requests: Arc<Mutex<Vec<Vec<Message>>>>,
}

impl Provider for ScriptedProvider {
	fn fetch_reply(
		&self,
		_system_prompt: &str,
		messages: &[Message],
		_on_progress: &mut dyn FnMut(Progress) -> ControlFlow<()>,
	) -> Result<Reply, String> {
		self.requests.lock().unwrap().push(messages.to_vec());
		self.replies.lock().unwrap().pop_front().ok_or_else(|| "no reply left".to_owned())
	}
}

struct Session {
	handover: Handover,
	requests: Vec<Vec<Message>>,
}

fn session(mode: Mode, agent: Agent, replies: Vec<Reply>, steps: &[Step]) -> Session {
	let requests = Arc::new(Mutex::new(Vec::new()));
	let provider =
		ScriptedProvider { replies: Mutex::new(replies.into()), requests: Arc::clone(&requests) };

	let setup = Setup {
		interface: Interface::scripted(steps, mode),
		provider: Box::new(provider),
		system_prompt: String::new(),
		look_around_shell: OsString::from("sh"),
		conversation_file: None,
	};

	let handover = run(agent, setup).unwrap();
	let requests = requests.lock().unwrap().clone();

	Session { handover, requests }
}

fn tool_reply(tool: &str, command: &str) -> Reply {
	let call = ToolCall {
		id: "call_1".to_owned(),
		name: tool.to_owned(),
		arguments: json!({ "command": command, "description": "For the test." }).to_string(),
		extra: Map::new(),
	};

	Reply { content: String::new(), tool_calls: vec![call] }
}

fn answer(text: &str) -> Reply {
	Reply { content: text.to_owned(), tool_calls: Vec::new() }
}

fn last_tool_result(request: &[Message]) -> &str {
	match request.last() {
		Some(Message::Tool { content, .. }) => content,
		other => panic!("the request ends with {other:?}, not a tool result"),
	}
}

#[test]
fn tab_puts_the_suggested_command_on_the_prompt() {
	let session = session(
		Mode::Widget,
		Agent::default(),
		vec![tool_reply(tools::SUGGEST_COMMAND, "ls -la")],
		&[Type("list files"), Press(KeyCode::Enter), WaitFor("$ ls -la"), Press(KeyCode::Tab)],
	);

	assert_eq!(session.handover.command.as_deref(), Some("ls -la"));
	assert!(session.handover.is_transcript_kept);
}

#[test]
fn esc_at_the_input_closes_without_a_trace() {
	let session = session(Mode::Widget, Agent::default(), Vec::new(), &[Press(KeyCode::Esc)]);

	assert_eq!(session.handover.command, None);
	assert!(!session.handover.is_transcript_kept);
	assert_eq!(session.requests, Vec::<Vec<Message>>::new());
}

#[test]
fn ctrl_c_clears_the_input_before_it_closes() {
	let session = session(
		Mode::Pick,
		Agent::default(),
		Vec::new(),
		&[Type("half a thought"), Ctrl('c'), WaitFor("Ask for a command"), Ctrl('c')],
	);

	assert_eq!(session.handover.command, None);
	assert_eq!(session.requests, Vec::<Vec<Message>>::new());
}

#[test]
fn a_look_around_command_runs_after_y_and_its_output_goes_back() {
	let session = session(
		Mode::Widget,
		Agent::default(),
		vec![tool_reply(tools::LOOK_AROUND, "echo looked-around"), answer("All clear.")],
		&[
			Type("anything odd here?"),
			Press(KeyCode::Enter),
			WaitFor("Run this command to look around?"),
			Pause(PAST_THE_APPROVAL_PAUSE),
			Press(KeyCode::Char('y')),
			WaitFor("All clear."),
			Press(KeyCode::Esc),
		],
	);

	let [_, after_running] = session.requests.as_slice() else {
		panic!("expected two requests, got {}", session.requests.len());
	};

	assert_eq!(last_tool_result(after_running), "Exit status 0.\nlooked-around");
	assert_eq!(session.handover.command, None);
}

#[test]
fn in_a_pipeline_only_a_deliberate_y_runs_the_command() {
	let session = session(
		Mode::Fill { input_bytes: Some(13) },
		Agent::new(Vec::new(), SuggestionUse::RunInPipeline),
		vec![tool_reply(tools::SUGGEST_COMMAND, "tr a-z A-Z")],
		&[
			Type("make it upper case"),
			Press(KeyCode::Enter),
			WaitFor("$ tr a-z A-Z"),
			Press(KeyCode::Tab),
			WaitFor("Run this command in the pipeline?"),
			Press(KeyCode::Char('y')),
			Press(KeyCode::Esc),
			WaitFor("tab run command"),
			Press(KeyCode::Tab),
			WaitFor("Run this command in the pipeline?"),
			Pause(PAST_THE_APPROVAL_PAUSE),
			Press(KeyCode::Char('y')),
		],
	);

	assert_eq!(session.handover.command.as_deref(), Some("tr a-z A-Z"));
}
