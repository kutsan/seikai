use std::io::{self, BufRead};

#[derive(Debug)]
pub struct Events<R> {
	reader: R,
	line_buffer: Vec<u8>,
}

impl<R: BufRead> Events<R> {
	pub const fn new(reader: R) -> Self {
		Self { reader, line_buffer: Vec::new() }
	}
}

impl<R: BufRead> Iterator for Events<R> {
	type Item = io::Result<String>;

	fn next(&mut self) -> Option<Self::Item> {
		let mut data: Option<String> = None;
		loop {
			self.line_buffer.clear();

			match self.reader.read_until(b'\n', &mut self.line_buffer) {
				Err(err) => return Some(Err(err)),
				Ok(0) => return data.map(Ok),
				Ok(_) => {}
			}

			let line = String::from_utf8_lossy(&self.line_buffer);
			let line = line.trim_end_matches(['\n', '\r']);

			if line.is_empty() {
				if data.is_some() {
					return data.map(Ok);
				}
				continue;
			}

			let (field, value) = line.split_once(':').unwrap_or((line, ""));

			if field == "data" {
				let value = value.strip_prefix(' ').unwrap_or(value);
				match &mut data {
					Some(existing) => {
						existing.push('\n');
						existing.push_str(value);
					}
					None => data = Some(value.to_owned()),
				}
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn events(text: &str) -> Vec<String> {
		Events::new(text.as_bytes()).collect::<io::Result<_>>().unwrap()
	}

	#[test]
	fn yields_each_events_data() {
		assert_eq!(events("data: a\n\ndata: b\n\n"), ["a", "b"]);
	}

	#[test]
	fn handles_crlf_comments_and_other_fields() {
		assert_eq!(events(": ping\r\n\r\nevent: x\r\nid: 1\r\ndata: a\r\n\r\n"), ["a"]);
	}

	#[test]
	fn joins_multi_line_data() {
		assert_eq!(events("data: a\ndata: b\n\n"), ["a\nb"]);
	}

	#[test]
	fn keeps_a_final_event_without_a_blank_line() {
		assert_eq!(events("data: a\n\ndata: [DONE]"), ["a", "[DONE]"]);
	}

	#[test]
	fn data_without_a_space_is_read_too() {
		assert_eq!(events("data:{}\n\n"), ["{}"]);
	}
}
