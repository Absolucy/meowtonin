// SPDX-License-Identifier: 0BSD
use crate::{
	ByondError, ByondResult, ByondValue, ToByond, byond,
	panic::{byond_crash, get_stack_trace},
	sys::CByondValue,
};
use std::{
	mem::ManuallyDrop,
	panic::{AssertUnwindSafe, catch_unwind},
	thread,
};

/// The DM proc sleeping in a `byond,await:` call. Take one as the last
/// parameter of a `#[byond_fn]` to make it an await function, then wake the
/// proc with [`finish`](Self::finish) or [`spawn`](Self::spawn).
///
/// **Needs BYOND 516.1690 or later.** 516.1689 leaks a reference to the last
/// argument and breaks `load_ext` handles, and 516.1688 garbles the awaiting
/// proc's stack. The procs from [`generate_dm`](crate::bindings::generate_dm)
/// work around the 1689 bugs and refuse to compile below it; a hand-written
/// `call_ext` gets no such help.
///
/// The world has to be ticking for the proc to wake, and OpenDream has no
/// await at all. Dropping a callee without finishing wakes the proc with null.
/// On Windows a job still running across `world.Reboot()` crashes
/// DreamDaemon, since BYOND unloads the library under it.
#[repr(transparent)]
pub struct ByondCallee(CByondValue);

impl ByondCallee {
	/// # Safety
	/// `raw` must be the `/callee` an await export was handed.
	#[doc(hidden)]
	pub unsafe fn from_raw(raw: CByondValue) -> Self {
		Self(raw)
	}

	/// Wakes the proc with `value`. Blocks until the next tick off the main
	/// thread.
	pub fn finish(self, value: impl ToByond) -> ByondResult<()> {
		let value = value.into_byond_cow()?;
		let this = ManuallyDrop::new(self);
		if unsafe { byond().Byond_Return(&this.0, &value.0) } {
			Ok(())
		} else {
			Err(ByondError::NotWaiting)
		}
	}

	/// Runs `job` on a new thread and wakes the proc with what it returns. A
	/// panic or a failed conversion is logged and wakes the proc with null.
	pub fn spawn<Job, Value>(self, job: Job)
	where
		Job: FnOnce() -> Value + Send + 'static,
		Value: ToByond,
	{
		thread::spawn(move || {
			let error = match catch_unwind(AssertUnwindSafe(job)) {
				Ok(value) => match self.finish(value) {
					Ok(()) | Err(ByondError::NotWaiting) => return,
					Err(error) => error.to_string(),
				},
				Err(_) => get_stack_trace().unwrap_or_else(|| "await job panicked".to_owned()),
			};
			byond_crash(error);
		});
	}
}

impl Drop for ByondCallee {
	fn drop(&mut self) {
		unsafe { byond().Byond_Return(&self.0, &ByondValue::NULL.0) };
	}
}

/// Logs `message` as a runtime error without touching the awaiting proc.
/// `Byond_CRASH` from inside an await export wakes the proc a second time, but
/// off the main thread it only logs.
#[doc(hidden)]
pub fn report_await_error(message: String) {
	thread::spawn(move || byond_crash(message));
}
