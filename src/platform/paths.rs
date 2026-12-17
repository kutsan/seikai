use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use super::env::Env;
use crate::APP_NAME;

pub fn home_dir(env: Env<'_>) -> Result<PathBuf> {
	absolute_path_var(env, "HOME").context("HOME is not set to an absolute path")
}

pub fn config_dir(env: Env<'_>) -> Result<PathBuf> {
	let base = match absolute_path_var(env, "XDG_CONFIG_HOME") {
		Some(dir) => dir,
		None => home_dir(env)?.join(".config"),
	};
	Ok(base.join(APP_NAME))
}

pub fn state_dir(env: Env<'_>) -> Result<PathBuf> {
	let base = match absolute_path_var(env, "XDG_STATE_HOME") {
		Some(dir) => dir,
		None => home_dir(env)?.join(".local").join("state"),
	};
	Ok(base.join(APP_NAME))
}

pub fn conversations_dir(env: Env<'_>) -> PathBuf {
	absolute_path_var(env, "XDG_RUNTIME_DIR")
		.or_else(|| absolute_path_var(env, "TMPDIR"))
		.unwrap_or_else(|| PathBuf::from("/tmp"))
		.join(APP_NAME)
}

pub fn ensure_private_dir(dir: &Path) -> Result<()> {
	match DirBuilder::new().mode(0o700).create(dir) {
		Ok(()) => return Ok(()),
		Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
		Err(err) => return Err(err).with_context(|| format!("couldn't create {}", dir.display())),
	}

	let metadata =
		fs::symlink_metadata(dir).with_context(|| format!("couldn't inspect {}", dir.display()))?;

	let is_owned_by_user = metadata.uid() == rustix::process::getuid().as_raw();

	#[expect(clippy::verbose_bit_mask, reason = "permission bits read best as an octal mask")]
	let is_private = metadata.permissions().mode() & 0o077 == 0;

	if !metadata.is_dir() || !is_owned_by_user || !is_private {
		bail!("{} must be a folder that only you can read; remove it and try again", dir.display());
	}

	Ok(())
}

fn absolute_path_var(env: Env<'_>, name: &str) -> Option<PathBuf> {
	env(name).map(PathBuf::from).filter(|path| path.is_absolute())
}

#[cfg(test)]
mod tests {
	use std::collections::HashMap;
	use std::ffi::OsString;

	use super::*;

	fn env_of(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
		let vars: HashMap<String, OsString> =
			vars.iter().map(|(k, v)| ((*k).to_owned(), OsString::from(v))).collect();
		move |name| vars.get(name).cloned()
	}

	#[test]
	fn config_dir_follows_xdg_then_home() {
		let env = env_of(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "/xdg")]);
		assert_eq!(config_dir(&env).unwrap(), Path::new("/xdg/seikai"));

		let env = env_of(&[("HOME", "/home/u")]);
		assert_eq!(config_dir(&env).unwrap(), Path::new("/home/u/.config/seikai"));
	}

	#[test]
	fn relative_xdg_paths_are_ignored() {
		let env = env_of(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "relative")]);
		assert_eq!(config_dir(&env).unwrap(), Path::new("/home/u/.config/seikai"));
	}

	#[test]
	fn config_dir_needs_a_home() {
		assert!(config_dir(&env_of(&[])).is_err());
	}

	#[test]
	fn state_dir_follows_xdg_then_home() {
		let env = env_of(&[("HOME", "/home/u")]);
		assert_eq!(state_dir(&env).unwrap(), Path::new("/home/u/.local/state/seikai"));
	}

	#[test]
	fn conversations_live_in_the_private_temp_folder() {
		let env = env_of(&[("XDG_RUNTIME_DIR", "/run/user/1"), ("TMPDIR", "/var/t")]);
		assert_eq!(conversations_dir(&env), Path::new("/run/user/1/seikai"));

		assert_eq!(conversations_dir(&env_of(&[("TMPDIR", "/var/t")])), Path::new("/var/t/seikai"));

		assert_eq!(conversations_dir(&env_of(&[])), Path::new("/tmp/seikai"));
	}

	#[test]
	fn private_dir_is_created_private_and_rejected_when_not() {
		let root = tempfile::tempdir().unwrap();
		let dir = root.path().join("conversations");

		ensure_private_dir(&dir).unwrap();
		let mode = fs::metadata(&dir).unwrap().permissions().mode();

		assert_eq!(mode & 0o777, 0o700);
		ensure_private_dir(&dir).unwrap();

		fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
		assert!(ensure_private_dir(&dir).is_err());

		let link = root.path().join("link");

		std::os::unix::fs::symlink(root.path(), &link).unwrap();
		assert!(ensure_private_dir(&link).is_err());
	}
}
