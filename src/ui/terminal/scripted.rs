use std::collections::VecDeque;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

use super::Terminal;
use crate::ui::text::{Line, plain_lines};
use crate::ui::{Colors, Interface, Mode};

const SIZE: (usize, usize) = (80, 24);

const STEP_DEADLINE: Duration = Duration::from_secs(10);

const IDLE_WAIT: Duration = Duration::from_millis(5);

#[derive(Debug, Clone, Copy)]
pub enum Step {
	Type(&'static str),
	Press(KeyCode),
	Ctrl(char),
	WaitFor(&'static str),
	Pause(Duration),
}

#[derive(Debug)]
enum Action {
	Key(KeyEvent),
	WaitFor(&'static str),
	Pause(Duration),
}

#[derive(Debug)]
struct ScriptedTerminal {
	actions: VecDeque<Action>,
	action_started_at: Instant,
	transcript: Vec<String>,
	live: Vec<String>,
}

impl Interface {
	pub fn scripted(steps: &[Step], mode: Mode) -> Self {
		let terminal = ScriptedTerminal {
			actions: steps.iter().flat_map(|step| actions(*step)).collect(),
			action_started_at: Instant::now(),
			transcript: Vec::new(),
			live: Vec::new(),
		};

		Self::with_terminal(Box::new(terminal), Colors::Off, mode, None)
	}
}

fn actions(step: Step) -> Vec<Action> {
	match step {
		Step::Type(text) => {
			text.chars().map(|c| Action::Key(KeyEvent::from(KeyCode::Char(c)))).collect()
		}
		Step::Press(code) => vec![Action::Key(KeyEvent::from(code))],
		Step::Ctrl(c) => {
			vec![Action::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))]
		}
		Step::WaitFor(text) => vec![Action::WaitFor(text)],
		Step::Pause(duration) => vec![Action::Pause(duration)],
	}
}

impl ScriptedTerminal {
	fn finish_action(&mut self) {
		self.actions.pop_front();
		self.action_started_at = Instant::now();
	}

	fn screen_text(&self) -> String {
		self.transcript.iter().chain(&self.live).cloned().collect::<Vec<_>>().join("\n")
	}

	fn wait(&self, waiting_for: &str) {
		assert!(
			self.action_started_at.elapsed() < STEP_DEADLINE,
			"gave up {waiting_for}; the screen shows:\n{}",
			self.screen_text()
		);
		thread::sleep(IDLE_WAIT);
	}
}

impl Drop for ScriptedTerminal {
	fn drop(&mut self) {
		if !thread::panicking() {
			assert!(
				self.actions.is_empty(),
				"the session ended before the script did, at {:?}; the screen shows:\n{}",
				self.actions.front(),
				self.screen_text()
			);
		}
	}
}

impl Terminal for ScriptedTerminal {
	fn size(&self) -> (usize, usize) {
		SIZE
	}

	fn next_event(&mut self, _timeout: Duration) -> io::Result<Option<Event>> {
		loop {
			match self.actions.front() {
				None => {
					self.wait("waiting for the session to end after the last step");
					return Ok(None);
				}
				Some(Action::Key(key)) => {
					let key = *key;
					self.finish_action();
					return Ok(Some(Event::Key(key)));
				}
				Some(Action::WaitFor(text)) if self.screen_text().contains(text) => {
					self.finish_action();
				}
				Some(Action::WaitFor(text)) => {
					self.wait(&format!("waiting for {text:?}"));
					return Ok(None);
				}
				Some(Action::Pause(duration)) if self.action_started_at.elapsed() >= *duration => {
					self.finish_action();
				}
				Some(Action::Pause(_)) => {
					thread::sleep(IDLE_WAIT);
					return Ok(None);
				}
			}
		}
	}

	fn draw(
		&mut self,
		committed: &[Line],
		live: &[Line],
		_cursor: Option<(usize, usize)>,
	) -> io::Result<()> {
		self.transcript.extend(plain_lines(committed));
		self.live = plain_lines(live);
		Ok(())
	}

	fn has_printed(&self) -> bool {
		!self.transcript.is_empty()
	}
}
