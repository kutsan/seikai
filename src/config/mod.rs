pub mod api_key;

use std::io;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
	pub base_url: String,
	pub api_key_command: Vec<String>,
	pub model: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSettings {
	provider: Option<RawProvider>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawProvider {
	base_url: Option<String>,
	api_key_command: Option<Vec<String>>,
	model: Option<String>,
}

const FILE_NAME: &str = "config.toml";

pub fn load(config_dir: &Path) -> Result<Settings> {
	let path = config_dir.join(FILE_NAME);

	let text = match std::fs::read_to_string(&path) {
		Ok(text) => text,
		Err(err) if err.kind() == io::ErrorKind::NotFound => bail!(
			"no settings file at {}; create it with a [provider] table holding `base_url`, \
			 `api_key_command` and `model` (see the README)",
			path.display()
		),
		Err(err) => {
			return Err(err)
				.with_context(|| format!("couldn't read settings file at {}", path.display()));
		}
	};
	parse(&text).with_context(|| format!("settings file {}", path.display()))
}

pub fn parse(text: &str) -> Result<Settings> {
	let raw: RawSettings = toml::from_str(text).map_err(|err| {
		let line = err.span().map(|span| line_number(text, span.start));
		match line {
			Some(line) => anyhow::anyhow!("line {line}: {}", err.message()),
			None => anyhow::anyhow!("{}", err.message()),
		}
	})?;

	let provider = raw.provider.unwrap_or_default();
	let base_url = required_setting("provider.base_url", provider.base_url)?;

	if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
		bail!(
			"`provider.base_url` must start with http:// or https://, e.g. \
			 \"https://api.openai.com/v1\""
		);
	}

	let api_key_command = provider.api_key_command.unwrap_or_default();

	if api_key_command.first().is_none_or(|program| program.trim().is_empty()) {
		bail!(
			"`provider.api_key_command` must name the command that prints your API key, e.g. \
			 [\"pass\", \"show\", \"openai\"]"
		);
	}

	let model = required_setting("provider.model", provider.model)?;

	Ok(Settings { base_url, api_key_command, model })
}

fn required_setting(name: &str, setting: Option<String>) -> Result<String> {
	match setting.map(|setting| setting.trim().to_owned()) {
		Some(setting) if !setting.is_empty() => Ok(setting),
		Some(_) => bail!("`{name}` is empty"),
		None => bail!("`{name}` is missing"),
	}
}

fn line_number(text: &str, byte_offset: usize) -> usize {
	text.bytes().take(byte_offset).filter(|&b| b == b'\n').count() + 1
}

#[cfg(test)]
mod tests {
	use super::*;

	const VALID: &str = r#"
[provider]
base_url = "https://api.openai.com/v1"
api_key_command = ["pass", "show", "openai"]
model = "gpt-5-mini"
"#;

	fn error(text: &str) -> String {
		format!("{:#}", parse(text).unwrap_err())
	}

	#[test]
	fn reads_the_three_settings() {
		assert_eq!(
			parse(VALID).unwrap(),
			Settings {
				base_url: "https://api.openai.com/v1".to_owned(),
				api_key_command: vec!["pass".to_owned(), "show".to_owned(), "openai".to_owned()],
				model: "gpt-5-mini".to_owned(),
			}
		);
	}

	#[test]
	fn the_readme_example_is_valid() {
		let readme = include_str!("../../README.md");

		let example = readme
			.split("```toml\n")
			.nth(1)
			.and_then(|rest| rest.split("```").next())
			.expect("the README has a TOML example");

		parse(example).unwrap();
	}

	#[test]
	fn a_missing_setting_is_named() {
		for name in ["base_url", "api_key_command", "model"] {
			let text: String =
				VALID.lines().filter(|line| !line.starts_with(name)).collect::<Vec<_>>().join("\n");
			let message = error(&text);
			assert!(message.contains(&format!("`provider.{name}`")), "{message}");
		}
	}

	#[test]
	fn an_empty_setting_is_named() {
		assert!(error(&VALID.replace("gpt-5-mini", " ")).contains("`provider.model` is empty"));
		assert!(
			error(&VALID.replace(r#"["pass", "show", "openai"]"#, "[]"))
				.contains("`provider.api_key_command`")
		);
	}

	#[test]
	fn unknown_settings_are_rejected_by_name() {
		let message = error(&format!("{VALID}api_token = \"secret\"\n"));

		assert!(message.contains("api_token"), "{message}");
		assert!(message.contains("line 6"), "{message}");
	}

	#[test]
	fn settings_outside_the_provider_table_point_to_it() {
		let flat = VALID.replace("[provider]\n", "");
		let message = error(&flat);

		assert!(message.contains("unknown field"), "{message}");
		assert!(message.contains("expected `provider`"), "{message}");
	}

	#[test]
	fn a_missing_provider_table_names_its_first_setting() {
		assert!(error("").contains("`provider.base_url` is missing"));
	}

	#[test]
	fn the_key_itself_is_not_a_setting() {
		assert!(error(&format!("{VALID}api_key = \"sk-secret\"\n")).contains("api_key"));
	}

	#[test]
	fn base_url_must_be_http() {
		assert!(error(&VALID.replace("https://", "ftp://")).contains("`provider.base_url`"));
	}

	#[test]
	fn invalid_toml_names_the_line() {
		assert!(error("[provider]\nbase_url = \n").contains("line 2"));
	}

	#[test]
	fn a_missing_file_names_the_path() {
		let message = format!("{:#}", load(Path::new("/nonexistent")).unwrap_err());
		assert!(message.contains("/nonexistent/config.toml"), "{message}");
	}
}
