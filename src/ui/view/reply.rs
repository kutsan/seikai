use std::time::Duration;

use super::INDENT;
use super::lines::answer_lines;
use crate::agent::PendingReply;
use crate::ui::Colors;
use crate::ui::text::{Line, Tone, span};

pub const HINTS: [&str; 1] = ["esc cancel"];

pub fn lines(
	pending: &PendingReply,
	spinner: &str,
	busy_for: Duration,
	width: usize,
	colors: Colors,
) -> Vec<Line> {
	let mut lines = Vec::new();
	let streamed = pending.streamed_text.trim();

	if !streamed.is_empty() {
		lines.extend(answer_lines(streamed, width, colors));
		lines.push(Line::new());
	}

	let status = if !streamed.is_empty() {
		"Writing"
	} else if pending.is_thinking {
		"Thinking"
	} else {
		"Waiting for the reply"
	};

	lines.push(vec![
		span(" ".repeat(INDENT), Tone::Plain),
		span(format!("{spinner} "), Tone::Accent),
		span(format!("{status} ⋅ {}s", busy_for.as_secs()), Tone::Dim),
	]);

	lines.push(Line::new());
	lines
}
