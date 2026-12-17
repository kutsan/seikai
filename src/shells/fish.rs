pub const TEMPLATE: &str = include_str!("init.fish");

pub fn session_path_expression(dir: &str, file_suffix: &str) -> String {
	format!("{}$fish_pid{}", quoted(dir), quoted(file_suffix))
}

fn quoted(text: &str) -> String {
	format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn paths_are_quoted_for_fish() {
		assert_eq!(quoted(r"/it's \here/"), r"'/it\'s \\here/'");
	}
}
