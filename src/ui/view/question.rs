use super::lines::{command_lines, indented_lines};
use super::{DETAIL_INDENT, INDENT};
use crate::agent::{Proposal, Question};
use crate::ui::text::{Line, Tone, span};

pub struct QuestionLines {
	pub lines: Vec<Line>,
	pub is_whole_command_shown: bool,
}

pub fn lines(proposal: &Proposal, question: Question, width: usize, rows: usize) -> QuestionLines {
	let title = match question {
		Question::LookAround => "Run this command to look around?",
		Question::RunOnInput => "Run this command on the piped input?",
	};
	let mut lines = indented_lines(&[span(title, Tone::Bold)], width, INDENT);
	let command = command_lines(proposal, width);

	let is_whole_command_shown = lines.len() + command.len() + 2 <= rows;

	if is_whole_command_shown {
		lines.extend(command);
	} else {
		let shown_rows = rows.saturating_sub(lines.len() + 3);
		let hidden_rows = command.len().saturating_sub(shown_rows);
		let hidden_note = if hidden_rows == 1 {
			"⋯ 1 more line".to_owned()
		} else {
			format!("⋯ {hidden_rows} more lines")
		};

		lines.extend(command.into_iter().take(shown_rows));
		lines.extend(indented_lines(&[span(hidden_note, Tone::Dim)], width, DETAIL_INDENT));
	}

	lines.push(Line::new());
	lines.push(hints(is_whole_command_shown));

	QuestionLines { lines, is_whole_command_shown }
}

fn hints(is_whole_command_shown: bool) -> Line {
	let indent = span(" ".repeat(INDENT), Tone::Plain);

	if is_whole_command_shown {
		vec![
			indent,
			span("y", Tone::Accent),
			span(" run ⋅ ", Tone::Dim),
			span("n", Tone::Accent),
			span(" don't run", Tone::Dim),
		]
	} else {
		vec![
			indent,
			span("n", Tone::Accent),
			span(" don't run ⋅ make the terminal taller to see all of it", Tone::Dim),
		]
	}
}
