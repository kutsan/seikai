use unicode_segmentation::UnicodeSegmentation as _;

use super::{Line, Span, Tone, display_width};

pub fn wrapped_lines(spans: &[Span], width: usize, indent: usize) -> Vec<Line> {
	let width = width.max(indent + 1);

	let mut wrapper = LineWrapper {
		width,
		indent,
		lines: Vec::new(),
		line: Vec::new(),
		used_width: 0,
		text_start: 0,
		pending_space_tones: Vec::new(),
		has_just_wrapped: false,
	};

	for span in spans {
		for piece in words_and_spaces(&span.text) {
			match piece {
				"\n" => wrapper.break_line(),
				" " => wrapper.add_space(span.tone),
				word => wrapper.add_word(word, span.tone),
			}
		}
	}

	wrapper.lines.push(wrapper.line);
	wrapper.lines
}

fn words_and_spaces(text: &str) -> impl Iterator<Item = &str> {
	text.split_word_bounds().flat_map(|piece| {
		let split: Vec<&str> = if piece.chars().all(|c| c == ' ') && piece.len() > 1 {
			piece.split_inclusive(' ').collect()
		} else {
			vec![piece]
		};
		split
	})
}

struct LineWrapper {
	width: usize,
	indent: usize,
	lines: Vec<Line>,
	line: Line,
	used_width: usize,
	text_start: usize,
	pending_space_tones: Vec<Tone>,
	has_just_wrapped: bool,
}

impl LineWrapper {
	fn break_line(&mut self) {
		self.end_line();
		self.has_just_wrapped = false;
	}

	fn wrap_line(&mut self) {
		self.end_line();
		self.has_just_wrapped = true;
	}

	fn end_line(&mut self) {
		self.lines.push(std::mem::take(&mut self.line));
		self.line.push(Span { text: " ".repeat(self.indent), tone: Tone::Plain });
		self.used_width = self.indent;
		self.text_start = self.indent;
		self.pending_space_tones.clear();
	}

	fn add_space(&mut self, tone: Tone) {
		if !self.has_just_wrapped {
			self.pending_space_tones.push(tone);
		}
	}

	fn add_word(&mut self, word: &str, tone: Tone) {
		let word_width = display_width(word);
		let has_text = self.used_width > self.text_start;

		if has_text && self.used_width + self.pending_space_tones.len() + word_width > self.width {
			self.wrap_line();
		}

		for tone in std::mem::take(&mut self.pending_space_tones) {
			if self.used_width >= self.width {
				self.wrap_line();
				break;
			}
			self.push_text(" ", tone);
		}

		self.has_just_wrapped = false;

		if self.used_width + word_width <= self.width {
			self.push_text(word, tone);
			return;
		}

		for grapheme in word.graphemes(true) {
			if self.used_width + display_width(grapheme) > self.width
				&& self.used_width > self.text_start
			{
				self.end_line();
			}
			self.push_text(grapheme, tone);
		}
	}

	fn push_text(&mut self, text: &str, tone: Tone) {
		self.used_width += display_width(text);
		match self.line.last_mut() {
			Some(last) if last.tone == tone => last.text.push_str(text),
			_ => self.line.push(Span { text: text.to_owned(), tone }),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::ui::Colors;
	use crate::ui::text::{plain_lines, span, styled_lines};

	#[test]
	fn wraps_at_spaces_within_the_width() {
		let lines = wrapped_lines(&[span("the quick brown fox jumps", Tone::Plain)], 10, 0);
		assert_eq!(plain_lines(&lines), ["the quick", "brown fox", "jumps"]);
	}

	#[test]
	fn continuation_lines_are_indented() {
		let lines = wrapped_lines(
			&[span("» ", Tone::Accent), span("list all the files", Tone::Plain)],
			12,
			2,
		);
		assert_eq!(plain_lines(&lines), ["» list all", "  the files"]);
	}

	#[test]
	fn long_words_break_anywhere() {
		let lines = wrapped_lines(&[span("abcdefghij", Tone::Plain)], 4, 0);
		assert_eq!(plain_lines(&lines), ["abcd", "efgh", "ij"]);
	}

	#[test]
	fn newlines_start_new_lines() {
		let lines = wrapped_lines(&[span("a\nb", Tone::Plain)], 10, 2);
		assert_eq!(plain_lines(&lines), ["a", "  b"]);
	}

	#[test]
	fn wide_characters_count_double() {
		let lines = wrapped_lines(&[span("日本語 テキスト", Tone::Plain)], 8, 0);
		for line in plain_lines(&lines) {
			assert!(display_width(&line) <= 8, "{line}");
		}
	}

	#[test]
	fn no_line_is_wider_than_asked() {
		let text = "Use `find . -type f -size +100M -exec ls -lh {} +` to list them with sizes.";
		let spans = styled_lines(text, Colors::On).concat();

		for width_limit in 5..40 {
			for line in plain_lines(&wrapped_lines(&spans, width_limit, 2)) {
				assert!(display_width(&line) <= width_limit, "{width_limit}: {line:?}");
			}
		}
	}
}
