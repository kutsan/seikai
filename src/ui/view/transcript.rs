use super::lines::{answer_lines, command_lines, indented_lines, marked_lines, output_tail_lines};
use super::{DETAIL_INDENT, INDENT, PROMPT};
use crate::agent::Block;
use crate::agent::outcome::{COMMAND_TIMEOUT, Outcome, Status};
use crate::ui::Colors;
use crate::ui::text::{Line, Tone, span};

const OUTPUT_LINES_KEPT: usize = 5;

pub fn block_lines(block: &Block, width: usize, colors: Colors) -> Vec<Line> {
	match block {
		Block::UserMessage(message) => {
			marked_lines(span(PROMPT, Tone::Accent), &[span(message, Tone::Bold)], width)
		}
		Block::Answer(answer) => answer_lines(answer, width, colors),
		Block::Suggestion(command) => command_lines(command, width),
		Block::Ran { command, outcome } => ran_lines(command, outcome, width),
		Block::Declined { command } => marked_lines(
			span("✗ ", Tone::Dim),
			&[span("Not run: ", Tone::Dim), span(command, Tone::Dim)],
			width,
		),
		Block::Notice(notice) => indented_lines(&[span(notice, Tone::Dim)], width, INDENT),
		Block::Error(error) => {
			indented_lines(&[span("Error: ", Tone::Error), span(error, Tone::Error)], width, INDENT)
		}
	}
}

fn ran_lines(command: &str, outcome: &Outcome, width: usize) -> Vec<Line> {
	let status = match &outcome.status {
		Status::Exited(0) => None,
		Status::Exited(code) => Some(format!("exit status {code}")),
		Status::Killed => Some("killed by a signal".to_owned()),
		Status::TimedOut => Some(format!("stopped after {} seconds", COMMAND_TIMEOUT.as_secs())),
		Status::StoppedByUser => Some("stopped".to_owned()),
		Status::FailedToStart(reason) => Some(format!("couldn't start: {reason}")),
	};

	let mark = if status.is_none() { "✓ " } else { "✗ " };

	let mut lines = marked_lines(
		span(mark, Tone::Dim),
		&[span("Ran: ", Tone::Dim), span(command, Tone::Dim)],
		width,
	);

	if let Some(status) = status {
		lines.extend(indented_lines(&[span(status, Tone::Error)], width, DETAIL_INDENT));
	}

	lines.extend(output_tail_lines(&outcome.output, OUTPUT_LINES_KEPT, width));
	lines
}
