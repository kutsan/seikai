use super::posix_quoted;

pub const TEMPLATE: &str = include_str!("init.bash");

pub fn session_path_expression(dir: &str, file_suffix: &str) -> String {
	format!("{}\"$$\"{}", posix_quoted(dir), posix_quoted(file_suffix))
}
