use super::{DETAIL_INDENT, INDENT};
use crate::agent::Proposal;
use crate::ui::Colors;
use crate::ui::text::{self, Line, Span, Tone, span};

pub fn answer_lines(answer: &str, width: usize, colors: Colors) -> Vec<Line> {
	text::styled_lines(answer, colors)
		.into_iter()
		.flat_map(|line| {
			let plain: String = line.iter().map(|span| span.text.as_str()).collect();
			let hanging = (INDENT + text::hanging_indent(&plain)).min(width / 2);
			let mut spans = vec![span(" ".repeat(INDENT), Tone::Plain)];

			spans.extend(line);
			text::wrapped_lines(&spans, width, hanging)
		})
		.collect()
}

pub fn command_lines(proposal: &Proposal, width: usize) -> Vec<Line> {
	let mut lines =
		marked_lines(span("$ ", Tone::Accent), &[span(&proposal.command, Tone::Command)], width);

	if let Some(description) = &proposal.description {
		lines.extend(indented_lines(&[span(description, Tone::Dim)], width, DETAIL_INDENT));
	}

	lines
}

pub fn output_tail_lines(output: &str, max_lines: usize, width: usize) -> Vec<Line> {
	let output_lines: Vec<&str> = output.trim_end().lines().collect();
	let skipped = output_lines.len().saturating_sub(max_lines);
	let room = width.saturating_sub(DETAIL_INDENT);
	let mut lines = Vec::new();

	if skipped > 0 {
		lines.push(detail_line(&format!("⋯ {skipped} more lines"), room));
	}

	lines.extend(output_lines.iter().skip(skipped).map(|line| detail_line(line, room)));
	lines
}

fn detail_line(line: &str, room: usize) -> Line {
	vec![span(" ".repeat(DETAIL_INDENT), Tone::Plain), span(text::clipped(line, room), Tone::Dim)]
}

pub fn marked_lines(mark: Span, spans: &[Span], width: usize) -> Vec<Line> {
	let mut marked_spans = vec![span(" ".repeat(INDENT), Tone::Plain), mark];

	marked_spans.extend_from_slice(spans);
	text::wrapped_lines(&marked_spans, width, DETAIL_INDENT)
}

pub fn indented_lines(spans: &[Span], width: usize, indent: usize) -> Vec<Line> {
	let mut indented_spans = vec![span(" ".repeat(indent), Tone::Plain)];

	indented_spans.extend_from_slice(spans);
	text::wrapped_lines(&indented_spans, width, indent)
}
