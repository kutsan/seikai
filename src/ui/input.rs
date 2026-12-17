use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation as _;

use super::text;

#[derive(Debug, Default)]
pub struct Input {
	text: String,
	cursor_offset: usize,
}

impl Input {
	pub fn text(&self) -> &str {
		&self.text
	}

	pub const fn is_empty(&self) -> bool {
		self.text.is_empty()
	}

	pub fn take(&mut self) -> String {
		self.cursor_offset = 0;
		std::mem::take(&mut self.text)
	}

	pub fn clear(&mut self) {
		self.take();
	}

	pub fn restore(&mut self, draft: &str) {
		let typed_since = self.take();
		self.insert(draft);

		if !typed_since.is_empty() {
			self.insert(" ");
			self.insert(&typed_since);
		}
	}

	pub fn paste(&mut self, text: &str) {
		self.insert(&text.replace("\r\n", " ").replace(['\r', '\n'], " "));
	}

	fn insert(&mut self, text: &str) {
		let printable = text::printable(text);

		self.text.insert_str(self.cursor_offset, &printable);
		self.cursor_offset += printable.len();
	}

	pub fn before_cursor(&self) -> &str {
		self.text.get(..self.cursor_offset).unwrap_or_default()
	}

	pub fn edit(&mut self, key: KeyEvent) -> bool {
		let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
		let alt = key.modifiers.contains(KeyModifiers::ALT);

		match key.code {
			KeyCode::Char('b') if ctrl => self.cursor_offset = self.previous_grapheme_offset(),
			KeyCode::Char('f') if ctrl => self.cursor_offset = self.next_grapheme_offset(),
			KeyCode::Char('a') if ctrl => self.cursor_offset = 0,
			KeyCode::Char('e') if ctrl => self.cursor_offset = self.text.len(),
			KeyCode::Char('b') if alt => self.cursor_offset = self.previous_word_offset(),
			KeyCode::Char('f') if alt => self.cursor_offset = self.next_word_offset(),
			KeyCode::Char('h') if ctrl => self.delete_to(self.previous_grapheme_offset()),
			KeyCode::Char('d') if ctrl => self.delete_to(self.next_grapheme_offset()),
			KeyCode::Char('w') if ctrl => self.delete_to(self.previous_word_offset()),
			KeyCode::Char('d') if alt => self.delete_to(self.next_word_offset()),
			KeyCode::Char('u') if ctrl => self.delete_to(0),
			KeyCode::Char('k') if ctrl => self.delete_to(self.text.len()),
			KeyCode::Char(c) if !ctrl && !alt => self.insert(c.encode_utf8(&mut [0; 4])),
			KeyCode::Enter if is_new_line_key(key) => self.insert("\n"),
			KeyCode::Left if ctrl || alt => self.cursor_offset = self.previous_word_offset(),
			KeyCode::Right if ctrl || alt => self.cursor_offset = self.next_word_offset(),
			KeyCode::Left => self.cursor_offset = self.previous_grapheme_offset(),
			KeyCode::Right => self.cursor_offset = self.next_grapheme_offset(),
			KeyCode::Home => self.cursor_offset = 0,
			KeyCode::End => self.cursor_offset = self.text.len(),
			KeyCode::Backspace if ctrl || alt => self.delete_to(self.previous_word_offset()),
			KeyCode::Backspace => self.delete_to(self.previous_grapheme_offset()),
			KeyCode::Delete => self.delete_to(self.next_grapheme_offset()),
			_ => return false,
		}

		true
	}

	fn delete_to(&mut self, offset: usize) {
		let (start, end) = if offset < self.cursor_offset {
			(offset, self.cursor_offset)
		} else {
			(self.cursor_offset, offset)
		};

		self.text.replace_range(start..end, "");
		self.cursor_offset = start;
	}

	fn previous_grapheme_offset(&self) -> usize {
		self.before_cursor().grapheme_indices(true).next_back().map_or(0, |(index, _)| index)
	}

	fn next_grapheme_offset(&self) -> usize {
		self.after_cursor()
			.graphemes(true)
			.next()
			.map_or(self.cursor_offset, |grapheme| self.cursor_offset + grapheme.len())
	}

	fn previous_word_offset(&self) -> usize {
		let before = self.before_cursor().trim_end();
		before
			.char_indices()
			.rev()
			.find(|(_, c)| c.is_whitespace())
			.map_or(0, |(index, c)| index + c.len_utf8())
	}

	fn next_word_offset(&self) -> usize {
		let after = self.after_cursor();
		let start = after.len() - after.trim_start().len();
		let word = after.get(start..).unwrap_or_default();

		self.cursor_offset + start + word.find(char::is_whitespace).unwrap_or(word.len())
	}

	fn after_cursor(&self) -> &str {
		self.text.get(self.cursor_offset..).unwrap_or_default()
	}
}

pub fn is_new_line_key(key: KeyEvent) -> bool {
	key.code == KeyCode::Enter && key.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn key(code: KeyCode) -> KeyEvent {
		KeyEvent::new(code, KeyModifiers::NONE)
	}

	fn ctrl(c: char) -> KeyEvent {
		KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
	}

	fn typed(text: &str) -> Input {
		let mut input = Input::default();

		for c in text.chars() {
			assert!(input.edit(key(KeyCode::Char(c))));
		}

		input
	}

	#[test]
	fn typing_inserts_at_the_cursor() {
		let mut input = typed("ls");

		input.edit(key(KeyCode::Home));
		input.edit(key(KeyCode::Char('x')));
		assert_eq!(input.text(), "xls");
		assert_eq!(input.before_cursor(), "x");
	}

	#[test]
	fn backspace_removes_whole_graphemes() {
		let mut input = typed("cafe\u{301}");

		input.edit(key(KeyCode::Backspace));
		assert_eq!(input.text(), "caf");

		let mut input = typed("👍🏽!");
		input.edit(key(KeyCode::Left));
		input.edit(key(KeyCode::Backspace));
		assert_eq!(input.text(), "!");
	}

	#[test]
	fn word_keys_move_and_delete_by_word() {
		let mut input = typed("find big files");

		input.edit(ctrl('w'));
		assert_eq!(input.text(), "find big ");
		input.edit(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::ALT));
		assert_eq!(input.before_cursor(), "find ");
		input.edit(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::ALT));
		assert_eq!(input.before_cursor(), "find big");
	}

	#[test]
	fn line_keys_delete_to_either_end() {
		let mut input = typed("one two");

		input.edit(key(KeyCode::Left));
		input.edit(key(KeyCode::Left));
		input.edit(ctrl('k'));
		assert_eq!(input.text(), "one t");
		input.edit(ctrl('u'));
		assert_eq!(input.text(), "");
	}

	#[test]
	fn edges_are_safe() {
		let mut input = Input::default();

		for event in [
			key(KeyCode::Backspace),
			key(KeyCode::Delete),
			key(KeyCode::Left),
			ctrl('w'),
			ctrl('d'),
		] {
			input.edit(event);
		}

		assert_eq!(input.text(), "");
	}

	#[test]
	fn pasted_lines_join_into_one() {
		let mut input = Input::default();

		input.paste("one\r\ntwo\nthree\rfour\u{1b}[31m");
		assert_eq!(input.text(), "one two three four[31m");
	}

	#[test]
	fn shift_or_alt_enter_starts_a_line() {
		let mut input = typed("one");

		assert!(input.edit(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)));
		input.edit(key(KeyCode::Char('2')));
		assert!(input.edit(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT)));
		assert_eq!(input.text(), "one\n2\n");

		let mut input = Input::default();
		input.restore("one\ntwo");
		assert_eq!(input.text(), "one\ntwo");
	}

	#[test]
	fn a_restored_draft_goes_before_what_was_typed_since() {
		let mut input = typed("more");

		input.restore("list files");
		assert_eq!(input.text(), "list files more");

		let mut input = Input::default();
		input.restore("list files");
		assert_eq!(input.text(), "list files");
	}

	#[test]
	fn other_keys_are_left_to_the_caller() {
		let mut input = Input::default();

		assert!(!input.edit(key(KeyCode::Enter)));
		assert!(!input.edit(key(KeyCode::Tab)));
		assert!(!input.edit(key(KeyCode::Esc)));
		assert!(!input.edit(ctrl('n')));
	}
}
