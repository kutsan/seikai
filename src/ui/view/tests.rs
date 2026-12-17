use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::Map;

use super::*;
use crate::agent::conversation::{Message, Progress, Reply, ToolCall};
use crate::agent::outcome::{Outcome, Status};
use crate::agent::{Block, Effect, Event, RequestId, SuggestionUse};
use crate::ui::text::{self, plain_lines as plain};

fn area<'a>(agent: &'a Agent, input: &'a Input) -> LiveArea<'a> {
	LiveArea {
		agent,
		input,
		running_output: "",
		notice: None,
		busy_for: Duration::from_secs(3),
		spinner_frame: 0,
		colors: Colors::On,
		mode: Mode::Widget,
	}
}

fn frame(agent: &Agent, input: &Input, width: usize, height: usize) -> Frame {
	live_frame(&area(agent, input), width, height)
}

fn submitted(agent: &mut Agent, question: &str) -> RequestId {
	let effects = agent.react_to(Event::Submit(question.to_owned()));

	effects
		.iter()
		.find_map(|effect| match effect {
			Effect::RequestReply { request, .. } => Some(*request),
			_ => None,
		})
		.unwrap()
}

fn agent_with(name: &str, command: &str) -> Agent {
	replied(Agent::default(), name, command)
}

fn replied(mut agent: Agent, name: &str, command: &str) -> Agent {
	let request = submitted(&mut agent, "help");

	let call = ToolCall {
		id: "c1".to_owned(),
		name: name.to_owned(),
		arguments: serde_json::json!({ "command": command, "description": "Why." }).to_string(),
		extra: Map::new(),
	};

	agent.react_to(Event::Replied {
		request,
		reply: Reply { content: String::new(), tool_calls: vec![call] },
	});

	agent
}

fn typed(text: &str) -> Input {
	let mut input = Input::default();

	for c in text.chars() {
		input.edit(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
	}

	input
}

#[test]
fn idle_shows_the_input_with_its_cursor() {
	let agent = Agent::default();
	let input = typed("list files");
	let frame = frame(&agent, &input, 80, 24);
	let lines = plain(&frame.lines);

	assert_eq!(lines.get(1).map(String::as_str), Some("  » list files"));
	assert_eq!(frame.cursor, Some((1, 14)));
	assert!(lines.last().is_some_and(|hints| hints.starts_with("    enter send")));
}

#[test]
fn ctrl_n_is_offered_only_with_a_conversation() {
	let input = Input::default();

	let hints =
		|agent: &Agent| plain(&frame(agent, &input, 100, 24).lines).last().cloned().unwrap();

	assert_eq!(hints(&Agent::default()), "    enter send ⋅ esc quit");

	let resumed = Agent::new(
		vec![Message::User { content: "list files".to_owned() }],
		SuggestionUse::HandOver,
	);
	assert_eq!(hints(&resumed), "    enter send ⋅ esc quit ⋅ ctrl+n new conversation");
}

#[test]
fn a_notice_sits_above_the_input() {
	let agent = Agent::default();
	let input = Input::default();
	let frame =
		live_frame(&LiveArea { notice: Some("Continuing."), ..area(&agent, &input) }, 80, 24);

	assert_eq!(
		plain(&frame.lines).get(..4),
		Some(["", "  Continuing.", "", "  » Ask for a command"].map(String::from).as_slice())
	);
}

#[test]
fn a_streaming_reply_stands_apart_from_the_input() {
	let mut agent = Agent::default();
	let request = submitted(&mut agent, "hello");

	agent.react_to(Event::Progress { request, progress: Progress::Text("Hi there.".to_owned()) });

	assert_eq!(
		plain(&frame(&agent, &Input::default(), 80, 24).lines),
		["", "  Hi there.", "", "  ⠋ Writing ⋅ 3s", "", "  » Ask a follow-up", "    esc cancel"]
	);
}

#[test]
fn tab_is_offered_only_with_a_suggestion() {
	let input = Input::default();

	let hints =
		|agent: &Agent| plain(&frame(agent, &input, 100, 24).lines).last().cloned().unwrap();

	assert!(!hints(&Agent::default()).contains("tab"));

	assert!(hints(&agent_with(crate::agent::tools::SUGGEST_COMMAND, "ls")).contains("tab insert"));
}

#[test]
fn tab_says_where_the_command_goes() {
	let agent = agent_with(crate::agent::tools::SUGGEST_COMMAND, "ls");

	assert!(input_box::idle_hints(&agent, Mode::Widget).contains(&"tab insert command"));
	assert!(input_box::idle_hints(&agent, Mode::Pick).contains(&"tab print command"));
	assert!(
		input_box::idle_hints(&agent, Mode::Fill { input_bytes: Some(3) })
			.contains(&"tab run command")
	);
}

#[test]
fn with_piped_input_the_placeholder_gives_its_size() {
	let agent = Agent::new(Vec::new(), SuggestionUse::RunInPipeline);
	let input = Input::default();
	let area = LiveArea { mode: Mode::Fill { input_bytes: Some(2_458) }, ..area(&agent, &input) };
	let lines = plain(&live_frame(&area, 80, 24).lines).join("\n");

	assert!(lines.contains("» Ask about the piped input (2.4 KB)"), "{lines}");
}

#[test]
fn at_the_start_of_a_pipeline_the_placeholder_asks_for_a_command() {
	let agent = Agent::new(Vec::new(), SuggestionUse::RunInPipeline);
	let input = Input::default();
	let area = LiveArea { mode: Mode::Fill { input_bytes: None }, ..area(&agent, &input) };
	let lines = plain(&live_frame(&area, 80, 24).lines).join("\n");

	assert!(lines.contains("» Ask for a command"), "{lines}");
}

#[test]
fn sizes_read_as_bytes_kilobytes_or_megabytes() {
	assert_eq!(input_box::readable_size(0), "0 B");
	assert_eq!(input_box::readable_size(1023), "1023 B");
	assert_eq!(input_box::readable_size(1024), "1.0 KB");
	assert_eq!(input_box::readable_size(2_458), "2.4 KB");
	assert_eq!(input_box::readable_size(5 * 1024 * 1024 + 1), "5.0 MB");
}

#[test]
fn with_piped_input_tab_asks_to_run_the_command_on_it() {
	let mut agent = replied(
		Agent::new(Vec::new(), SuggestionUse::RunInPipeline),
		crate::agent::tools::SUGGEST_COMMAND,
		"tr a-z A-Z",
	);
	agent.react_to(Event::Insert);

	let input = Input::default();
	let area = LiveArea { mode: Mode::Fill { input_bytes: Some(3) }, ..area(&agent, &input) };
	let frame = live_frame(&area, 80, 24);
	let lines = plain(&frame.lines).join("\n");

	assert!(lines.contains("Run this command in the pipeline?"), "{lines}");
	assert!(lines.contains("$ tr a-z A-Z"), "{lines}");
	assert!(lines.contains("y run ⋅ n don't run"), "{lines}");
	assert!(frame.is_whole_command_shown);
	assert_eq!(frame.cursor, None);
}

#[test]
fn long_input_wraps_and_the_cursor_follows() {
	let agent = Agent::default();
	let input = typed("abcdefghijklmnopqrstuvwxyz0123456789");
	let frame = frame(&agent, &input, MIN_WIDTH, 24);
	let lines = plain(&frame.lines);

	assert_eq!(
		lines.get(1..4),
		Some(
			["  » abcdefghijklmnop", "    qrstuvwxyz012345", "    6789"]
				.map(String::from)
				.as_slice()
		)
	);

	assert_eq!(frame.cursor, Some((3, 8)));
}

#[test]
fn input_on_several_lines_lines_up_under_itself() {
	let agent = Agent::default();
	let mut input = Input::default();

	input.restore("one\ntwo");
	let two_lines = frame(&agent, &input, 40, 24);

	assert_eq!(
		plain(&two_lines.lines).get(1..3),
		Some(["  » one", "    two"].map(String::from).as_slice())
	);
	assert_eq!(two_lines.cursor, Some((2, 7)));

	input.edit(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
	assert_eq!(frame(&agent, &input, 40, 24).cursor, Some((3, 4)));
}

#[test]
fn a_look_around_asks_and_hides_the_input() {
	let agent = agent_with(crate::agent::tools::LOOK_AROUND, "git status");
	let frame = frame(&agent, &Input::default(), 80, 24);
	let lines = plain(&frame.lines).join("\n");

	assert!(lines.contains("Run this command to look around?"), "{lines}");
	assert!(lines.contains("$ git status"), "{lines}");
	assert!(lines.contains("Why."), "{lines}");
	assert!(lines.contains("y run ⋅ n don't run"), "{lines}");
	assert!(!lines.contains('»'), "{lines}");
	assert_eq!(frame.cursor, None);
}

#[test]
fn a_command_taller_than_the_screen_shows_its_start_and_cant_be_run() {
	let command = (1..=30).map(|n| format!("echo step {n}")).collect::<Vec<_>>().join("\n");
	let agent = agent_with(crate::agent::tools::LOOK_AROUND, &command);

	let short = frame(&agent, &Input::default(), 80, 12);
	let lines = plain(&short.lines).join("\n");

	assert!(short.lines.len() <= 12);
	assert!(lines.contains("Run this command to look around?"), "{lines}");
	assert!(lines.contains("$ echo step 1\n"), "{lines}");
	assert!(!lines.contains("y run"), "{lines}");
	assert!(lines.contains("n don't run"), "{lines}");
	assert!(!short.is_whole_command_shown);

	let tall = frame(&agent, &Input::default(), 80, 50);
	assert!(plain(&tall.lines).join("\n").contains("y run ⋅ n don't run"));
	assert!(tall.is_whole_command_shown);
}

#[test]
fn a_screen_narrower_than_the_layout_cuts_lines_at_its_edge() {
	let fits =
		|frame: &Frame| plain(&frame.lines).iter().all(|line| text::display_width(line) <= 13);

	let idle = frame(&Agent::default(), &typed("find files over 100MB"), 13, 10);
	assert!(fits(&idle), "{:?}", plain(&idle.lines));

	let asking =
		frame(&agent_with(crate::agent::tools::LOOK_AROUND, "ls"), &Input::default(), 13, 24);
	assert!(fits(&asking), "{:?}", plain(&asking.lines));
	assert!(!asking.is_whole_command_shown, "the heading and hints are cut");
}

#[test]
fn the_live_area_never_outgrows_the_screen() {
	let mut agent = Agent::default();
	let request = submitted(&mut agent, "explain");

	agent.react_to(Event::Progress { request, progress: Progress::Text("word ".repeat(400)) });

	let frame = frame(&agent, &typed("typing"), 40, 10);

	assert_eq!(frame.lines.len(), 10);
	assert_eq!(frame.cursor, Some((8, 10)));
}

#[test]
fn transcript_lines_fit_the_width() {
	let outcome = Outcome {
		status: Status::Exited(1),
		output: (1..20)
			.map(|n| format!("line {n} {}", "x".repeat(n * 5)))
			.collect::<Vec<_>>()
			.join("\n"),
	};

	let blocks = [
		Block::UserMessage("find every file bigger than a hundred megabytes".to_owned()),
		Block::Answer("Use `find . -size +100M` to **list** them.".to_owned()),
		Block::Ran { command: "du -sh *".to_owned(), outcome },
		Block::Error("the provider rejected the API key".to_owned()),
	];

	for width in [12, 30, 80] {
		for block in &blocks {
			for line in plain(&block_lines(block, width, Colors::On)) {
				assert!(text::display_width(&line) <= width, "{width}: {line:?}");
			}
		}
	}
}

#[test]
fn wrapped_lines_carry_on_under_their_text() {
	let question = Block::UserMessage("find every file bigger than a hundred megabytes".to_owned());
	let answer = Block::Answer("Try these:\n- a list item long enough to wrap".to_owned());

	assert_eq!(
		plain(&block_lines(&question, 24, Colors::On)),
		["  » find every file", "    bigger than a", "    hundred megabytes"]
	);

	assert_eq!(
		plain(&block_lines(&answer, 24, Colors::On)),
		["  Try these:", "  - a list item long", "    enough to wrap"]
	);
}

#[test]
fn a_failed_command_shows_how_it_ended_and_its_last_lines() {
	let outcome = Outcome { status: Status::Exited(2), output: "a\nb\nc\nd\ne\nf\ng".to_owned() };

	let lines =
		plain(&block_lines(&Block::Ran { command: "make".to_owned(), outcome }, 80, Colors::On));

	assert_eq!(
		lines,
		[
			"  ✗ Ran: make",
			"    exit status 2",
			"    ⋯ 2 more lines",
			"    c",
			"    d",
			"    e",
			"    f",
			"    g"
		]
	);
}
