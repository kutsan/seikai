use serde_json::{Map, json};

use super::*;
use crate::agent::conversation::ToolCall;

fn call(id: &str, name: &str, command: &str) -> ToolCall {
	ToolCall {
		id: id.to_owned(),
		name: name.to_owned(),
		arguments: json!({ "command": command, "description": "why" }).to_string(),
		extra: Map::new(),
	}
}

fn suggest(id: &str, command: &str) -> ToolCall {
	call(id, tools::SUGGEST_COMMAND, command)
}

fn look(id: &str, command: &str) -> ToolCall {
	call(id, tools::LOOK_AROUND, command)
}

fn reply(content: &str, tool_calls: Vec<ToolCall>) -> Reply {
	Reply { content: content.to_owned(), tool_calls }
}

fn exited(code: i32, output: &str) -> Outcome {
	Outcome { status: Status::Exited(code), output: output.to_owned() }
}

fn sent(effects: &[Effect]) -> (RequestId, Vec<Message>) {
	let sends: Vec<_> = effects
		.iter()
		.filter_map(|effect| match effect {
			Effect::RequestReply { request, messages } => Some((*request, messages.clone())),
			_ => None,
		})
		.collect();

	assert_eq!(sends.len(), 1, "expected one Send in {effects:?}");
	sends.into_iter().next().unwrap()
}

fn ran(effects: &[Effect]) -> (RunId, String) {
	let runs: Vec<_> = effects
		.iter()
		.filter_map(|effect| match effect {
			Effect::RunCommand { id, command } => Some((*id, command.clone())),
			_ => None,
		})
		.collect();

	assert_eq!(runs.len(), 1, "expected one Run in {effects:?}");
	runs.into_iter().next().unwrap()
}

fn is_idle(agent: &Agent) -> bool {
	matches!(agent.activity(), Activity::Idle)
}

fn asked_command(agent: &Agent) -> Option<&str> {
	match agent.activity() {
		Activity::Asking { proposal, .. } => Some(&proposal.command),
		_ => None,
	}
}

fn running_command(agent: &Agent) -> Option<&str> {
	match agent.activity() {
		Activity::Running(proposal) => Some(&proposal.command),
		_ => None,
	}
}

fn streamed_text(agent: &Agent) -> Option<&str> {
	match agent.activity() {
		Activity::Replying(pending) => Some(&pending.streamed_text),
		_ => None,
	}
}

fn is_asking_to_run_in_pipeline(agent: &Agent) -> bool {
	matches!(agent.activity(), Activity::Asking { question: Question::RunInPipeline, .. })
}

fn runs_nothing(effects: &[Effect]) -> bool {
	!effects.iter().any(|effect| matches!(effect, Effect::RunCommand { .. }))
}

fn sends_nothing(effects: &[Effect]) -> bool {
	!effects.iter().any(|effect| matches!(effect, Effect::RequestReply { .. }))
}

fn asked(question: &str) -> (Agent, RequestId) {
	let mut agent = Agent::default();
	let (request, _) = sent(&agent.react_to(Event::Submit(question.to_owned())));

	(agent, request)
}

fn asking_about(commands: &[&str]) -> Agent {
	let (mut agent, request) = asked("why is the build failing?");
	let calls = commands.iter().enumerate().map(|(n, c)| look(&format!("call_{n}"), c)).collect();

	agent.react_to(Event::Replied { request, reply: reply("", calls) });
	agent
}

fn tool_result<'a>(messages: &'a [Message], call_id: &str) -> Option<&'a str> {
	messages.iter().find_map(|message| match message {
		Message::Tool { tool_call_id, content } if tool_call_id == call_id => {
			Some(content.as_str())
		}
		_ => None,
	})
}

fn assert_well_formed(messages: &[Message]) {
	for (index, message) in messages.iter().enumerate() {
		if let Message::Assistant { tool_calls, .. } = message {
			for (offset, call) in tool_calls.iter().enumerate() {
				match messages.get(index + 1 + offset) {
					Some(Message::Tool { tool_call_id, .. }) => assert_eq!(*tool_call_id, call.id),
					other => panic!("call {} has no result, found {other:?}", call.id),
				}
			}
		}
	}
}

#[test]
fn a_question_is_shown_and_sent() {
	let mut agent = Agent::default();
	let effects = agent.react_to(Event::Submit("  list files  ".to_owned()));

	assert_eq!(
		effects,
		[
			Effect::Show(Block::UserMessage("list files".to_owned())),
			Effect::RequestReply {
				request: RequestId(1),
				messages: vec![Message::User { content: "list files".to_owned() }]
			}
		]
	);

	assert!(matches!(agent.activity(), Activity::Replying(_)));
}

#[test]
fn blank_input_sends_nothing() {
	let mut agent = Agent::default();

	assert_eq!(agent.react_to(Event::Submit("   ".to_owned())), []);
	assert!(is_idle(&agent));
}

#[test]
fn streamed_text_and_thinking_show_while_waiting() {
	let (mut agent, request) = asked("hi");

	agent.react_to(Event::Progress { request, progress: Progress::Thinking });
	agent.react_to(Event::Progress { request, progress: Progress::Text("Hel".to_owned()) });
	agent.react_to(Event::Progress { request, progress: Progress::Text("lo".to_owned()) });

	let Activity::Replying(pending) = agent.activity() else { panic!("not waiting for a reply") };
	assert_eq!(pending.streamed_text, "Hello");
	assert!(pending.is_thinking);
}

#[test]
fn a_plain_answer_is_shown_and_saved() {
	let (mut agent, request) = asked("what does ls -a do?");

	let effects =
		agent.react_to(Event::Replied { request, reply: reply(" Lists all files. ", vec![]) });

	assert_eq!(
		effects,
		[Effect::Show(Block::Answer("Lists all files.".to_owned())), Effect::SaveConversation]
	);
	assert!(is_idle(&agent));
	assert_eq!(agent.messages().len(), 2);
}

#[test]
fn tab_puts_the_suggestion_on_the_command_line() {
	let (mut agent, request) = asked("find files over 100MB");
	let command = "find . -type f -size +100M";

	let effects =
		agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("c1", command)]) });

	assert!(
		matches!(effects.first(), Some(Effect::Show(Block::Suggestion(s))) if s.command == command)
	);

	assert!(effects.contains(&Effect::SaveConversation));
	assert!(is_idle(&agent));
	assert_eq!(tool_result(agent.messages(), "c1"), Some(TOOL_RESULT_SHOWN));

	let effects = agent.react_to(Event::Insert);
	assert_eq!(effects, [Effect::SaveConversation, Effect::Exit(Some(command.to_owned()))]);

	assert_eq!(tool_result(agent.messages(), "c1"), Some(TOOL_RESULT_INSERTED));
	assert_well_formed(agent.messages());
}

#[test]
fn tab_marks_only_the_suggestion_when_the_provider_repeats_call_ids() {
	let (mut agent, request) = asked("list files");
	agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("call_0", "ls")]) });

	let (request, _) = sent(&agent.react_to(Event::Submit("is the repo clean?".to_owned())));
	agent
		.react_to(Event::Replied { request, reply: reply("", vec![look("call_0", "git status")]) });

	let (id, _) = ran(&agent.react_to(Event::Approve));
	let (request, _) =
		sent(&agent.react_to(Event::CommandFinished { id, outcome: exited(0, "clean") }));
	agent.react_to(Event::Replied { request, reply: reply("It's clean.", vec![]) });

	agent.react_to(Event::Insert);

	let tool_results: Vec<&str> = agent
		.messages()
		.iter()
		.filter_map(|message| match message {
			Message::Tool { content, .. } => Some(content.as_str()),
			_ => None,
		})
		.collect();

	assert_eq!(tool_results, [TOOL_RESULT_INSERTED, "Exit status 0.\nclean"]);
	assert_well_formed(agent.messages());
}

#[test]
fn a_call_without_an_id_gets_one_of_its_own() {
	let (mut agent, request) = asked("list files");
	agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("", "ls")]) });

	let (request, _) = sent(&agent.react_to(Event::Submit("and hidden ones?".to_owned())));
	agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("", "ls -a")]) });

	let call_ids: Vec<&str> = agent
		.messages()
		.iter()
		.filter_map(|message| match message {
			Message::Tool { tool_call_id, .. } => Some(tool_call_id.as_str()),
			_ => None,
		})
		.collect();

	assert_eq!(call_ids.len(), 2);
	assert!(call_ids.iter().all(|id| !id.is_empty()), "{call_ids:?}");
	assert_ne!(call_ids.first(), call_ids.last());
	assert_well_formed(agent.messages());
}

#[test]
fn the_suggested_command_is_never_run() {
	let (mut agent, request) = asked("delete the build folder");

	let mut effects = agent
		.react_to(Event::Replied { request, reply: reply("", vec![suggest("c1", "rm -r build")]) });

	for event in [Event::Approve, Event::Submit(String::new()), Event::Decline, Event::Insert] {
		effects.extend(agent.react_to(event));
	}

	assert!(runs_nothing(&effects));
}

#[test]
fn tab_without_a_suggestion_does_nothing() {
	let mut agent = Agent::default();
	assert_eq!(agent.react_to(Event::Insert), []);
}

#[test]
fn a_follow_up_refines_the_suggestion() {
	let (mut agent, request) = asked("list files");
	agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("c1", "ls")]) });

	let (request, messages) =
		sent(&agent.react_to(Event::Submit("include hidden ones".to_owned())));

	assert_eq!(messages.len(), 4, "the question, the suggestion, its result and the follow-up");
	assert_eq!(messages.last(), Some(&Message::User { content: "include hidden ones".to_owned() }));

	agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("c2", "ls -a")]) });
	assert_eq!(agent.react_to(Event::Insert).last(), Some(&Effect::Exit(Some("ls -a".to_owned()))));
}

#[test]
fn a_resumed_conversation_carries_on() {
	let earlier = vec![
		Message::User { content: "list files".to_owned() },
		Message::Assistant { content: "Use ls.".to_owned(), tool_calls: vec![] },
	];

	let mut agent = Agent::new(earlier.clone(), SuggestionUse::HandOver);
	let (_, messages) = sent(&agent.react_to(Event::Submit("and hidden ones?".to_owned())));

	assert_eq!(messages.get(..2), Some(earlier.as_slice()));
	assert_eq!(messages.len(), 3);
}

#[test]
fn ctrl_n_starts_a_new_conversation() {
	let (mut agent, request) = asked("list files");
	agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("c1", "ls")]) });
	let effects = agent.react_to(Event::NewConversation);

	assert_eq!(effects, [Effect::SaveConversation]);

	assert_eq!(agent.messages(), []);
	assert!(agent.suggestion().is_none());
}

#[test]
fn a_look_around_runs_only_after_yes() {
	let (mut agent, request) = asked("why is the build failing?");

	let effects = agent.react_to(Event::Replied {
		request,
		reply: reply("Let me check.", vec![look("c1", "git status")]),
	});

	assert!(runs_nothing(&effects));
	assert!(sends_nothing(&effects));
	assert_eq!(asked_command(&agent), Some("git status"));

	let (id, command) = ran(&agent.react_to(Event::Approve));

	assert_eq!(command, "git status");
	assert_eq!(running_command(&agent), Some("git status"));

	let effects =
		agent.react_to(Event::CommandFinished { id, outcome: exited(0, "nothing to commit") });

	assert!(
		matches!(effects.first(), Some(Effect::Show(Block::Ran { command, .. })) if command == "git status")
	);

	assert!(effects.contains(&Effect::SaveConversation));
	let (_, messages) = sent(&effects);

	assert_eq!(tool_result(&messages, "c1"), Some("Exit status 0.\nnothing to commit"));
	assert_well_formed(&messages);
}

#[test]
fn declining_tells_the_model_and_carries_on() {
	let mut agent = asking_about(&["cat .env"]);
	let effects = agent.react_to(Event::Decline);

	assert!(runs_nothing(&effects));

	assert_eq!(
		effects.first(),
		Some(&Effect::Show(Block::Declined { command: "cat .env".to_owned() }))
	);

	let (_, messages) = sent(&effects);
	assert_eq!(tool_result(&messages, "call_0"), Some(TOOL_RESULT_DECLINED));
}

#[test]
fn each_command_is_asked_about_on_its_own() {
	let mut agent = asking_about(&["git status", "git log -1"]);
	assert_eq!(asked_command(&agent), Some("git status"));

	let (id, _) = ran(&agent.react_to(Event::Approve));
	let effects = agent.react_to(Event::CommandFinished { id, outcome: exited(0, "clean") });

	assert!(sends_nothing(&effects), "the second command is still to be asked about");
	assert_eq!(asked_command(&agent), Some("git log -1"));

	let (id, command) = ran(&agent.react_to(Event::Approve));
	assert_eq!(command, "git log -1");
	let (_, messages) =
		sent(&agent.react_to(Event::CommandFinished { id, outcome: exited(1, "") }));

	assert_eq!(tool_result(&messages, "call_0"), Some("Exit status 0.\nclean"));
	assert_eq!(tool_result(&messages, "call_1"), Some("Exit status 1.\n(no output)"));
	assert_well_formed(&messages);
}

#[test]
fn the_same_command_is_asked_about_again_next_time() {
	let mut agent = asking_about(&["git status"]);
	let (id, _) = ran(&agent.react_to(Event::Approve));
	let (request, _) = sent(&agent.react_to(Event::CommandFinished { id, outcome: exited(0, "") }));

	let effects = agent
		.react_to(Event::Replied { request, reply: reply("", vec![look("c2", "git status")]) });

	assert!(runs_nothing(&effects));
	assert!(asked_command(&agent).is_some());
}

#[test]
fn enter_and_tab_never_approve() {
	let mut agent = asking_about(&["git status"]);
	let mut effects = agent.react_to(Event::Submit(String::new()));

	effects.extend(agent.react_to(Event::Submit("y".to_owned())));
	effects.extend(agent.react_to(Event::Insert));
	assert_eq!(effects, []);
	assert!(asked_command(&agent).is_some());
}

#[test]
fn esc_stops_a_running_command_and_carries_on() {
	let mut agent = asking_about(&["sleep 100"]);
	let (id, _) = ran(&agent.react_to(Event::Approve));

	assert_eq!(agent.react_to(Event::Decline), [Effect::StopCommand { id }]);
	let outcome = Outcome { status: Status::StoppedByUser, output: String::new() };
	let (_, messages) = sent(&agent.react_to(Event::CommandFinished { id, outcome }));

	assert_eq!(
		tool_result(&messages, "call_0"),
		Some("The user stopped the command before it finished.\n(no output)")
	);
}

#[test]
fn ctrl_c_stops_a_running_command_and_ends_the_reply() {
	let mut agent = asking_about(&["sleep 100", "ls"]);
	let (id, _) = ran(&agent.react_to(Event::Approve));

	assert_eq!(agent.react_to(Event::Stop), [Effect::StopCommand { id }]);
	let outcome = Outcome { status: Status::StoppedByUser, output: String::new() };
	let effects = agent.react_to(Event::CommandFinished { id, outcome });

	assert!(sends_nothing(&effects));
	assert!(effects.contains(&Effect::Show(Block::Notice("Stopped.".to_owned()))));
	assert!(is_idle(&agent));
	assert_eq!(tool_result(agent.messages(), "call_1"), Some(TOOL_RESULT_STOPPED));
	assert_well_formed(agent.messages());
}

#[test]
fn ctrl_c_while_asking_ends_the_reply() {
	let mut agent = asking_about(&["git status"]);
	let effects = agent.react_to(Event::Stop);

	assert!(runs_nothing(&effects));
	assert!(sends_nothing(&effects));
	assert!(is_idle(&agent));
	assert_eq!(tool_result(agent.messages(), "call_0"), Some(TOOL_RESULT_STOPPED));
	assert_well_formed(agent.messages());
}

#[test]
fn cancelling_a_reply_gives_the_message_back() {
	let (mut agent, _) = asked("list files");
	let effects = agent.react_to(Event::Decline);

	assert_eq!(
		effects,
		[
			Effect::Show(Block::Notice("Cancelled.".to_owned())),
			Effect::RestoreDraft("list files".to_owned())
		]
	);

	assert_eq!(agent.messages(), []);
	assert!(is_idle(&agent));
}

#[test]
fn a_failed_reply_gives_the_message_back() {
	let (mut agent, request) = asked("list files");
	let effects =
		agent.react_to(Event::ReplyFailed { request, error: "the provider is down".to_owned() });

	assert_eq!(
		effects,
		[
			Effect::Show(Block::Error("the provider is down".to_owned())),
			Effect::RestoreDraft("list files".to_owned())
		]
	);

	assert_eq!(agent.messages(), []);
}

#[test]
fn a_failure_after_command_results_keeps_the_results() {
	let mut agent = asking_about(&["git status"]);
	let (id, _) = ran(&agent.react_to(Event::Approve));
	let (request, _) = sent(&agent.react_to(Event::CommandFinished { id, outcome: exited(0, "") }));
	let effects = agent.react_to(Event::ReplyFailed { request, error: "timed out".to_owned() });

	assert_eq!(effects, [Effect::Show(Block::Error("timed out".to_owned()))]);
	assert!(tool_result(agent.messages(), "call_0").is_some());
}

#[test]
fn replies_to_cancelled_requests_are_ignored() {
	let (mut agent, old) = asked("list files");
	agent.react_to(Event::Decline);
	let (new, _) = sent(&agent.react_to(Event::Submit("list all files".to_owned())));
	assert_ne!(old, new);

	assert_eq!(
		agent.react_to(Event::Progress { request: old, progress: Progress::Text("x".to_owned()) }),
		[]
	);

	assert_eq!(
		agent
			.react_to(Event::Replied { request: old, reply: reply("", vec![suggest("c1", "ls")]) }),
		[]
	);

	assert_eq!(agent.react_to(Event::ReplyFailed { request: old, error: "x".to_owned() }), []);
	assert_eq!(streamed_text(&agent), Some(""));

	agent.react_to(Event::Replied { request: new, reply: reply("", vec![suggest("c2", "ls -a")]) });
	assert_eq!(agent.suggestion().map(|c| c.command.as_str()), Some("ls -a"));
}

#[test]
fn a_finished_command_from_before_is_ignored() {
	let mut agent = asking_about(&["git status"]);
	let (id, _) = ran(&agent.react_to(Event::Approve));

	assert_eq!(
		agent.react_to(Event::CommandFinished { id: RunId(id.0 + 100), outcome: exited(0, "") }),
		[]
	);

	assert!(running_command(&agent).is_some());
}

#[test]
fn broken_tool_calls_go_back_to_the_model_a_few_times() {
	let (mut agent, mut request) = asked("list files");
	let broken = || reply("", vec![call("c1", "read_file", "x")]);

	for _ in 1..MAX_INVALID_REPLIES_IN_A_ROW {
		let effects = agent.react_to(Event::Replied { request, reply: broken() });
		let (next, messages) = sent(&effects);

		assert!(
			tool_result(&messages, "c1").is_some_and(|r| r.contains("no tool named `read_file`"))
		);

		request = next;
	}

	let effects = agent.react_to(Event::Replied { request, reply: broken() });

	assert!(sends_nothing(&effects));
	assert!(effects.iter().any(|e| matches!(e, Effect::Show(Block::Error(_)))));
	assert!(is_idle(&agent));
	assert_well_formed(agent.messages());
}

#[test]
fn a_good_reply_resets_the_broken_call_count() {
	let (mut agent, request) = asked("list files");

	let (request, _) = sent(
		&agent
			.react_to(Event::Replied { request, reply: reply("", vec![call("c1", "nope", "x")]) }),
	);

	agent.react_to(Event::Replied { request, reply: reply("Use ls.", vec![]) });
	assert_eq!(agent.invalid_replies_in_a_row, 0);
}

#[test]
fn a_suggestion_with_a_look_around_skips_the_look_around() {
	let (mut agent, request) = asked("list files");

	let effects = agent.react_to(Event::Replied {
		request,
		reply: reply("", vec![look("c1", "ls"), suggest("c2", "ls -la")]),
	});

	assert!(runs_nothing(&effects));
	assert!(sends_nothing(&effects));
	assert!(is_idle(&agent));
	assert_eq!(tool_result(agent.messages(), "c1"), Some(TOOL_RESULT_ALREADY_SUGGESTED));
	assert_eq!(agent.suggestion().map(|c| c.command.as_str()), Some("ls -la"));
}

#[test]
fn only_the_first_suggestion_of_a_reply_counts() {
	let (mut agent, request) = asked("list files");

	agent.react_to(Event::Replied {
		request,
		reply: reply("", vec![suggest("c1", "ls"), suggest("c2", "ls -a")]),
	});

	assert_eq!(agent.suggestion().map(|c| c.command.as_str()), Some("ls"));
	assert_eq!(tool_result(agent.messages(), "c2"), Some(TOOL_RESULT_EXTRA_SUGGESTION));
}

#[test]
fn quitting_while_asking_leaves_a_valid_conversation() {
	let mut agent = asking_about(&["git status", "git log"]);
	let effects = agent.react_to(Event::Quit);

	assert_eq!(effects, [Effect::SaveConversation, Effect::Exit(None)]);
	assert_well_formed(agent.messages());
}

#[test]
fn quitting_while_running_stops_the_command() {
	let mut agent = asking_about(&["sleep 100"]);
	let (id, _) = ran(&agent.react_to(Event::Approve));

	assert_eq!(
		agent.react_to(Event::Quit),
		[Effect::StopCommand { id }, Effect::SaveConversation, Effect::Exit(None)]
	);
	assert_well_formed(agent.messages());
}

#[test]
fn quitting_while_waiting_drops_the_unanswered_question() {
	let (mut agent, _) = asked("list files");

	assert_eq!(agent.react_to(Event::Quit), [Effect::Exit(None)]);
	assert_eq!(agent.messages(), []);
}

#[test]
fn ids_never_repeat() {
	let mut agent = asking_about(&["a", "b"]);
	let (first, _) = ran(&agent.react_to(Event::Approve));

	agent.react_to(Event::CommandFinished { id: first, outcome: exited(0, "") });
	let (second, _) = ran(&agent.react_to(Event::Approve));
	assert_ne!(first, second);
}

#[test]
fn results_describe_how_a_command_ended() {
	let outcome = |status| Outcome { status, output: "out".to_owned() };
	assert_eq!(run_tool_result(&outcome(Status::Killed)), "Killed by a signal.\nout");

	assert_eq!(
		run_tool_result(&outcome(Status::TimedOut)),
		"Stopped after 60 seconds, unfinished.\nout"
	);

	assert_eq!(
		run_tool_result(&outcome(Status::FailedToStart("no shell".to_owned()))),
		"The command couldn't be started: no shell\nout"
	);
}

fn suggesting_for_piped_input(command: &str) -> Agent {
	let mut agent = Agent::new(Vec::new(), SuggestionUse::RunInPipeline);
	let (request, _) = sent(&agent.react_to(Event::Submit("uppercase it".to_owned())));

	agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("c1", command)]) });
	agent
}

#[test]
fn with_piped_input_tab_asks_before_handing_the_command_over() {
	let mut agent = suggesting_for_piped_input("tr a-z A-Z");

	assert_eq!(agent.react_to(Event::Insert), []);
	assert!(is_asking_to_run_in_pipeline(&agent));
	assert_eq!(asked_command(&agent), Some("tr a-z A-Z"));

	assert_eq!(agent.react_to(Event::Approve), [Effect::Exit(Some("tr a-z A-Z".to_owned()))]);
}

#[test]
fn with_piped_input_no_goes_back_to_the_conversation() {
	let mut agent = suggesting_for_piped_input("tr a-z A-Z");

	for answer in [Event::Decline, Event::Stop] {
		agent.react_to(Event::Insert);

		assert_eq!(agent.react_to(answer), []);
		assert!(is_idle(&agent));
		assert!(!is_asking_to_run_in_pipeline(&agent));
		assert_eq!(
			agent.suggestion().map(|suggestion| suggestion.command.as_str()),
			Some("tr a-z A-Z")
		);
	}
}

#[test]
fn with_piped_input_quitting_while_asking_hands_nothing_over() {
	let mut agent = suggesting_for_piped_input("tr a-z A-Z");

	agent.react_to(Event::Insert);
	assert_eq!(agent.react_to(Event::Quit), [Effect::Exit(None)]);
}

#[test]
fn without_piped_input_no_suggestion_awaits_approval() {
	let (mut agent, request) = asked("list files");

	agent.react_to(Event::Replied { request, reply: reply("", vec![suggest("c1", "ls")]) });
	agent.react_to(Event::Insert);
	assert!(!is_asking_to_run_in_pipeline(&agent));
}
