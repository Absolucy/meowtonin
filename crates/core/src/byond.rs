// SPDX-License-Identifier: 0BSD
use meowtonin_byondapi_sys::ByondApi;
use std::sync::{
	OnceLock,
	atomic::{AtomicBool, Ordering},
};

static BYOND: OnceLock<ByondApi> = OnceLock::new();

/// Whether the BYOND build is 1690 or later - indicating that https://www.byond.com/forum/post/2993645 is fixed
pub(crate) static TO_STRING_LEN_FIXED: AtomicBool = AtomicBool::new(false);

fn load_api() -> ByondApi {
	// Dynamically load the byondcore dylib.
	let library = {
		cfg_if::cfg_if! {
			if #[cfg(windows)] {
				libloading::os::windows::Library::open_already_loaded("byondcore.dll")
					.expect("byondcore.dll is not loaded into the process as expected")
			} else {
				libloading::os::unix::Library::this()
			}
		}
	};
	// Initialize ByondApi with the loaded dylib.
	let api = unsafe { meowtonin_byondapi_sys::ByondApi::init_from_library(library) }
		.expect("failed to initialize byondapi");
	let (mut version, mut build) = (0, 0);
	unsafe { api.Byond_GetVersion(&mut version, &mut build) };
	TO_STRING_LEN_FIXED.store(build >= 1690, Ordering::Relaxed);
	api
}

#[cold]
#[inline(never)]
fn init_lib() -> &'static ByondApi {
	let mut loaded_here = false;
	let api = BYOND.get_or_init(|| {
		loaded_here = true;
		load_api()
	});
	// outside the OnceLock init, so an init func can call byond()
	if loaded_here {
		crate::init::do_init();
	}
	api
}

/// Gets the global [ByondApi] instance, initializing it if necessary.
#[inline(always)]
#[must_use]
pub fn byond() -> &'static ByondApi {
	match BYOND.get() {
		Some(api) => api,
		None => init_lib(),
	}
}
