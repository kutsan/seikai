use std::time::{Duration, Instant};

use crate::agent::Proposal;

const PAUSE: Duration = Duration::from_millis(400);

#[derive(Debug, Default)]
pub struct ApprovalGate {
	question: Option<Question>,
	last_key_at: Option<Instant>,
}

#[derive(Debug)]
struct Question {
	proposal: Proposal,
	is_whole_command_shown: bool,
	shown_at: Instant,
}

impl ApprovalGate {
	pub fn on_drawn(
		&mut self,
		proposal: Option<&Proposal>,
		is_whole_command_shown: bool,
		now: Instant,
	) {
		let Some(proposal) = proposal else {
			self.question = None;
			return;
		};

		let is_same_question = self.question.as_ref().is_some_and(|question| {
			question.proposal == *proposal
				&& question.is_whole_command_shown == is_whole_command_shown
		});

		if !is_same_question {
			self.question = Some(Question {
				proposal: proposal.clone(),
				is_whole_command_shown,
				shown_at: now,
			});
		}
	}

	pub fn admits_key(&mut self, now: Instant) -> bool {
		let quiet_since =
			self.question.as_ref().map(|question| question.shown_at).max(self.last_key_at);
		self.last_key_at = Some(now);

		quiet_since.is_some_and(|since| now.saturating_duration_since(since) >= PAUSE)
	}

	pub fn is_whole_command_shown(&self) -> bool {
		self.question.as_ref().is_some_and(|question| question.is_whole_command_shown)
	}
}

#[cfg(test)]
mod tests {
	use serde_json::{Map, json};

	use super::*;
	use crate::agent::conversation::{Reply, ToolCall};
	use crate::agent::{Activity, Agent, Effect, Event, tools};

	fn proposals(commands: &[&str]) -> Vec<Proposal> {
		let mut agent = Agent::default();
		let request = agent
			.react_to(Event::Submit("why?".to_owned()))
			.into_iter()
			.find_map(|effect| match effect {
				Effect::RequestReply { request, .. } => Some(request),
				_ => None,
			})
			.unwrap();

		let tool_calls = commands
			.iter()
			.enumerate()
			.map(|(n, command)| ToolCall {
				id: format!("c{n}"),
				name: tools::LOOK_AROUND.to_owned(),
				arguments: json!({ "command": command }).to_string(),
				extra: Map::new(),
			})
			.collect();

		agent.react_to(Event::Replied {
			request,
			reply: Reply { content: String::new(), tool_calls },
		});

		let mut proposals = Vec::new();
		while let Activity::Asking { proposal, .. } = agent.activity() {
			proposals.push(proposal.clone());
			agent.react_to(Event::Decline);
		}
		proposals
	}

	fn after(start: Instant, millis: u64) -> Instant {
		start + Duration::from_millis(millis)
	}

	#[test]
	fn a_key_right_after_the_question_appears_doesnt_answer_it() {
		let start = Instant::now();
		let proposals = proposals(&["git status"]);
		let mut gate = ApprovalGate::default();

		gate.on_drawn(proposals.first(), true, start);

		assert!(!gate.admits_key(after(start, 100)));
		assert!(gate.admits_key(after(start, 600)));
	}

	#[test]
	fn keys_typed_without_a_pause_never_answer() {
		let start = Instant::now();
		let proposals = proposals(&["git status"]);
		let mut gate = ApprovalGate::default();

		gate.on_drawn(proposals.first(), true, start);

		for millis in (100..2000).step_by(150) {
			assert!(!gate.admits_key(after(start, millis)), "a key at {millis} ms");
		}
	}

	#[test]
	fn the_next_question_starts_the_pause_again() {
		let start = Instant::now();
		let proposals = proposals(&["git status", "git log -1"]);
		let mut gate = ApprovalGate::default();

		gate.on_drawn(proposals.first(), true, start);
		assert!(gate.admits_key(after(start, 1000)));

		gate.on_drawn(proposals.get(1), true, after(start, 1001));
		assert!(!gate.admits_key(after(start, 1100)));
	}

	#[test]
	fn the_whole_command_coming_into_view_starts_the_pause_again() {
		let start = Instant::now();
		let proposals = proposals(&["git status"]);
		let mut gate = ApprovalGate::default();

		gate.on_drawn(proposals.first(), false, start);
		assert!(!gate.is_whole_command_shown());

		gate.on_drawn(proposals.first(), true, after(start, 1000));
		assert!(gate.is_whole_command_shown());
		assert!(!gate.admits_key(after(start, 1100)));
	}

	#[test]
	fn without_a_question_no_key_answers() {
		let start = Instant::now();
		let mut gate = ApprovalGate::default();

		gate.on_drawn(None, false, start);

		assert!(!gate.admits_key(after(start, 1000)));
		assert!(!gate.is_whole_command_shown());
	}
}
