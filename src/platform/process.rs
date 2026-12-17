pub fn is_process_alive(pid: u32) -> bool {
	let Some(pid) = i32::try_from(pid).ok().and_then(rustix::process::Pid::from_raw) else {
		return false;
	};
	match rustix::process::test_kill_process(pid) {
		Ok(()) => true,
		Err(err) => err == rustix::io::Errno::PERM,
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn this_process_is_alive() {
		assert!(is_process_alive(std::process::id()));
		assert!(!is_process_alive(0));
	}
}
