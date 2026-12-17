mod in_pipeline;
mod plain_text;

use std::ffi::OsStr;
use std::io::Read as _;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal};

pub use self::in_pipeline::run_in_pipeline;
use self::plain_text::plain_text;
use crate::agent::outcome::{Outcome, Status};

const READ_CHUNK_BYTES: usize = 8192;

const QUEUED_CHUNKS_LIMIT: usize = 16;

const OUTPUT_LIMIT_BYTES: usize = 16 * 1024;

const POLL_INTERVAL: Duration = Duration::from_millis(50);

const STOP_GRACE: Duration = Duration::from_secs(2);

const EXIT_GRACE: Duration = Duration::from_millis(500);

pub fn run(
	shell: &OsStr,
	command: &str,
	timeout: Duration,
	stop_requests: &Receiver<()>,
	on_output: &mut dyn FnMut(&str),
) -> Outcome {
	let (child, output_chunks) = match spawn_shell_command(shell, command) {
		Ok(spawned) => spawned,
		Err(err) => {
			return Outcome {
				status: Status::FailedToStart(err.to_string()),
				output: String::new(),
			};
		}
	};

	let mut running = RunningCommand {
		child,
		started_at: Instant::now(),
		term_sent_at: None,
		exit_status: None,
		stop_reason: None,
	};

	let mut tail = OutputTail::default();
	let mut is_output_closed = false;
	let mut exited_at: Option<Instant> = None;

	loop {
		if is_output_closed {
			thread::sleep(POLL_INTERVAL);
		} else {
			match output_chunks.recv_timeout(POLL_INTERVAL) {
				Ok(chunk) => {
					tail.push(&chunk);
					tail.push_queued(&output_chunks);
					on_output(&plain_text(&tail.bytes));
				}
				Err(RecvTimeoutError::Timeout) => {}
				Err(RecvTimeoutError::Disconnected) => is_output_closed = true,
			}
		}

		running.poll(timeout, stop_requests);

		if running.exit_status.is_some() {
			let exit_seen_at = *exited_at.get_or_insert_with(Instant::now);
			if is_output_closed || exit_seen_at.elapsed() >= EXIT_GRACE {
				running.send_signal(Signal::KILL);
				break;
			}
		}
	}

	tail.push_queued(&output_chunks);
	let mut output_text = plain_text(&tail.bytes);

	if tail.is_truncated {
		output_text.insert_str(0, "[earlier output cut]\n");
	}

	Outcome { status: running.wait_for_status(), output: output_text }
}

fn spawn_shell_command(
	shell: &OsStr,
	command: &str,
) -> std::io::Result<(Child, Receiver<Vec<u8>>)> {
	let (mut output_reader, output_writer) = std::io::pipe()?;
	let mut invocation = Command::new(shell);

	invocation
		.arg("-c")
		.arg(command)
		.stdin(Stdio::null())
		.stdout(output_writer.try_clone()?)
		.stderr(output_writer)
		.process_group(0);

	let child = invocation.spawn()?;

	drop(invocation);

	let (chunk_sender, output_chunks) = mpsc::sync_channel(QUEUED_CHUNKS_LIMIT);

	thread::spawn(move || {
		let mut buffer = [0_u8; READ_CHUNK_BYTES];
		while let Ok(read_len @ 1..) = output_reader.read(&mut buffer) {
			if chunk_sender.send(buffer.get(..read_len).unwrap_or_default().to_vec()).is_err() {
				break;
			}
		}
	});

	Ok((child, output_chunks))
}

struct RunningCommand {
	child: Child,
	started_at: Instant,
	term_sent_at: Option<Instant>,
	exit_status: Option<ExitStatus>,
	stop_reason: Option<Status>,
}

impl RunningCommand {
	fn poll(&mut self, timeout: Duration, stop_requests: &Receiver<()>) {
		if self.exit_status.is_none() {
			self.exit_status = self.child.try_wait().ok().flatten();
		}

		if self.exit_status.is_some() {
			return;
		}

		if self.stop_reason.is_none() {
			if stop_requests.try_recv().is_ok() {
				self.stop_reason = Some(Status::StoppedByUser);
			} else if self.started_at.elapsed() >= timeout {
				self.stop_reason = Some(Status::TimedOut);
			}
		}

		if self.stop_reason.is_some() {
			match self.term_sent_at {
				None => {
					self.send_signal(Signal::TERM);
					self.term_sent_at = Some(Instant::now());
				}
				Some(term_sent_at) if term_sent_at.elapsed() >= STOP_GRACE => {
					self.send_signal(Signal::KILL);
				}
				Some(_) => {}
			}
		}
	}

	fn send_signal(&self, signal: Signal) {
		let Some(group) = Pid::from_raw(i32::try_from(self.child.id()).unwrap_or(0)) else {
			return;
		};
		let _ = rustix::process::kill_process_group(group, signal);
	}

	fn wait_for_status(mut self) -> Status {
		if let Some(stop_reason) = self.stop_reason.take() {
			return stop_reason;
		}

		let exit_status = self.exit_status.or_else(|| self.child.wait().ok());

		match exit_status.and_then(|status| status.code()) {
			Some(code) => Status::Exited(code),
			None => Status::Killed,
		}
	}
}

#[derive(Default)]
struct OutputTail {
	bytes: Vec<u8>,
	is_truncated: bool,
}

impl OutputTail {
	fn push(&mut self, chunk: &[u8]) {
		self.bytes.extend_from_slice(chunk);
		if self.bytes.len() > OUTPUT_LIMIT_BYTES {
			let excess = self.bytes.len() - OUTPUT_LIMIT_BYTES;

			self.bytes.drain(..excess);
			self.is_truncated = true;
		}
	}

	fn push_queued(&mut self, output_chunks: &Receiver<Vec<u8>>) {
		for chunk in output_chunks.try_iter().take(QUEUED_CHUNKS_LIMIT) {
			self.push(&chunk);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::agent::outcome::COMMAND_TIMEOUT;

	fn sh(command: &str) -> Outcome {
		let (_stop_sender, stop_requests) = mpsc::channel();
		run(OsStr::new("sh"), command, Duration::from_secs(10), &stop_requests, &mut |_| {})
	}

	#[test]
	fn captures_output_and_exit_status() {
		assert_eq!(sh("echo hi"), Outcome { status: Status::Exited(0), output: "hi".into() });
		assert_eq!(
			sh("echo out; echo err >&2; exit 3"),
			Outcome { status: Status::Exited(3), output: "out\nerr".into() }
		);
	}

	#[test]
	fn gets_no_input() {
		assert_eq!(sh("cat; echo done").output, "done");
	}

	#[test]
	fn a_slow_command_times_out() {
		let (_stop_sender, stop_requests) = mpsc::channel();
		let started = Instant::now();

		let outcome = run(
			OsStr::new("sh"),
			"echo start; sleep 30",
			Duration::from_secs(3),
			&stop_requests,
			&mut |_| {},
		);

		assert_eq!(outcome.status, Status::TimedOut);
		assert_eq!(outcome.output, "start");
		assert!(started.elapsed() < Duration::from_secs(10));
	}

	#[test]
	fn the_user_can_stop_it() {
		let (stop_sender, stop_requests) = mpsc::channel();
		let mut has_sent_stop = false;

		let outcome = run(
			OsStr::new("sh"),
			"echo ready; sleep 10",
			Duration::from_secs(10),
			&stop_requests,
			&mut |output| {
				if output == "ready" && !has_sent_stop {
					stop_sender.send(()).unwrap();
					has_sent_stop = true;
				}
			},
		);

		assert_eq!(outcome.status, Status::StoppedByUser);
	}

	#[test]
	fn a_background_job_doesnt_hold_it_open() {
		let started = Instant::now();

		assert_eq!(sh("sleep 10 & echo done").output, "done");
		assert!(started.elapsed() < Duration::from_secs(5));
	}

	#[test]
	fn a_missing_shell_fails_to_start() {
		let (_stop_sender, stop_requests) = mpsc::channel();
		let outcome =
			run(OsStr::new("/no/such/shell"), "true", COMMAND_TIMEOUT, &stop_requests, &mut |_| {});

		assert!(matches!(outcome.status, Status::FailedToStart(_)));
	}

	#[test]
	fn only_the_end_of_long_output_is_kept() {
		let outcome = sh("seq 1 20000");

		assert!(outcome.output.starts_with("[earlier output cut]\n"));
		assert!(outcome.output.ends_with("\n20000"));
		assert!(outcome.output.len() <= OUTPUT_LIMIT_BYTES + 32);
	}

	#[test]
	fn the_end_of_output_written_in_small_pieces_is_kept() {
		let outcome =
			sh("i=0; while [ $i -lt 6000 ]; do echo \"line $i\"; i=$((i + 1)); done; echo END");

		assert!(outcome.output.starts_with("[earlier output cut]\n"));
		assert!(outcome.output.ends_with("line 5999\nEND"), "{:?}", outcome.output.lines().last());
	}

	#[test]
	fn endless_output_still_times_out() {
		let (_stop_sender, stop_requests) = mpsc::channel();
		let started = Instant::now();
		let outcome =
			run(OsStr::new("sh"), "yes", Duration::from_millis(500), &stop_requests, &mut |_| {});

		assert_eq!(outcome.status, Status::TimedOut);
		assert!(outcome.output.ends_with('y'));
		assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
	}

	#[test]
	fn waiting_for_a_command_that_closed_its_output_takes_no_cpu() {
		let cpu_time_before = thread_cpu_time();
		let outcome = sh("exec >/dev/null 2>&1; sleep 1");
		let cpu_time_used = thread_cpu_time().saturating_sub(cpu_time_before);

		assert_eq!(outcome.status, Status::Exited(0));
		assert!(cpu_time_used < Duration::from_millis(200), "{cpu_time_used:?}");
	}

	fn thread_cpu_time() -> Duration {
		let time = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
		Duration::from_secs(time.tv_sec.try_into().unwrap())
			+ Duration::from_nanos(time.tv_nsec.try_into().unwrap())
	}
}
