use std::time::Duration;

pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
	pub status: Status,
	pub output: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
	Exited(i32),
	Killed,
	TimedOut,
	StoppedByUser,
	FailedToStart(String),
}
