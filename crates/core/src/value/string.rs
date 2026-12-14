// SPDX-License-Identifier: 0BSD
use crate::{
	ByondError, ByondResult, ByondValue,
	byond::{TO_STRING_LEN_FIXED, byond},
	sys::u4c,
};
use std::{
	ffi::{CStr, CString},
	mem::MaybeUninit,
	slice,
	sync::atomic::Ordering,
};

impl ByondValue {
	pub fn new_string(string: impl AsRef<[u8]>) -> Self {
		let bytes = string.as_ref();
		let mut stack = [0u8; 256];
		if bytes.len() < stack.len() {
			stack[..bytes.len()].copy_from_slice(bytes);
			return unsafe { Self::from_nul_terminated(&stack) };
		}
		let mut heap = Vec::with_capacity(bytes.len() + 1);
		heap.extend_from_slice(bytes);
		heap.push(0);
		unsafe { Self::from_nul_terminated(&heap) }
	}

	/// Like [`new_string`](Self::new_string), but reuses the buffer if it can.
	pub fn new_string_owned(string: impl Into<Vec<u8>>) -> Self {
		let mut bytes = string.into();
		if bytes.len() == bytes.capacity() {
			return Self::new_string(bytes);
		}
		bytes.push(0);
		unsafe { Self::from_nul_terminated(&bytes) }
	}

	/// `bytes` must contain a NUL.
	pub(crate) unsafe fn from_nul_terminated(bytes: &[u8]) -> Self {
		let mut value = MaybeUninit::zeroed();
		unsafe {
			byond().ByondValue_SetStr(value.as_mut_ptr(), bytes.as_ptr().cast());
			Self(value.assume_init())
		}
	}

	/// Returns the text of this value, without the trailing NUL. Non-strings
	/// are formatted like `"[value]"` in DM, so `operator""` can run.
	pub fn get_string_bytes(&self) -> ByondResult<Vec<u8>> {
		let mut bytes = Vec::new();
		self.get_string_bytes_into(&mut bytes)?;
		Ok(bytes)
	}

	/// Appends the text of this value to `buffer`, writing straight into its
	/// spare capacity. On error `buffer` is unchanged.
	pub fn get_string_bytes_into(&self, buffer: &mut Vec<u8>) -> ByondResult<()> {
		self.append_text(buffer, false)
	}

	/// Lends the text of this value to `f`. Text under 256 bytes never
	/// allocates.
	pub fn with_string_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> ByondResult<R> {
		let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
		match unsafe { self.write_text(stack.as_mut_ptr(), STACK_LEN) }? {
			Written::Wrote(len) => Ok(f(unsafe {
				slice::from_raw_parts(stack.as_ptr().cast(), len - 1)
			})),
			Written::Needs(len) => {
				let mut heap = Vec::with_capacity(len);
				self.append_text(&mut heap, false)?;
				Ok(f(&heap))
			}
		}
	}

	/// [`with_string_bytes`](Self::with_string_bytes), as a `&str`.
	pub fn with_str<R>(&self, f: impl FnOnce(&str) -> R) -> ByondResult<R> {
		self.with_string_bytes(|bytes| match std::str::from_utf8(bytes) {
			Ok(text) => Ok(f(text)),
			Err(_) if cfg!(feature = "lossy-utf8") => Ok(f(&String::from_utf8_lossy(bytes))),
			Err(_) => Err(ByondError::NonUtf8String),
		})?
	}

	/// [`get_string_bytes_into`](Self::get_string_bytes_into), for a `String`.
	pub fn get_string_into(&self, buffer: &mut String) -> ByondResult<()> {
		let start = buffer.len();
		// SAFETY: non-UTF-8 is cut off below
		let bytes = unsafe { buffer.as_mut_vec() };
		self.get_string_bytes_into(bytes)?;
		if std::str::from_utf8(&bytes[start..]).is_ok() {
			return Ok(());
		}
		let invalid = bytes.split_off(start);
		if cfg!(feature = "lossy-utf8") {
			buffer.push_str(&String::from_utf8_lossy(&invalid));
			return Ok(());
		}
		Err(ByondError::NonUtf8String)
	}

	/// [`get_string_bytes`](Self::get_string_bytes), as a `String`.
	pub fn get_string(&self) -> ByondResult<String> {
		let mut string = String::new();
		self.get_string_into(&mut string)?;
		Ok(string)
	}

	pub(crate) fn get_cstring(&self) -> ByondResult<CString> {
		let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
		match unsafe { self.write_text(stack.as_mut_ptr(), STACK_LEN) }? {
			Written::Wrote(len) => Ok(unsafe {
				CStr::from_bytes_with_nul_unchecked(slice::from_raw_parts(
					stack.as_ptr().cast(),
					len,
				))
			}
			.to_owned()),
			Written::Needs(len) => {
				let mut heap = Vec::with_capacity(len);
				self.append_text(&mut heap, true)?;
				Ok(unsafe { CString::from_vec_with_nul_unchecked(heap) })
			}
		}
	}

	fn append_text(&self, buffer: &mut Vec<u8>, keep_nul: bool) -> ByondResult<()> {
		let trim = usize::from(!keep_nul);
		// saves a sizing call for short strings
		if buffer.spare_capacity_mut().len() < STACK_LEN {
			let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
			match unsafe { self.write_text(stack.as_mut_ptr(), STACK_LEN) }? {
				Written::Wrote(len) => {
					buffer.extend_from_slice(unsafe {
						slice::from_raw_parts(stack.as_ptr().cast(), len - trim)
					});
					return Ok(());
				}
				Written::Needs(len) => buffer.reserve(len),
			}
		}
		for _ in 0..16 {
			let spare = buffer.spare_capacity_mut();
			match unsafe { self.write_text(spare.as_mut_ptr(), spare.len()) }? {
				Written::Wrote(len) => {
					unsafe { buffer.set_len(buffer.len() + len - trim) };
					return Ok(());
				}
				Written::Needs(len) => buffer.reserve(len),
			}
		}
		Err(ByondError::get_last_byond_error())
	}

	unsafe fn write_text(
		&self,
		out: *mut MaybeUninit<u8>,
		capacity: usize,
	) -> ByondResult<Written> {
		let mut len = capacity as u4c;
		if unsafe { byond().Byond_ToString(&self.0, out.cast(), &mut len) } {
			if TO_STRING_LEN_FIXED.load(Ordering::Relaxed) {
				return Ok(Written::Wrote(len as usize));
			}
			// workaround for https://www.byond.com/forum/post/2993645
			let written = unsafe { slice::from_raw_parts(out.cast_const(), capacity) };
			return written
				.iter()
				.position(|byte| unsafe { byte.assume_init() } == 0)
				.map(|nul| Written::Wrote(nul + 1))
				.ok_or(ByondError::UnknownByondError);
		}
		if len == 0 {
			return Err(ByondError::get_last_byond_error());
		}
		Ok(Written::Needs(len as usize))
	}
}

const STACK_LEN: usize = 256;

/// Lengths count the NUL.
enum Written {
	Wrote(usize),
	Needs(usize),
}
