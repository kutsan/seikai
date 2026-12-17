use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::time::Duration;

use anyhow::{Context as _, Result};
use crossterm::cursor::{
	Hide, MoveToColumn, MoveToNextLine, MoveUp, RestorePosition, SavePosition, Show,
};
use crossterm::event::{
	self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyboardEnhancementFlags,
	PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::queue;
use crossterm::style::{ContentStyle, Print, PrintStyledContent, StyledContent, Stylize as _};
use crossterm::terminal::{self, BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate};

use super::Terminal;
use crate::ui::text::{Line, Tone};
use crate::ui::{Colors, Mode};

const FALLBACK_SIZE: (u16, u16) = (80, 24);

#[derive(Debug)]
pub struct Screen {
	tty: File,
	colors: Colors,
	mode: Mode,
	cursor_row: usize,
	rows_made: usize,
	has_printed: bool,
}

impl Screen {
	pub fn open(colors: Colors, mode: Mode) -> Result<Self> {
		let tty = OpenOptions::new()
			.write(true)
			.open("/dev/tty")
			.context("couldn't open the terminal (/dev/tty); this needs an interactive terminal")?;

		terminal::enable_raw_mode().context("couldn't set up the terminal")?;
		let mut screen =
			Self { tty, colors, mode, cursor_row: 0, rows_made: 0, has_printed: false };

		queue!(
			screen.tty,
			Print("\x1b]133;C\x07"),
			EnableBracketedPaste,
			PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES),
			SavePosition
		)?;
		screen.make_room(1)?;
		screen.tty.flush()?;
		Ok(screen)
	}

	fn make_room(&mut self, rows: usize) -> io::Result<()> {
		let rows_below_start = match self.mode {
			Mode::Widget => rows,
			Mode::Pick | Mode::Fill { .. } => rows.saturating_sub(1),
		};

		queue!(self.tty, RestorePosition)?;

		if rows_below_start > 0 {
			queue!(
				self.tty,
				Print("\n".repeat(rows_below_start)),
				MoveUp(saturating_u16(rows_below_start))
			)?;
		}

		queue!(self.tty, SavePosition)?;

		if self.mode == Mode::Widget {
			queue!(self.tty, MoveToNextLine(1))?;
		}

		self.rows_made = rows;
		self.cursor_row = 0;
		Ok(())
	}

	fn move_to_live_top(&mut self) -> io::Result<()> {
		queue!(self.tty, MoveToColumn(0))?;

		if self.cursor_row > 0 {
			queue!(self.tty, MoveUp(saturating_u16(self.cursor_row)))?;
		}

		Ok(())
	}

	fn print_line(&mut self, line: &Line) -> io::Result<()> {
		for span in line {
			if self.colors == Colors::On && span.tone != Tone::Plain {
				let styled = StyledContent::new(tone_style(span.tone), span.text.as_str());
				queue!(self.tty, PrintStyledContent(styled))?;
			} else {
				queue!(self.tty, Print(&span.text))?;
			}
		}
		Ok(())
	}

	fn close(&mut self) -> io::Result<()> {
		self.move_to_live_top()?;
		queue!(self.tty, Clear(ClearType::FromCursorDown))?;

		if self.has_printed {
			queue!(self.tty, Print("\r\n"))?;
		} else {
			queue!(self.tty, RestorePosition)?;
		}

		queue!(self.tty, Show, DisableBracketedPaste, PopKeyboardEnhancementFlags)?;
		self.tty.flush()
	}
}

impl Terminal for Screen {
	fn size(&self) -> (usize, usize) {
		let (columns, rows) = terminal::size().unwrap_or(FALLBACK_SIZE);
		(usize::from(columns), usize::from(rows))
	}

	fn next_event(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
		if event::poll(timeout)? { event::read().map(Some) } else { Ok(None) }
	}

	fn draw(
		&mut self,
		committed: &[Line],
		live: &[Line],
		cursor: Option<(usize, usize)>,
	) -> io::Result<()> {
		queue!(self.tty, BeginSynchronizedUpdate, Hide)?;

		if !self.has_printed && live.len() > self.rows_made {
			self.make_room(live.len())?;
		} else {
			self.move_to_live_top()?;
		}

		queue!(self.tty, Clear(ClearType::FromCursorDown))?;

		for line in committed {
			self.print_line(line)?;
			queue!(self.tty, Print("\r\n"))?;
			self.has_printed = true;
		}

		for (index, line) in live.iter().enumerate() {
			if index > 0 {
				queue!(self.tty, Print("\r\n"))?;
			}
			self.print_line(line)?;
		}

		let last_row = live.len().saturating_sub(1);
		self.cursor_row = last_row;

		if let Some((row, column)) = cursor {
			let row = row.min(last_row);

			if row < last_row {
				queue!(self.tty, MoveUp(saturating_u16(last_row - row)))?;
			}

			queue!(self.tty, MoveToColumn(saturating_u16(column)), Show)?;
			self.cursor_row = row;
		}

		queue!(self.tty, EndSynchronizedUpdate)?;
		self.tty.flush()
	}

	fn has_printed(&self) -> bool {
		self.has_printed
	}
}

impl Drop for Screen {
	fn drop(&mut self) {
		if let Err(err) = self.close() {
			log::warn!("restoring the terminal: {err}");
		}
		if let Err(err) = terminal::disable_raw_mode() {
			log::warn!("leaving raw mode: {err}");
		}
	}
}

fn tone_style(tone: Tone) -> ContentStyle {
	let style = ContentStyle::new();
	match tone {
		Tone::Plain => style,
		Tone::Dim => style.dim(),
		Tone::Bold => style.bold(),
		Tone::Accent => style.magenta(),
		Tone::Command => style.green().bold(),
		Tone::Code => style.cyan(),
		Tone::Error => style.red(),
	}
}

fn saturating_u16(value: usize) -> u16 {
	u16::try_from(value).unwrap_or(u16::MAX)
}
