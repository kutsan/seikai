use std::ffi::OsString;

use crate::APP_NAME;

pub type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

pub fn process_env(name: &str) -> Option<OsString> {
	std::env::var_os(name)
}

pub fn env_var_name(suffix: &str) -> String {
	format!("{}_{suffix}", APP_NAME.to_ascii_uppercase().replace('-', "_"))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn env_vars_derive_from_the_name() {
		assert_eq!(env_var_name("LOG"), "SEIKAI_LOG");
	}
}
