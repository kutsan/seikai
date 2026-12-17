use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use anyhow::{Context as _, Result, bail};
use log::{LevelFilter, Log, Metadata, Record};

use super::clock::unix_seconds;
use super::env::env_var_name;

pub const LOG_FILE_NAME: &str = "debug.log";

pub fn start_logging(
	raw_level: Option<OsString>,
	state_dir: impl FnOnce() -> Result<std::path::PathBuf>,
) -> Result<()> {
	let Some(level) = parse_level(raw_level)? else { return Ok(()) };
	let dir = state_dir()?;

	std::fs::create_dir_all(&dir).with_context(|| format!("couldn't create {}", dir.display()))?;
	let path = dir.join(LOG_FILE_NAME);

	let file = open_private_log(&path)
		.with_context(|| format!("couldn't open the debug log {}", path.display()))?;

	log::set_boxed_logger(Box::new(FileLogger { file: Mutex::new(file), level }))
		.context("couldn't start the debug log")?;

	log::set_max_level(level);
	Ok(())
}

fn parse_level(raw_level: Option<OsString>) -> Result<Option<LevelFilter>> {
	let Some(raw_level) = raw_level.filter(|raw_level| !raw_level.is_empty()) else {
		return Ok(None);
	};
	match raw_level.to_str() {
		Some("debug") => Ok(Some(LevelFilter::Debug)),
		Some("trace") => Ok(Some(LevelFilter::Trace)),
		_ => bail!("{} must be `debug` or `trace`", env_var_name("LOG")),
	}
}

fn open_private_log(path: &Path) -> std::io::Result<File> {
	OpenOptions::new().create(true).append(true).mode(0o600).open(path)
}

struct FileLogger {
	file: Mutex<File>,
	level: LevelFilter,
}

impl Log for FileLogger {
	fn enabled(&self, metadata: &Metadata<'_>) -> bool {
		metadata.level() <= self.level
	}

	fn log(&self, record: &Record<'_>) {
		if !self.enabled(record.metadata()) {
			return;
		}

		let line = format!(
			"{} {:5} {}: {}\n",
			unix_seconds(SystemTime::now()),
			record.level(),
			record.target(),
			record.args()
		);

		let _ = self.file.lock().unwrap_or_else(PoisonError::into_inner).write_all(line.as_bytes());
	}

	fn flush(&self) {
		let _ = self.file.lock().unwrap_or_else(PoisonError::into_inner).flush();
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn off_unless_asked() {
		assert_eq!(parse_level(None).unwrap(), None);
		assert_eq!(parse_level(Some(OsString::new())).unwrap(), None);
	}

	#[test]
	fn accepts_debug_and_trace_only() {
		assert_eq!(parse_level(Some("debug".into())).unwrap(), Some(LevelFilter::Debug));
		assert_eq!(parse_level(Some("trace".into())).unwrap(), Some(LevelFilter::Trace));
		assert!(parse_level(Some("verbose".into())).is_err());
	}

	#[test]
	fn the_log_file_is_private() {
		use std::os::unix::fs::PermissionsExt as _;

		let dir = tempfile::tempdir().unwrap();
		let path = dir.path().join(LOG_FILE_NAME);

		open_private_log(&path).unwrap();
		let mode = std::fs::metadata(&path).unwrap().permissions().mode();
		assert_eq!(mode & 0o777, 0o600);
	}
}
