pub mod conversation;
pub mod outcome;
pub mod prompt;
pub mod tools;

use std::collections::{HashSet, VecDeque};

use self::conversation::{CONTEXT_BUDGET_BYTES, Message, Progress, Reply, ToolCall};
use self::outcome::{COMMAND_TIMEOUT, Outcome, Status};
use self::tools::ToolRequest;

const TOOL_RESULT_SHOWN: &str = "Shown to the user.";
const TOOL_RESULT_INSERTED: &str =
	"The user put this command on their command line, where they may edit and run it.";
const TOOL_RESULT_DECLINED: &str = "The user declined to run this command.";
const TOOL_RESULT_STOPPED: &str = "Not run: the user stopped this reply.";
const TOOL_RESULT_ALREADY_SUGGESTED: &str = "Not run: you suggested a command in the same reply.";
const TOOL_RESULT_EXTRA_SUGGESTION: &str =
	"Not shown: only one command can be suggested at a time.";

const MAX_INVALID_REPLIES_IN_A_ROW: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestId(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RunId(u64);

#[derive(Debug, Default)]
pub struct Agent {
	messages: Vec<Message>,
	phase: Phase,
	suggestion: Option<Proposal>,
	last_id: u64,
	invalid_replies_in_a_row: u8,
	suggestion_use: SuggestionUse,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionUse {
	#[default]
	HandOver,
	RunInPipeline,
}

#[derive(Debug, Clone, Copy)]
pub enum Activity<'a> {
	Idle,
	Replying(&'a PendingReply),
	Asking { proposal: &'a Proposal, question: Question },
	Running(&'a Proposal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
	LookAround,
	RunInPipeline,
}

#[derive(Debug, Default)]
enum Phase {
	#[default]
	Idle,
	AwaitingReply(PendingReply),
	AwaitingApproval {
		batch: Batch,
		proposal: Proposal,
	},
	AwaitingSuggestionApproval(Proposal),
	RunningCommand {
		batch: Batch,
		proposal: Proposal,
		id: RunId,
		should_end_reply: bool,
	},
}

#[derive(Debug)]
pub struct PendingReply {
	request: RequestId,
	pub streamed_text: String,
	pub is_thinking: bool,
	draft: Option<String>,
}

#[derive(Debug)]
struct Batch {
	assistant_message: Message,
	tool_results: Vec<(String, Option<String>)>,
	pending_proposals: VecDeque<Proposal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
	pub command: String,
	pub description: Option<String>,
	call_id: String,
}

impl Proposal {
	fn new(request: tools::CommandRequest, call_id: &str) -> Self {
		Self {
			command: request.command,
			description: request.description,
			call_id: call_id.to_owned(),
		}
	}
}

#[derive(Debug)]
pub enum Event {
	Submit(String),
	Progress { request: RequestId, progress: Progress },
	Replied { request: RequestId, reply: Reply },
	ReplyFailed { request: RequestId, error: String },
	Approve,
	Decline,
	Stop,
	CommandFinished { id: RunId, outcome: Outcome },
	Insert,
	NewConversation,
	Quit,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
	RequestReply { request: RequestId, messages: Vec<Message> },
	RunCommand { id: RunId, command: String },
	StopCommand { id: RunId },
	SaveConversation,
	Show(Block),
	RestoreDraft(String),
	Exit(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
	UserMessage(String),
	Answer(String),
	Suggestion(Proposal),
	Ran { command: String, outcome: Outcome },
	Declined { command: String },
	Notice(String),
	Error(String),
}

impl Agent {
	pub fn new(messages: Vec<Message>, suggestion_use: SuggestionUse) -> Self {
		Self { messages, suggestion_use, ..Self::default() }
	}

	pub fn messages(&self) -> &[Message] {
		&self.messages
	}

	pub fn suggestion(&self) -> Option<&Proposal> {
		self.suggestion.as_ref()
	}

	pub const fn activity(&self) -> Activity<'_> {
		match &self.phase {
			Phase::Idle => Activity::Idle,
			Phase::AwaitingReply(pending) => Activity::Replying(pending),
			Phase::AwaitingApproval { proposal, .. } => {
				Activity::Asking { proposal, question: Question::LookAround }
			}
			Phase::AwaitingSuggestionApproval(proposal) => {
				Activity::Asking { proposal, question: Question::RunInPipeline }
			}
			Phase::RunningCommand { proposal, .. } => Activity::Running(proposal),
		}
	}

	pub fn react_to(&mut self, event: Event) -> Vec<Effect> {
		let mut effects = Vec::new();
		let phase = std::mem::take(&mut self.phase);

		self.phase = self.next_phase(phase, event, &mut effects);
		effects
	}

	fn next_phase(&mut self, phase: Phase, event: Event, effects: &mut Vec<Effect>) -> Phase {
		match (phase, event) {
			(phase, Event::Quit) => self.quit(phase, effects),
			(Phase::Idle, Event::Submit(text)) => self.submit(&text, effects),
			(Phase::Idle, Event::Insert) => self.insert_suggestion(effects),
			(Phase::Idle, Event::NewConversation) => self.start_new_conversation(effects),

			(Phase::AwaitingReply(mut pending), Event::Progress { request, progress })
				if request == pending.request =>
			{
				match progress {
					Progress::Text(text) => pending.streamed_text.push_str(&text),
					Progress::Thinking => pending.is_thinking = true,
				}
				Phase::AwaitingReply(pending)
			}
			(Phase::AwaitingReply(pending), Event::Replied { request, reply })
				if request == pending.request =>
			{
				self.accept_reply(reply, effects)
			}
			(Phase::AwaitingReply(pending), Event::ReplyFailed { request, error })
				if request == pending.request =>
			{
				effects.push(Effect::Show(Block::Error(error)));
				self.withdraw_unanswered_message(pending, effects);
				Phase::Idle
			}
			(Phase::AwaitingReply(pending), Event::Decline | Event::Stop) => {
				effects.push(Effect::Show(Block::Notice("Cancelled.".to_owned())));
				self.withdraw_unanswered_message(pending, effects);
				Phase::Idle
			}

			(Phase::AwaitingApproval { batch, proposal }, Event::Approve) => {
				let id = RunId(self.new_id());

				effects.push(Effect::RunCommand { id, command: proposal.command.clone() });
				Phase::RunningCommand { batch, proposal, id, should_end_reply: false }
			}
			(Phase::AwaitingApproval { mut batch, proposal }, Event::Decline) => {
				batch.settle(&proposal.call_id, TOOL_RESULT_DECLINED);
				effects.push(Effect::Show(Block::Declined { command: proposal.command }));
				self.continue_batch(batch, effects)
			}
			(Phase::AwaitingApproval { batch, .. }, Event::Stop) => self.end_reply(batch, effects),

			(Phase::AwaitingSuggestionApproval(proposal), Event::Approve) => {
				effects.push(Effect::Exit(Some(proposal.command)));
				Phase::Idle
			}
			(Phase::AwaitingSuggestionApproval(_), Event::Decline | Event::Stop) => Phase::Idle,

			(
				Phase::RunningCommand { mut batch, proposal, id, should_end_reply },
				Event::CommandFinished { id: finished_id, outcome },
			) if id == finished_id => {
				batch.settle(&proposal.call_id, &run_tool_result(&outcome));
				effects.push(Effect::Show(Block::Ran { command: proposal.command, outcome }));

				if should_end_reply {
					self.end_reply(batch, effects)
				} else {
					self.continue_batch(batch, effects)
				}
			}
			(Phase::RunningCommand { batch, proposal, id, should_end_reply }, Event::Decline) => {
				effects.push(Effect::StopCommand { id });
				Phase::RunningCommand { batch, proposal, id, should_end_reply }
			}
			(Phase::RunningCommand { batch, proposal, id, .. }, Event::Stop) => {
				effects.push(Effect::StopCommand { id });
				Phase::RunningCommand { batch, proposal, id, should_end_reply: true }
			}

			(phase, _) => phase,
		}
	}

	fn submit(&mut self, text: &str, effects: &mut Vec<Effect>) -> Phase {
		let text = text.trim().to_owned();

		if text.is_empty() {
			return Phase::Idle;
		}

		self.messages.push(Message::User { content: text.clone() });
		effects.push(Effect::Show(Block::UserMessage(text.clone())));
		self.request_reply(Some(text), effects)
	}

	fn request_reply(&mut self, draft: Option<String>, effects: &mut Vec<Effect>) -> Phase {
		let request = RequestId(self.new_id());
		let messages = conversation::recent_turns(&self.messages, CONTEXT_BUDGET_BYTES).to_vec();

		effects.push(Effect::RequestReply { request, messages });
		Phase::AwaitingReply(PendingReply {
			request,
			streamed_text: String::new(),
			is_thinking: false,
			draft,
		})
	}

	fn accept_reply(&mut self, reply: Reply, effects: &mut Vec<Effect>) -> Phase {
		let content = reply.content.trim().to_owned();

		if !content.is_empty() {
			effects.push(Effect::Show(Block::Answer(content.clone())));
		}

		let tool_calls = self.with_unique_ids(reply.tool_calls);
		let tool_requests: Vec<(String, ToolRequest)> = tool_calls
			.iter()
			.map(|call| (call.id.clone(), tools::parse(&call.name, &call.arguments)))
			.collect();

		let assistant_message = Message::Assistant { content, tool_calls };

		if tool_requests.is_empty() {
			self.messages.push(assistant_message);
			self.invalid_replies_in_a_row = 0;
			effects.push(Effect::SaveConversation);
			return Phase::Idle;
		}

		let suggestion_index = tool_requests
			.iter()
			.position(|(_, request)| matches!(request, ToolRequest::Suggest(_)));

		let mut batch = Batch {
			assistant_message,
			tool_results: Vec::new(),
			pending_proposals: VecDeque::new(),
		};
		let mut has_invalid_call = false;

		for (index, (call_id, request)) in tool_requests.into_iter().enumerate() {
			let tool_result = match request {
				ToolRequest::Suggest(request) if Some(index) == suggestion_index => {
					let suggestion = Proposal::new(request, &call_id);

					effects.push(Effect::Show(Block::Suggestion(suggestion.clone())));
					self.suggestion = Some(suggestion);
					Some(TOOL_RESULT_SHOWN.to_owned())
				}
				ToolRequest::Suggest(_) => Some(TOOL_RESULT_EXTRA_SUGGESTION.to_owned()),
				ToolRequest::LookAround(_) if suggestion_index.is_some() => {
					Some(TOOL_RESULT_ALREADY_SUGGESTED.to_owned())
				}
				ToolRequest::LookAround(request) => {
					batch.pending_proposals.push_back(Proposal::new(request, &call_id));
					None
				}
				ToolRequest::Invalid(reason) => {
					has_invalid_call = true;
					Some(reason)
				}
			};
			batch.tool_results.push((call_id, tool_result));
		}

		if let Some(proposal) = batch.pending_proposals.pop_front() {
			self.invalid_replies_in_a_row = 0;
			return Phase::AwaitingApproval { batch, proposal };
		}

		self.record_batch(batch);
		effects.push(Effect::SaveConversation);

		if suggestion_index.is_some() || !has_invalid_call {
			self.invalid_replies_in_a_row = 0;
			return Phase::Idle;
		}

		self.invalid_replies_in_a_row += 1;
		if self.invalid_replies_in_a_row >= MAX_INVALID_REPLIES_IN_A_ROW {
			self.invalid_replies_in_a_row = 0;

			effects.push(Effect::Show(Block::Error(
				"the model keeps calling tools that don't exist or with broken arguments; try \
				 rephrasing, or a model with better tool calling"
					.to_owned(),
			)));

			return Phase::Idle;
		}

		self.request_reply(None, effects)
	}

	fn continue_batch(&mut self, mut batch: Batch, effects: &mut Vec<Effect>) -> Phase {
		if let Some(proposal) = batch.pending_proposals.pop_front() {
			return Phase::AwaitingApproval { batch, proposal };
		}

		self.record_batch(batch);
		effects.push(Effect::SaveConversation);
		self.request_reply(None, effects)
	}

	fn end_reply(&mut self, batch: Batch, effects: &mut Vec<Effect>) -> Phase {
		self.record_batch(batch);
		effects.push(Effect::SaveConversation);
		effects.push(Effect::Show(Block::Notice("Stopped.".to_owned())));
		Phase::Idle
	}

	fn with_unique_ids(&self, mut tool_calls: Vec<ToolCall>) -> Vec<ToolCall> {
		let mut used_ids: HashSet<String> = self
			.messages
			.iter()
			.filter_map(|message| match message {
				Message::Assistant { tool_calls, .. } => Some(tool_calls),
				_ => None,
			})
			.flatten()
			.map(|call| call.id.clone())
			.collect();

		for call in &mut tool_calls {
			if call.id.is_empty() || used_ids.contains(&call.id) {
				call.id = (0..=used_ids.len())
					.map(|number| format!("call_{number}"))
					.find(|id| !used_ids.contains(id))
					.unwrap_or_default();
			}
			used_ids.insert(call.id.clone());
		}

		tool_calls
	}

	fn record_batch(&mut self, batch: Batch) {
		self.messages.push(batch.assistant_message);
		for (tool_call_id, tool_result) in batch.tool_results {
			self.messages.push(Message::Tool {
				tool_call_id,
				content: tool_result.unwrap_or_else(|| TOOL_RESULT_STOPPED.to_owned()),
			});
		}
	}

	fn withdraw_unanswered_message(&mut self, pending: PendingReply, effects: &mut Vec<Effect>) {
		if let Some(draft) = pending.draft {
			self.drop_unanswered(&draft);
			effects.push(Effect::RestoreDraft(draft));
		}
	}

	fn drop_unanswered(&mut self, draft: &str) {
		if matches!(self.messages.last(), Some(Message::User { content }) if content == draft) {
			self.messages.pop();
		}
	}

	fn insert_suggestion(&mut self, effects: &mut Vec<Effect>) -> Phase {
		let Some(suggestion) = self.suggestion.clone() else { return Phase::Idle };

		match self.suggestion_use {
			SuggestionUse::RunInPipeline => Phase::AwaitingSuggestionApproval(suggestion),
			SuggestionUse::HandOver => self.hand_over(suggestion, effects),
		}
	}

	fn hand_over(&mut self, suggestion: Proposal, effects: &mut Vec<Effect>) -> Phase {
		let suggestion_result = self.messages.iter_mut().rev().find_map(|message| match message {
			Message::Tool { tool_call_id, content } if *tool_call_id == suggestion.call_id => {
				Some(content)
			}
			_ => None,
		});

		if let Some(content) = suggestion_result {
			TOOL_RESULT_INSERTED.clone_into(content);
		}

		effects.push(Effect::SaveConversation);
		effects.push(Effect::Exit(Some(suggestion.command)));
		Phase::Idle
	}

	fn start_new_conversation(&mut self, effects: &mut Vec<Effect>) -> Phase {
		self.messages.clear();
		self.suggestion = None;
		self.invalid_replies_in_a_row = 0;
		effects.push(Effect::SaveConversation);
		Phase::Idle
	}

	fn quit(&mut self, phase: Phase, effects: &mut Vec<Effect>) -> Phase {
		match phase {
			Phase::Idle | Phase::AwaitingSuggestionApproval(_) => {}
			Phase::AwaitingReply(pending) => {
				if let Some(draft) = &pending.draft {
					self.drop_unanswered(draft);
				}
			}
			Phase::AwaitingApproval { batch, .. } => {
				self.record_batch(batch);
				effects.push(Effect::SaveConversation);
			}
			Phase::RunningCommand { batch, id, .. } => {
				effects.push(Effect::StopCommand { id });
				self.record_batch(batch);
				effects.push(Effect::SaveConversation);
			}
		}

		effects.push(Effect::Exit(None));
		Phase::Idle
	}

	fn new_id(&mut self) -> u64 {
		self.last_id += 1;
		self.last_id
	}
}

impl Batch {
	fn settle(&mut self, call_id: &str, tool_result: &str) {
		if let Some((_, slot)) = self.tool_results.iter_mut().find(|(id, _)| id == call_id) {
			*slot = Some(tool_result.to_owned());
		}
	}
}

fn run_tool_result(outcome: &Outcome) -> String {
	let status = match &outcome.status {
		Status::Exited(code) => format!("Exit status {code}."),
		Status::Killed => "Killed by a signal.".to_owned(),
		Status::TimedOut => {
			format!("Stopped after {} seconds, unfinished.", COMMAND_TIMEOUT.as_secs())
		}
		Status::StoppedByUser => "The user stopped the command before it finished.".to_owned(),
		Status::FailedToStart(reason) => format!("The command couldn't be started: {reason}"),
	};
	if outcome.output.is_empty() {
		format!("{status}\n(no output)")
	} else {
		format!("{status}\n{}", outcome.output)
	}
}

#[cfg(test)]
mod tests;
