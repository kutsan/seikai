mod input_box;
mod lines;
mod question;
mod reply;
mod running;
mod transcript;

use std::time::Duration;

use self::lines::indented_lines;
pub use self::transcript::block_lines;
use super::input::Input;
use super::text::{Line, Tone, clipped_line, span};
use super::{Colors, Mode};
use crate::agent::{Activity, Agent};

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const PROMPT: &str = "» ";
const INDENT: usize = 2;
const DETAIL_INDENT: usize = 4;
pub const MIN_WIDTH: usize = 20;

#[derive(Debug)]
pub struct LiveArea<'a> {
	pub agent: &'a Agent,
	pub input: &'a Input,
	pub running_output: &'a str,
	pub notice: Option<&'a str>,
	pub busy_for: Duration,
	pub spinner_frame: usize,
	pub colors: Colors,
	pub mode: Mode,
}

#[derive(Debug)]
pub struct Frame {
	pub lines: Vec<Line>,
	pub cursor: Option<(usize, usize)>,
	pub is_whole_command_shown: bool,
}

pub fn live_frame(area: &LiveArea<'_>, screen_width: usize, height: usize) -> Frame {
	let agent = area.agent;
	let width = screen_width.max(MIN_WIDTH);
	let spinner = SPINNER.get(area.spinner_frame % SPINNER.len()).copied().unwrap_or_default();

	let mut lines: Vec<Line> = vec![Line::new()];

	if let Some(notice) = area.notice {
		lines.extend(indented_lines(&[span(notice, Tone::Dim)], width, INDENT));
		lines.push(Line::new());
	}

	let hints: Vec<&str> = match agent.activity() {
		Activity::Replying(pending) => {
			lines.extend(reply::lines(pending, spinner, area.busy_for, width, area.colors));
			reply::HINTS.to_vec()
		}
		Activity::Asking { proposal, question } => {
			let asked =
				question::lines(proposal, question, width, height.saturating_sub(lines.len()));
			lines.extend(asked.lines);

			let frame =
				Frame { lines, cursor: None, is_whole_command_shown: asked.is_whole_command_shown };
			return fitted_to_screen(frame, screen_width, height);
		}
		Activity::Running(proposal) => {
			lines.extend(running::lines(
				proposal,
				area.running_output,
				spinner,
				area.busy_for,
				width,
				height,
			));
			running::HINTS.to_vec()
		}
		Activity::Idle => input_box::idle_hints(agent, area.mode),
	};

	let (input_lines, (row, column)) =
		input_box::lines(area.input, agent, area.mode, &hints, width);
	let cursor = Some((lines.len() + row, column));

	lines.extend(input_lines);
	fitted_to_screen(Frame { lines, cursor, is_whole_command_shown: false }, screen_width, height)
}

fn fitted_to_screen(mut frame: Frame, width: usize, height: usize) -> Frame {
	let excess = frame.lines.len().saturating_sub(height.max(1));

	if excess > 0 {
		frame.lines.drain(..excess);
		frame.cursor = frame.cursor.map(|(row, column)| (row.saturating_sub(excess), column));
		frame.is_whole_command_shown = false;
	}

	let clipped_lines: Vec<Line> =
		frame.lines.iter().map(|line| clipped_line(line, width)).collect();

	if clipped_lines != frame.lines {
		frame.is_whole_command_shown = false;
	}

	frame.lines = clipped_lines;
	frame
}

#[cfg(test)]
mod tests;
