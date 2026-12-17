use std::mem;

pub fn plain_text(bytes: &[u8]) -> String {
	let mut collector = TextCollector::default();
	vte::Parser::new().advance(&mut collector, bytes);

	collector.text.trim_end().to_owned()
}

#[derive(Default)]
struct TextCollector {
	text: String,
	should_replace_line: bool,
}

impl TextCollector {
	fn write(&mut self, text: &str) {
		if mem::take(&mut self.should_replace_line) {
			let line_start = self.text.rfind('\n').map_or(0, |newline| newline + 1);
			self.text.truncate(line_start);
		}

		self.text.push_str(text);
	}
}

impl vte::Perform for TextCollector {
	fn print(&mut self, c: char) {
		if !c.is_control() {
			self.write(c.encode_utf8(&mut [0; 4]));
		}
	}

	fn execute(&mut self, byte: u8) {
		match byte {
			b'\n' => {
				self.should_replace_line = false;
				self.text.push('\n');
			}
			b'\r' => self.should_replace_line = true,
			b'\t' => self.write("    "),
			_ => {}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn output_is_cleaned_to_plain_text() {
		assert_eq!(plain_text(b"\x1b[1;31mred\x1b[0m plain"), "red plain");
		assert_eq!(plain_text(b"\x1b]0;title\x07after"), "after");
		assert_eq!(plain_text(b"\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\"), "link");
		assert_eq!(plain_text(b"10%\r50%\r100%\ndone\r\n"), "100%\ndone");
		assert_eq!(plain_text(b"a\tb\x07\x00\x7f"), "a    b");
		assert_eq!(plain_text(b"bad \xff utf8"), "bad \u{fffd} utf8");
	}

	#[test]
	fn every_kind_of_escape_code_is_dropped() {
		assert_eq!(plain_text(b"\x1b(Bplain\x1b[m text"), "plain text");
		assert_eq!(plain_text(b"\x1bPq#0;2;0;0;0\x1b\\after"), "after");
		assert_eq!(plain_text(b"\x1b_application\x1b\\after"), "after");
		assert_eq!(plain_text(b"\x1b7saved\x1b8\x1b=\x1b>"), "saved");
		assert_eq!(plain_text(b"cut off\x1b[1;3"), "cut off");
	}
}
