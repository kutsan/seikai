mod approval_gate;
mod input;
mod terminal;
mod text;
mod view;

use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{Event as TerminalEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use self::approval_gate::ApprovalGate;
use self::input::Input;
#[cfg(test)]
pub use self::terminal::scripted;
use self::terminal::{Screen, Terminal};
use self::text::Line;
use crate::agent::{Activity, Agent, Block, Event, Proposal};

const TICK: Duration = Duration::from_millis(80);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
	On,
	Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
	Widget,
	Pick,
	Fill { input_bytes: Option<usize> },
}

#[derive(Debug)]
pub struct Handover {
	pub command: Option<String>,
	pub is_transcript_kept: bool,
}

#[derive(Debug)]
pub struct Interface {
	terminal: Box<dyn Terminal>,
	colors: Colors,
	mode: Mode,
	input: Input,
	pending_blocks: Vec<Block>,
	notice: Option<String>,
	running_output: String,
	approval_gate: ApprovalGate,
	busy_since: Instant,
	opened_at: Instant,
	spinner_frame: usize,
	needs_redraw: bool,
}

impl Interface {
	pub fn open(colors: Colors, mode: Mode, notice: Option<String>) -> Result<Self> {
		let screen = Screen::open(colors, mode)?;
		Ok(Self::with_terminal(Box::new(screen), colors, mode, notice))
	}

	fn with_terminal(
		terminal: Box<dyn Terminal>,
		colors: Colors,
		mode: Mode,
		notice: Option<String>,
	) -> Self {
		Self {
			terminal,
			colors,
			mode,
			input: Input::default(),
			pending_blocks: Vec::new(),
			notice,
			running_output: String::new(),
			approval_gate: ApprovalGate::default(),
			busy_since: Instant::now(),
			opened_at: Instant::now(),
			spinner_frame: 0,
			needs_redraw: true,
		}
	}

	pub fn draw(&mut self, agent: &Agent) -> Result<()> {
		if !self.needs_redraw {
			return Ok(());
		}

		let (columns, rows) = self.terminal.size();
		let width = columns.saturating_sub(1);
		let committed = self.take_committed_lines(width.max(view::MIN_WIDTH));

		let area = view::LiveArea {
			agent,
			input: &self.input,
			running_output: &self.running_output,
			notice: self.notice.as_deref(),
			busy_for: self.busy_since.elapsed(),
			spinner_frame: self.spinner_frame,
			colors: self.colors,
			mode: self.mode,
		};

		let live_frame = view::live_frame(&area, width, rows.saturating_sub(1));

		self.terminal.draw(&committed, &live_frame.lines, live_frame.cursor)?;
		self.approval_gate.on_drawn(
			asked_proposal(agent),
			live_frame.is_whole_command_shown,
			Instant::now(),
		);
		self.needs_redraw = false;
		Ok(())
	}

	pub fn next_event(&mut self, agent: &Agent) -> Result<Option<Event>> {
		let event = match self.terminal.next_event(TICK)? {
			Some(terminal_event) => self.on_terminal(terminal_event, agent),
			None => None,
		};

		self.advance_spinner(agent);
		Ok(event)
	}

	pub fn hand_over(mut self, command: Option<String>) -> Result<Handover> {
		let (columns, _) = self.terminal.size();
		let committed = self.take_committed_lines(columns.saturating_sub(1).max(view::MIN_WIDTH));

		self.terminal.draw(&committed, &[], None)?;
		Ok(Handover { command, is_transcript_kept: self.terminal.has_printed() })
	}

	pub fn show_block(&mut self, block: Block) {
		self.pending_blocks.push(block);
		self.notice = None;
		self.needs_redraw = true;
	}

	pub fn restore_draft(&mut self, draft: &str) {
		self.input.restore(draft);
		self.needs_redraw = true;
	}

	pub fn restart_busy_timer(&mut self) {
		self.busy_since = Instant::now();
	}

	pub fn show_running_output(&mut self, output: String) {
		self.running_output = output;
		self.needs_redraw = true;
	}

	pub fn request_redraw(&mut self) {
		self.needs_redraw = true;
	}

	fn take_committed_lines(&mut self, width: usize) -> Vec<Line> {
		let mut lines = Vec::new();

		for block in self.pending_blocks.drain(..) {
			lines.push(Line::new());
			lines.extend(view::block_lines(&block, width, self.colors));
		}

		lines
	}

	fn advance_spinner(&mut self, agent: &Agent) {
		if !matches!(agent.activity(), Activity::Replying(_) | Activity::Running(_)) {
			return;
		}

		let spinner_frame = self.opened_at.elapsed().as_millis() / TICK.as_millis();
		let spinner_frame = usize::try_from(spinner_frame).unwrap_or_default();

		if spinner_frame != self.spinner_frame {
			self.spinner_frame = spinner_frame;
			self.needs_redraw = true;
		}
	}

	fn on_terminal(&mut self, terminal_event: TerminalEvent, agent: &Agent) -> Option<Event> {
		let event = match terminal_event {
			TerminalEvent::Key(key) if key.kind != KeyEventKind::Release => self.on_key(key, agent),
			TerminalEvent::Paste(text) if asked_proposal(agent).is_none() => {
				self.input.paste(&text);
				None
			}
			TerminalEvent::Resize(..) => None,
			_ => return None,
		};

		self.needs_redraw = true;
		event
	}

	fn on_key(&mut self, key: KeyEvent, agent: &Agent) -> Option<Event> {
		let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
		let is_answer = self.approval_gate.admits_key(Instant::now());

		match agent.activity() {
			Activity::Asking { .. } => match key.code {
				KeyCode::Char('y' | 'Y')
					if !ctrl && is_answer && self.approval_gate.is_whole_command_shown() =>
				{
					Some(Event::Approve)
				}
				KeyCode::Char('n' | 'N') if !ctrl && is_answer => Some(Event::Decline),
				KeyCode::Esc => Some(Event::Decline),
				KeyCode::Char('c') if ctrl => Some(Event::Stop),
				_ => None,
			},
			Activity::Idle => match key.code {
				KeyCode::Enter if input::is_new_line_key(key) => self.edit_input(key),
				KeyCode::Enter if self.input.text().trim().is_empty() => None,
				KeyCode::Enter => Some(Event::Submit(self.input.take())),
				KeyCode::Tab => Some(Event::Insert),
				KeyCode::Esc => Some(Event::Quit),
				KeyCode::Char('c') if ctrl && !self.input.is_empty() => {
					self.input.clear();
					None
				}
				KeyCode::Char('c' | 'd') if ctrl && self.input.is_empty() => Some(Event::Quit),
				KeyCode::Char('n') if ctrl => Some(Event::NewConversation),
				_ => self.edit_input(key),
			},
			Activity::Replying(_) | Activity::Running(_) => match key.code {
				KeyCode::Esc => Some(Event::Decline),
				KeyCode::Char('c') if ctrl => Some(Event::Stop),
				KeyCode::Char('d' | 'n') if ctrl => None,
				_ => self.edit_input(key),
			},
		}
	}

	fn edit_input(&mut self, key: KeyEvent) -> Option<Event> {
		self.input.edit(key);
		None
	}
}

fn asked_proposal(agent: &Agent) -> Option<&Proposal> {
	match agent.activity() {
		Activity::Asking { proposal, .. } => Some(proposal),
		Activity::Idle | Activity::Replying(_) | Activity::Running(_) => None,
	}
}
