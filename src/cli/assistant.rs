use std::time::SystemTime;

use anyhow::{Context as _, Result};
use jiff::ZonedDateTime;

use crate::agent::prompt::{self, Pipeline};
use crate::agent::{Agent, SuggestionUse};
use crate::config::{self, api_key};
use crate::platform::{self, Env, env_var_name, process_env};
use crate::store::{self, OpenedConversation};
use crate::ui::{Colors, Handover, Interface, Mode};
use crate::{providers, runtime, shells};

#[derive(Debug, Clone, Copy)]
pub enum Opening<'a> {
	Widget,
	Pick,
	Fill(Pipeline<'a>),
}

pub fn run(opening: Opening<'_>) -> Result<Handover> {
	let env: Env<'_> = &process_env;
	platform::start_logging(env(&env_var_name("LOG")), || platform::state_dir(env))?;

	let config_dir = platform::config_dir(env)?;
	let settings = config::load(&config_dir)?;
	let home = platform::home_dir(env).ok();
	let api_key = api_key::fetch(&settings.api_key_command, home.as_deref(), &config_dir)?;
	let provider = providers::from_settings(&settings, api_key);

	let now = SystemTime::now();
	let today = ZonedDateTime::try_from(now).context("the system clock is out of range")?.date();

	let (mode, pipeline, suggestion_use, opened) = match opening {
		Opening::Widget => {
			(Mode::Widget, None, SuggestionUse::HandOver, store::open_conversation(env, now))
		}
		Opening::Pick => (Mode::Pick, None, SuggestionUse::HandOver, OpenedConversation::default()),
		Opening::Fill(pipeline) => (
			Mode::Fill { input_bytes: pipeline.input.map(<[u8]>::len) },
			Some(pipeline),
			SuggestionUse::RunInPipeline,
			OpenedConversation::default(),
		),
	};

	let user_shell = shells::user_shell(env);
	let facts = platform::detect_facts(&user_shell, today);
	let system_prompt = prompt::system_prompt(&facts, pipeline);

	let agent = Agent::new(opened.messages, suggestion_use);

	let colors = match env("NO_COLOR") {
		Some(value) if !value.is_empty() => Colors::Off,
		_ => Colors::On,
	};

	let setup = runtime::Setup {
		interface: Interface::open(colors, mode, opened.notice)?,
		provider,
		system_prompt,
		look_around_shell: user_shell,
		conversation_file: opened.file,
	};

	runtime::run(agent, setup)
}
