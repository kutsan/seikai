use std::collections::HashMap;
use std::ffi::OsString;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::SystemTime;

use anyhow::Result;

use crate::agent::conversation::Message;
use crate::agent::outcome::{COMMAND_TIMEOUT, Outcome, Status};
use crate::agent::{Activity, Agent, Block, Effect, Event, RequestId, RunId};
use crate::providers::Provider;
use crate::runner;
use crate::store::ConversationFile;
use crate::ui::{Handover, Interface};

#[derive(Debug)]
pub struct Setup {
	pub interface: Interface,
	pub provider: Box<dyn Provider>,
	pub system_prompt: String,
	pub look_around_shell: OsString,
	pub conversation_file: Option<ConversationFile>,
}

enum Update {
	Event(Event),
	Output { id: RunId, text: String },
}

pub fn run(agent: Agent, setup: Setup) -> Result<Handover> {
	let (update_sender, updates) = mpsc::channel();

	let runtime = Runtime {
		agent,
		interface: setup.interface,
		update_sender,
		provider: Arc::from(setup.provider),
		system_prompt: Arc::from(setup.system_prompt),
		look_around_shell: setup.look_around_shell,
		conversation_file: setup.conversation_file,
		is_reply_cancelled: None,
		stop_senders_by_run: HashMap::new(),
		shown_output_run: None,
		is_save_failure_shown: false,
		exit_request: None,
	};

	runtime.run(&updates)
}

struct Runtime {
	agent: Agent,
	interface: Interface,
	update_sender: Sender<Update>,
	provider: Arc<dyn Provider>,
	system_prompt: Arc<str>,
	look_around_shell: OsString,
	conversation_file: Option<ConversationFile>,
	is_reply_cancelled: Option<Arc<AtomicBool>>,
	stop_senders_by_run: HashMap<RunId, Sender<()>>,
	shown_output_run: Option<RunId>,
	is_save_failure_shown: bool,
	exit_request: Option<ExitRequest>,
}

struct ExitRequest {
	command: Option<String>,
}

impl Runtime {
	fn run(mut self, updates: &Receiver<Update>) -> Result<Handover> {
		loop {
			if let Some(exit_request) = self.exit_request.take() {
				return self.interface.hand_over(exit_request.command);
			}

			self.interface.draw(&self.agent)?;

			if let Some(event) = self.interface.next_event(&self.agent)? {
				self.dispatch(event);
			}

			while let Ok(update) = updates.try_recv() {
				self.on_update(update);
			}
		}
	}

	fn on_update(&mut self, update: Update) {
		match update {
			Update::Event(event) => {
				if let Event::CommandFinished { id, .. } = &event {
					self.stop_senders_by_run.remove(id);
				}
				self.dispatch(event);
			}
			Update::Output { id, text } => {
				if self.shown_output_run == Some(id) {
					self.interface.show_running_output(text);
				}
			}
		}
		self.interface.request_redraw();
	}

	fn dispatch(&mut self, event: Event) {
		let effects = self.agent.react_to(event);

		for effect in effects {
			match effect {
				Effect::RequestReply { request, messages } => self.request_reply(request, messages),
				Effect::RunCommand { id, command } => self.run_command(id, command),
				Effect::StopCommand { id } => self.stop_command(id),
				Effect::SaveConversation => self.save_conversation(),
				Effect::Show(block) => self.interface.show_block(block),
				Effect::RestoreDraft(draft) => self.interface.restore_draft(&draft),
				Effect::Exit(command) => self.exit_request = Some(ExitRequest { command }),
			}
		}

		if !matches!(self.agent.activity(), Activity::Replying(_)) {
			self.cancel_reply();
		}
	}

	fn request_reply(&mut self, request: RequestId, messages: Vec<Message>) {
		self.cancel_reply();
		let is_cancelled = Arc::new(AtomicBool::new(false));

		self.is_reply_cancelled = Some(Arc::clone(&is_cancelled));
		self.interface.restart_busy_timer();

		let provider = Arc::clone(&self.provider);
		let system_prompt = Arc::clone(&self.system_prompt);
		let update_sender = self.update_sender.clone();

		let spawned = thread::Builder::new().name("reply".to_owned()).spawn(move || {
			let fetched = provider.fetch_reply(&system_prompt, &messages, &mut |progress| {
				let update = Update::Event(Event::Progress { request, progress });
				if is_cancelled.load(Ordering::Relaxed) || update_sender.send(update).is_err() {
					ControlFlow::Break(())
				} else {
					ControlFlow::Continue(())
				}
			});

			let event = match fetched {
				Ok(reply) => Event::Replied { request, reply },
				Err(error) => Event::ReplyFailed { request, error },
			};

			send_update(&update_sender, Update::Event(event));
		});

		if let Err(err) = spawned {
			self.dispatch(Event::ReplyFailed {
				request,
				error: format!("couldn't start the request: {err}"),
			});
		}
	}

	fn cancel_reply(&mut self) {
		if let Some(is_cancelled) = self.is_reply_cancelled.take() {
			is_cancelled.store(true, Ordering::Relaxed);
		}
	}

	fn run_command(&mut self, id: RunId, command: String) {
		let (stop_sender, stop_requests) = mpsc::channel();

		self.stop_senders_by_run.insert(id, stop_sender);
		self.shown_output_run = Some(id);
		self.interface.show_running_output(String::new());
		self.interface.restart_busy_timer();

		let shell = self.look_around_shell.clone();
		let update_sender = self.update_sender.clone();

		let spawned = thread::Builder::new().name("command".to_owned()).spawn(move || {
			let outcome =
				runner::run(&shell, &command, COMMAND_TIMEOUT, &stop_requests, &mut |text| {
					send_update(&update_sender, Update::Output { id, text: text.to_owned() });
				});
			send_update(&update_sender, Update::Event(Event::CommandFinished { id, outcome }));
		});

		if let Err(err) = spawned {
			let outcome =
				Outcome { status: Status::FailedToStart(err.to_string()), output: String::new() };

			self.stop_senders_by_run.remove(&id);
			self.dispatch(Event::CommandFinished { id, outcome });
		}
	}

	fn stop_command(&self, id: RunId) {
		if let Some(stop_sender) = self.stop_senders_by_run.get(&id)
			&& stop_sender.send(()).is_err()
		{
			log::debug!("command {id:?} had already finished when asked to stop");
		}
	}

	fn save_conversation(&mut self) {
		let Some(conversation_file) = &self.conversation_file else { return };
		if let Err(err) = conversation_file.save(self.agent.messages(), SystemTime::now()) {
			log::warn!("saving the conversation: {err:#}");
			if !self.is_save_failure_shown {
				self.is_save_failure_shown = true;
				let error = format!("couldn't save the conversation: {err:#}");
				self.interface.show_block(Block::Error(error));
			}
		}
	}
}

fn send_update(update_sender: &Sender<Update>, update: Update) {
	if update_sender.send(update).is_err() {
		log::debug!("the interface closed before an update arrived");
	}
}

#[cfg(test)]
mod tests;
