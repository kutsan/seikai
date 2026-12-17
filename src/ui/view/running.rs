use std::time::Duration;

use super::lines::output_tail_lines;
use super::{DETAIL_INDENT, INDENT};
use crate::agent::Proposal;
use crate::ui::text::{self, Line, Tone, span};

pub const HINTS: [&str; 2] = ["esc stop", "ctrl+c stop and end the reply"];

const MAX_RUNNING_OUTPUT_LINES: usize = 8;

pub fn lines(
	proposal: &Proposal,
	running_output: &str,
	spinner: &str,
	busy_for: Duration,
	width: usize,
	height: usize,
) -> Vec<Line> {
	let running_label = "Running: ";
	let elapsed_label = format!(" ⋅ {}s", busy_for.as_secs());
	let command_width = width.saturating_sub(
		DETAIL_INDENT + text::display_width(running_label) + text::display_width(&elapsed_label),
	);

	let mut lines = vec![vec![
		span(" ".repeat(INDENT), Tone::Plain),
		span(format!("{spinner} "), Tone::Accent),
		span(running_label, Tone::Dim),
		span(
			text::clipped(&clipped_to_first_line(&proposal.command), command_width),
			Tone::Command,
		),
		span(elapsed_label, Tone::Dim),
	]];

	lines.extend(output_tail_lines(
		running_output,
		(height / 3).clamp(1, MAX_RUNNING_OUTPUT_LINES),
		width,
	));

	lines.push(Line::new());
	lines
}

fn clipped_to_first_line(command: &str) -> String {
	let mut lines = command.lines();
	let first = lines.next().unwrap_or_default();

	if lines.next().is_some() { format!("{first} ⋯") } else { first.to_owned() }
}
