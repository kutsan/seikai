use anyhow::{Context as _, Result};

use crate::platform::{self, process_env};
use crate::shells::{self, Shell};

const TOKEN_BYTES: usize = 8;

pub fn script(shell: Shell) -> Result<String> {
	let conversations_dir = platform::conversations_dir(&process_env);
	Ok(shells::filled_template(shell, &conversations_dir, &create_session_token()?))
}

fn create_session_token() -> Result<String> {
	let mut bytes = [0_u8; TOKEN_BYTES];
	getrandom::fill(&mut bytes).context("couldn't get random bytes from the system")?;

	Ok(bytes
		.iter()
		.flat_map(|byte| [byte >> 4, byte & 0x0f])
		.filter_map(|digit| char::from_digit(u32::from(digit), 16))
		.collect())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tokens_are_random_hex() {
		let (first, second) = (create_session_token().unwrap(), create_session_token().unwrap());

		assert_eq!(first.len(), 16);
		assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
		assert_ne!(first, second);
	}
}
