use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::APP_NAME;
use crate::agent::conversation::Message;
use crate::platform::{self, Env, env_var_name, unix_seconds};

pub const EXPIRY: Duration = Duration::from_hours(1);

const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationFile {
	path: PathBuf,
}

#[derive(Debug, Default)]
pub struct OpenedConversation {
	pub file: Option<ConversationFile>,
	pub messages: Vec<Message>,
	pub notice: Option<String>,
}

impl OpenedConversation {
	fn not_kept(notice: String) -> Self {
		Self { notice: Some(notice), ..Self::default() }
	}
}

#[derive(Serialize, Deserialize)]
struct StoredConversation {
	version: u32,
	#[serde(rename = "updated_at")]
	updated_at_unix_secs: u64,
	messages: Vec<Message>,
}

pub fn open_conversation(env: Env<'_>, now: SystemTime) -> OpenedConversation {
	let session_variable = env_var_name("SESSION");

	let Some(session_path) = env(&session_variable) else {
		log::debug!("{session_variable} is not set; the conversation is kept in memory only");
		return OpenedConversation::default();
	};

	let dir = platform::conversations_dir(env);

	let Some(file) = ConversationFile::from_variable(Path::new(&session_path), &dir) else {
		return OpenedConversation::not_kept(format!(
			"{session_variable} doesn't name a conversation file, so this conversation won't be \
			 kept; check the line that loads `{APP_NAME} init` in your shell's startup file"
		));
	};

	if let Err(err) = platform::ensure_private_dir(&dir) {
		return OpenedConversation::not_kept(format!("This conversation won't be kept: {err:#}"));
	}

	if let Err(err) = delete_abandoned(&dir, now, &platform::is_process_alive) {
		log::warn!("deleting old conversations: {err:#}");
	}

	match file.load(now) {
		Ok(messages) => OpenedConversation { file: Some(file), messages, notice: None },
		Err(err) => OpenedConversation {
			file: Some(file),
			messages: Vec::new(),
			notice: Some(format!("{err:#}")),
		},
	}
}

impl ConversationFile {
	fn from_variable(variable_path: &Path, dir: &Path) -> Option<Self> {
		let name = variable_path.file_name()?.to_str()?;

		parse_shell_pid(name)?;
		Some(Self { path: dir.join(name) })
	}

	#[cfg(test)]
	pub fn path(&self) -> &Path {
		&self.path
	}

	pub fn load(&self, now: SystemTime) -> Result<Vec<Message>> {
		let text = match fs::read_to_string(&self.path) {
			Ok(text) => text,
			Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
			Err(err) => {
				return Err(err).with_context(|| format!("couldn't read {}", self.path.display()));
			}
		};

		let stored = match serde_json::from_str::<StoredConversation>(&text) {
			Ok(stored) if stored.version == FORMAT_VERSION => stored,
			Ok(_) | Err(_) => {
				self.delete()?;
				anyhow::bail!("the previous conversation couldn't be read, so a new one starts");
			}
		};

		let idle_for =
			Duration::from_secs(unix_seconds(now).saturating_sub(stored.updated_at_unix_secs));

		if idle_for > EXPIRY || stored.messages.is_empty() {
			self.delete()?;
			return Ok(Vec::new());
		}

		Ok(stored.messages)
	}

	pub fn save(&self, messages: &[Message], now: SystemTime) -> Result<()> {
		if messages.is_empty() {
			return self.delete();
		}

		let stored = StoredConversation {
			version: FORMAT_VERSION,
			updated_at_unix_secs: unix_seconds(now),
			messages: messages.to_vec(),
		};

		let text = serde_json::to_string(&stored).context("couldn't encode the conversation")?;
		let partial = self.partial_path();

		let written = write_private(&partial, text.as_bytes())
			.and_then(|()| fs::rename(&partial, &self.path));

		if written.is_err() {
			let _ = fs::remove_file(&partial);
		}

		written
			.with_context(|| format!("couldn't save the conversation to {}", self.path.display()))
	}

	fn delete(&self) -> Result<()> {
		match fs::remove_file(&self.path) {
			Ok(()) => Ok(()),
			Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
			Err(err) => {
				Err(err).with_context(|| format!("couldn't delete {}", self.path.display()))
			}
		}
	}

	fn partial_path(&self) -> PathBuf {
		let name = self.path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
		self.path.with_file_name(format!(".{name}.partial"))
	}
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
	let mut file: File =
		OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;

	file.write_all(bytes)?;
	file.sync_all()
}

fn delete_abandoned(
	dir: &Path,
	now: SystemTime,
	is_shell_alive: &dyn Fn(u32) -> bool,
) -> Result<()> {
	let entries = match fs::read_dir(dir) {
		Ok(entries) => entries,
		Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
		Err(err) => return Err(err).with_context(|| format!("couldn't list {}", dir.display())),
	};

	for entry in entries.flatten() {
		let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
		let session_file_name = name
			.strip_prefix('.')
			.and_then(|hidden| hidden.strip_suffix(".partial"))
			.unwrap_or(&name);
		let Some(shell_pid) = parse_shell_pid(session_file_name) else { continue };

		let is_expired = entry
			.metadata()
			.and_then(|metadata| metadata.modified())
			.ok()
			.and_then(|modified| now.duration_since(modified).ok())
			.is_some_and(|age| age > EXPIRY);

		if is_expired || !is_shell_alive(shell_pid) {
			match fs::remove_file(entry.path()) {
				Ok(()) => log::debug!("deleted {name}"),
				Err(err) if err.kind() == io::ErrorKind::NotFound => {}
				Err(err) => log::warn!("couldn't delete {name}: {err}"),
			}
		}
	}

	Ok(())
}

fn parse_shell_pid(name: &str) -> Option<u32> {
	let stem = name.strip_suffix(".json")?;
	let (pid, token) = stem.split_once('-')?;

	let has_session_form = !pid.is_empty()
		&& pid.bytes().all(|b| b.is_ascii_digit())
		&& token.len() >= 8
		&& token.bytes().all(|b| b.is_ascii_hexdigit());

	if has_session_form { pid.parse().ok() } else { None }
}

#[cfg(test)]
mod tests {
	use std::ffi::OsString;
	use std::os::unix::fs::PermissionsExt as _;
	use std::time::UNIX_EPOCH;

	use super::*;

	fn at(secs: u64) -> SystemTime {
		UNIX_EPOCH + Duration::from_secs(secs)
	}

	fn conversation() -> Vec<Message> {
		vec![
			Message::User { content: "list files".into() },
			Message::Assistant { content: "Here.".into(), tool_calls: vec![] },
		]
	}

	fn conversation_file(dir: &Path) -> ConversationFile {
		ConversationFile::from_variable(Path::new("/elsewhere/4242-0123abcd4567ef89.json"), dir)
			.unwrap()
	}

	#[test]
	fn a_saved_conversation_loads_back_within_the_hour() {
		let dir = tempfile::tempdir().unwrap();
		let file = conversation_file(dir.path());

		file.save(&conversation(), at(1_000)).unwrap();
		assert_eq!(file.load(at(1_000 + 44 * 60)).unwrap(), conversation());
	}

	#[test]
	fn after_an_hour_a_new_conversation_starts() {
		let dir = tempfile::tempdir().unwrap();
		let file = conversation_file(dir.path());

		file.save(&conversation(), at(1_000)).unwrap();
		assert_eq!(file.load(at(1_000 + 3_601)).unwrap(), []);
		assert!(!file.path().exists());
	}

	#[test]
	fn the_file_is_readable_only_by_the_user() {
		let dir = tempfile::tempdir().unwrap();
		let file = conversation_file(dir.path());

		file.save(&conversation(), at(1)).unwrap();
		let mode = fs::metadata(file.path()).unwrap().permissions().mode();
		assert_eq!(mode & 0o777, 0o600);
	}

	#[test]
	fn an_empty_conversation_leaves_no_file() {
		let dir = tempfile::tempdir().unwrap();
		let file = conversation_file(dir.path());

		file.save(&conversation(), at(1)).unwrap();
		file.save(&[], at(2)).unwrap();
		assert!(!file.path().exists());
	}

	#[test]
	fn an_unreadable_file_is_replaced_by_a_new_conversation() {
		let dir = tempfile::tempdir().unwrap();
		let file = conversation_file(dir.path());

		fs::write(file.path(), "{not json").unwrap();
		assert!(file.load(at(1)).is_err());
		assert!(!file.path().exists());
		assert_eq!(file.load(at(1)).unwrap(), []);
	}

	#[test]
	fn the_variable_only_names_a_file_in_the_folder() {
		let dir = Path::new("/run/user/1/seikai");
		let file =
			ConversationFile::from_variable(Path::new("/tmp/x/77-0123abcd.json"), dir).unwrap();

		assert_eq!(file.path(), Path::new("/run/user/1/seikai/77-0123abcd.json"));

		for bad in [
			"../../etc/passwd",
			"77-0123abcd.txt",
			"x-0123abcd.json",
			"77-short.json",
			"77-0123abcz.json",
		] {
			assert_eq!(ConversationFile::from_variable(Path::new(bad), dir), None, "{bad}");
		}
	}

	fn env_of(vars: Vec<(&str, OsString)>) -> impl Fn(&str) -> Option<OsString> {
		move |name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| value.clone())
	}

	fn live_session_variable() -> OsString {
		OsString::from(format!("/elsewhere/{}-0123abcd4567ef89.json", std::process::id()))
	}

	#[test]
	fn without_the_session_variable_the_conversation_stays_in_memory() {
		let opened = open_conversation(&env_of(vec![]), at(1));

		assert!(opened.file.is_none());
		assert_eq!(opened.messages, []);
		assert_eq!(opened.notice, None);
	}

	#[test]
	fn a_variable_naming_no_conversation_file_says_so() {
		let runtime_dir = tempfile::tempdir().unwrap();
		let env = env_of(vec![
			("XDG_RUNTIME_DIR", runtime_dir.path().into()),
			("SEIKAI_SESSION", "/tmp/../../etc/passwd".into()),
		]);

		let opened = open_conversation(&env, at(1));

		assert!(opened.file.is_none());
		assert!(opened.notice.unwrap().contains("SEIKAI_SESSION doesn't name a conversation file"));
		assert!(!runtime_dir.path().join("seikai").exists());
	}

	#[test]
	fn the_terminals_conversation_opens_in_a_private_folder_and_carries_on() {
		let runtime_dir = tempfile::tempdir().unwrap();
		let env = env_of(vec![
			("XDG_RUNTIME_DIR", runtime_dir.path().into()),
			("SEIKAI_SESSION", live_session_variable()),
		]);

		let opened = open_conversation(&env, at(1_000));
		let dir_mode =
			fs::metadata(runtime_dir.path().join("seikai")).unwrap().permissions().mode();

		assert_eq!(dir_mode & 0o777, 0o700);
		assert_eq!(opened.messages, []);
		assert_eq!(opened.notice, None);

		opened.file.unwrap().save(&conversation(), at(1_000)).unwrap();
		assert_eq!(open_conversation(&env, at(1_060)).messages, conversation());
	}

	#[test]
	fn an_unreadable_conversation_starts_a_new_one_and_says_so() {
		let runtime_dir = tempfile::tempdir().unwrap();
		let env = env_of(vec![
			("XDG_RUNTIME_DIR", runtime_dir.path().into()),
			("SEIKAI_SESSION", live_session_variable()),
		]);

		let file = open_conversation(&env, at(1)).file.unwrap();
		fs::write(file.path(), "{not json").unwrap();
		let opened = open_conversation(&env, at(2));

		assert!(opened.file.is_some());
		assert_eq!(opened.messages, []);
		assert!(opened.notice.unwrap().contains("a new one starts"));
	}

	#[test]
	fn sweeping_deletes_dead_shells_and_expired_files() {
		let dir = tempfile::tempdir().unwrap();
		let write = |name: &str| fs::write(dir.path().join(name), "{}").unwrap();

		write("100-0123abcd.json");
		write("200-0123abcd.json");
		write(".300-0123abcd.json.partial");
		write("notes.txt");
		delete_abandoned(dir.path(), SystemTime::now(), &|pid| pid == 100).unwrap();

		let mut left: Vec<String> = fs::read_dir(dir.path())
			.unwrap()
			.map(|entry| entry.unwrap().file_name().into_string().unwrap())
			.collect();

		left.sort();
		assert_eq!(left, ["100-0123abcd.json", "notes.txt"]);

		delete_abandoned(dir.path(), SystemTime::now() + EXPIRY + Duration::from_secs(1), &|_| {
			true
		})
		.unwrap();
		assert!(!dir.path().join("100-0123abcd.json").exists());
	}
}
