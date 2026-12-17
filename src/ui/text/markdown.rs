use super::{Line, Tone, display_width, span};
use crate::ui::Colors;

pub fn styled_lines(text: &str, colors: Colors) -> Vec<Line> {
	let mut lines = Vec::new();
	let mut is_in_code_fence = false;

	for line in text.lines() {
		if line.trim_start().starts_with("```") {
			is_in_code_fence = !is_in_code_fence;
			continue;
		}

		if is_in_code_fence {
			lines.push(vec![span(line, Tone::Code)]);
			continue;
		}

		let mut spans = Vec::new();

		for (part, is_inline_code) in line.split('`').zip([false, true].into_iter().cycle()) {
			if is_inline_code {
				let code = match colors {
					Colors::On => part.to_owned(),
					Colors::Off => format!("`{part}`"),
				};
				spans.push(span(code, Tone::Code));
			} else {
				for (piece, is_bold) in part.split("**").zip([false, true].into_iter().cycle()) {
					if !piece.is_empty() {
						spans.push(span(piece, if is_bold { Tone::Bold } else { Tone::Plain }));
					}
				}
			}
		}

		lines.push(spans);
	}

	lines
}

pub fn hanging_indent(line: &str) -> usize {
	let content = line.trim_start_matches(' ');
	let leading_spaces = line.len() - content.len();

	if let Some(bullet) =
		["- ", "* ", "+ ", "\u{2022} "].iter().find(|bullet| content.starts_with(**bullet))
	{
		return leading_spaces + display_width(bullet);
	}

	let after_number = content.trim_start_matches(|c: char| c.is_ascii_digit());
	let digits = content.len() - after_number.len();

	if digits > 0 && (after_number.starts_with(". ") || after_number.starts_with(") ")) {
		leading_spaces + digits + 2
	} else {
		leading_spaces
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::ui::text::plain_lines;

	#[test]
	fn markup_highlights_code_and_bold() {
		let spans = styled_lines("Run `ls -a` for **all** files", Colors::On).concat();
		let tones: Vec<(&str, Tone)> = spans.iter().map(|s| (s.text.as_str(), s.tone)).collect();

		assert_eq!(
			tones,
			[
				("Run ", Tone::Plain),
				("ls -a", Tone::Code),
				(" for ", Tone::Plain),
				("all", Tone::Bold),
				(" files", Tone::Plain)
			]
		);
	}

	#[test]
	fn markup_keeps_backticks_without_colors() {
		let spans = styled_lines("Run `ls`", Colors::Off).concat();
		assert_eq!(spans.get(1).map(|s| s.text.as_str()), Some("`ls`"));
	}

	#[test]
	fn fenced_code_is_code_without_the_fences() {
		let lines = styled_lines("Try:\n```sh\nls -la\n```\nDone.", Colors::On);

		assert_eq!(plain_lines(&lines), ["Try:", "ls -la", "Done."]);
		assert!(lines.concat().iter().any(|s| s.text == "ls -la" && s.tone == Tone::Code));
	}

	#[test]
	fn list_items_hang_past_their_bullet_or_number() {
		assert_eq!(hanging_indent("- item"), 2);
		assert_eq!(hanging_indent("  * nested item"), 4);
		assert_eq!(hanging_indent("12. item"), 4);
		assert_eq!(hanging_indent("1) item"), 3);
		assert_eq!(hanging_indent("    indented code"), 4);
		assert_eq!(hanging_indent("**bold** text"), 0);
		assert_eq!(hanging_indent("-1 is negative"), 0);
		assert_eq!(hanging_indent("2024 was a year"), 0);
	}
}
