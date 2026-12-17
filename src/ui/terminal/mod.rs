mod screen;
#[cfg(test)]
pub mod scripted;

use std::fmt;
use std::io;
use std::time::Duration;

use crossterm::event::Event;

pub use self::screen::Screen;
use super::text::Line;

pub trait Terminal: fmt::Debug {
	fn size(&self) -> (usize, usize);

	fn next_event(&mut self, timeout: Duration) -> io::Result<Option<Event>>;

	fn draw(
		&mut self,
		committed: &[Line],
		live: &[Line],
		cursor: Option<(usize, usize)>,
	) -> io::Result<()>;

	fn has_printed(&self) -> bool;
}
