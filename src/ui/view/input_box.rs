use unicode_segmentation::UnicodeSegmentation as _;

use super::{DETAIL_INDENT, INDENT, PROMPT};
use crate::agent::Agent;
use crate::ui::Mode;
use crate::ui::input::Input;
use crate::ui::text::{self, Line, Span, Tone, span};

pub fn idle_hints(agent: &Agent, mode: Mode) -> Vec<&'static str> {
	let mut hints = vec!["enter send"];

	if agent.suggestion().is_some() {
		hints.push(match mode {
			Mode::Widget => "tab insert command",
			Mode::Pick => "tab print command",
			Mode::Fill { .. } => "tab run command",
		});
	}

	hints.push("esc quit");

	if !agent.messages().is_empty() {
		hints.push("ctrl+n new conversation");
	}

	hints
}

pub fn lines(
	input: &Input,
	agent: &Agent,
	mode: Mode,
	hints: &[&str],
	width: usize,
) -> (Vec<Line>, (usize, usize)) {
	let placeholder = match mode {
		_ if !agent.messages().is_empty() => "Ask a follow-up".to_owned(),
		Mode::Fill { input_bytes: Some(input_bytes) } => {
			format!("Ask about the piped input ({})", readable_size(input_bytes))
		}
		Mode::Widget | Mode::Pick | Mode::Fill { input_bytes: None } => {
			"Ask for a command".to_owned()
		}
	};

	let (mut lines, cursor) = input_lines(input, &placeholder, width);

	lines.push(vec![
		span(" ".repeat(DETAIL_INDENT), Tone::Plain),
		span(text::clipped(&hints.join(" ⋅ "), width.saturating_sub(DETAIL_INDENT)), Tone::Dim),
	]);

	(lines, cursor)
}

pub fn readable_size(bytes: usize) -> String {
	const KILOBYTE: usize = 1024;
	const MEGABYTE: usize = 1024 * KILOBYTE;

	let (unit_bytes, unit) = match bytes {
		..KILOBYTE => return format!("{bytes} B"),
		KILOBYTE..MEGABYTE => (KILOBYTE, "KB"),
		MEGABYTE.. => (MEGABYTE, "MB"),
	};

	let tenths = bytes.saturating_mul(10) / unit_bytes;
	format!("{}.{} {unit}", tenths / 10, tenths % 10)
}

fn input_lines(input: &Input, placeholder: &str, width: usize) -> (Vec<Line>, (usize, usize)) {
	let prompt = || vec![span(" ".repeat(INDENT), Tone::Plain), span(PROMPT, Tone::Accent)];

	if input.is_empty() {
		let mut line = prompt();

		line.push(span(text::clipped(placeholder, width.saturating_sub(DETAIL_INDENT)), Tone::Dim));
		return (vec![line], (0, DETAIL_INDENT));
	}

	let cursor_offset = input.before_cursor().len();
	let mut rows: Vec<String> = vec![String::new()];
	let mut column = DETAIL_INDENT;
	let mut cursor = None;

	for (index, grapheme) in input.text().grapheme_indices(true) {
		if index == cursor_offset {
			cursor = Some((rows.len() - 1, column));
		}

		if grapheme == "\n" {
			rows.push(String::new());
			column = DETAIL_INDENT;
			continue;
		}

		let grapheme_width = text::display_width(grapheme);

		if column + grapheme_width > width {
			rows.push(String::new());
			column = DETAIL_INDENT;
		}

		if let Some(row) = rows.last_mut() {
			row.push_str(grapheme);
		}

		column += grapheme_width;
	}

	let cursor = cursor.unwrap_or((rows.len() - 1, column));

	let lines = rows
		.into_iter()
		.enumerate()
		.map(|(index, row)| {
			let mut line = if index == 0 {
				prompt()
			} else {
				vec![span(" ".repeat(DETAIL_INDENT), Tone::Plain)]
			};

			line.push(Span { text: row, tone: Tone::Plain });
			line
		})
		.collect();

	(lines, cursor)
}
