mod markdown;
mod wrap;

use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

pub use self::markdown::{hanging_indent, styled_lines};
pub use self::wrap::wrapped_lines;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
	Plain,
	Dim,
	Bold,
	Accent,
	Command,
	Code,
	Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
	pub text: String,
	pub tone: Tone,
}

pub type Line = Vec<Span>;

pub fn span(text: impl Into<String>, tone: Tone) -> Span {
	Span { text: printable(&text.into()), tone }
}

pub fn printable(text: &str) -> String {
	text.chars()
		.filter_map(|c| match c {
			'\t' => Some(' '),
			'\n' => Some('\n'),
			c if c.is_control() => None,
			c => Some(c),
		})
		.collect()
}

pub fn display_width(text: &str) -> usize {
	text.width()
}

pub fn clipped(text: &str, width: usize) -> String {
	if display_width(text) <= width {
		return text.to_owned();
	}

	let mut clipped = String::new();
	let mut used_width = 0;

	for grapheme in text.graphemes(true) {
		let grapheme_width = display_width(grapheme);

		if used_width + grapheme_width + 1 > width {
			break;
		}

		clipped.push_str(grapheme);
		used_width += grapheme_width;
	}

	clipped.push('⋯');
	clipped
}

pub fn clipped_line(line: &Line, width: usize) -> Line {
	let line_width: usize = line.iter().map(|span| display_width(&span.text)).sum();

	if line_width <= width {
		return line.clone();
	}

	let mut room = width.saturating_sub(1);
	let mut clipped_spans = Line::new();

	'spans: for span in line {
		let mut kept = Span { text: String::new(), tone: span.tone };

		for grapheme in span.text.graphemes(true) {
			let grapheme_width = display_width(grapheme);

			if grapheme_width > room {
				clipped_spans.push(kept);
				break 'spans;
			}

			kept.text.push_str(grapheme);
			room -= grapheme_width;
		}

		clipped_spans.push(kept);
	}

	if width > 0 {
		clipped_spans.push(Span { text: "⋯".to_owned(), tone: Tone::Dim });
	}

	clipped_spans
}

#[cfg(test)]
pub fn plain_lines(lines: &[Line]) -> Vec<String> {
	lines.iter().map(|line| line.iter().map(|s| s.text.as_str()).collect()).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn control_characters_never_reach_the_terminal() {
		assert_eq!(printable("a\u{1b}[2Jb\u{7}\tc\nd"), "a[2Jb c\nd");
		assert_eq!(span("\u{1b}]0;x\u{7}", Tone::Plain).text, "]0;x");
	}

	#[test]
	fn a_clipped_line_keeps_its_tones_and_marks_the_cut() {
		let line = vec![span("$ ", Tone::Accent), span("git status", Tone::Command)];

		assert_eq!(clipped_line(&line, 12), line);

		let clipped = clipped_line(&line, 6);
		assert_eq!(plain_lines(std::slice::from_ref(&clipped)), ["$ git⋯"]);
		assert_eq!(clipped.get(1).map(|span| span.tone), Some(Tone::Command));
	}

	#[test]
	fn clipping_marks_the_cut() {
		assert_eq!(clipped("short", 10), "short");
		assert_eq!(clipped("a long line of output", 8), "a long ⋯");
	}
}
