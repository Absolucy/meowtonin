// SPDX-License-Identifier: 0BSD
use crate::{
	ByondError, ByondResult, ByondValue, ByondValueType,
	byond::{TO_STRING_LEN_FIXED, byond},
	from::string::not_a_string,
	sys::u4c,
};
use std::{
	ffi::{CStr, CString},
	fmt, io,
	marker::PhantomData,
	mem::{ManuallyDrop, MaybeUninit},
	path::Path,
	ptr, slice,
	sync::atomic::Ordering,
};

impl ByondValue {
	pub fn new_string(string: impl AsRef<[u8]>) -> Self {
		let bytes = string.as_ref();
		if bytes.len() < STACK_LEN {
			let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
			unsafe {
				ptr::copy_nonoverlapping(
					bytes.as_ptr(),
					stack.as_mut_ptr().cast::<u8>(),
					bytes.len(),
				);
				stack[bytes.len()].write(0);
				return Self::from_nul_terminated(slice::from_raw_parts(
					stack.as_ptr().cast(),
					bytes.len() + 1,
				));
			}
		}
		let mut heap = Vec::with_capacity(bytes.len() + 1);
		heap.extend_from_slice(bytes);
		heap.push(0);
		unsafe { Self::from_nul_terminated(&heap) }
	}

	/// Formats `value` straight into a NUL-terminated stack buffer (spilling to
	/// the heap at 256 bytes) and turns it into a BYOND string.
	#[inline]
	pub fn from_display(value: impl fmt::Display) -> Self {
		Self::new_string_with(|writer| {
			write!(writer, "{value}")
				.expect("a Display implementation returned an error unexpectedly");
		})
	}

	/// Builds a BYOND string by writing straight into a NUL-terminated stack
	/// buffer (spilling to the heap at 256 bytes).
	#[inline]
	pub fn new_string_with(f: impl FnOnce(&mut StringWriter<'_>)) -> Self {
		let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
		let mut writer = StringWriter::on_stack(&mut stack);
		f(&mut writer);
		writer.finish_in_place()
	}

	/// Fallible [`new_string_with`](Self::new_string_with).
	#[inline]
	pub fn try_new_string_with<T, E>(
		f: impl FnOnce(&mut StringWriter<'_>) -> Result<T, E>,
	) -> Result<Self, E> {
		let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
		let mut writer = StringWriter::on_stack(&mut stack);
		f(&mut writer)?;
		Ok(writer.finish_in_place())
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

/// Stack-buffered writer passed to [`ByondValue::new_string_with`] and
/// [`ByondValue::try_new_string_with`]. Writes into a 256-byte stack buffer
/// (spilling to the heap past 255 bytes) with one byte always reserved for the
/// trailing NUL BYOND expects.
pub struct StringWriter<'a> {
	// invariant: `ptr` points to `cap + 1` bytes (stack when `!on_heap`, Vec
	// allocation when `on_heap`), `len <= cap`, and `ptr[..len]` is initialized
	ptr: *mut u8,
	len: usize,
	cap: usize,
	on_heap: bool,
	_stack: PhantomData<&'a mut [MaybeUninit<u8>; STACK_LEN]>,
}

impl<'a> StringWriter<'a> {
	#[inline]
	fn on_stack(stack: &'a mut [MaybeUninit<u8>; STACK_LEN]) -> Self {
		Self {
			ptr: stack.as_mut_ptr().cast(),
			len: 0,
			cap: STACK_LEN - 1,
			on_heap: false,
			_stack: PhantomData,
		}
	}

	#[inline]
	#[must_use]
	pub fn len(&self) -> usize {
		self.len
	}

	#[inline]
	#[must_use]
	pub fn is_empty(&self) -> bool {
		self.len == 0
	}

	#[inline]
	#[must_use]
	pub fn as_bytes(&self) -> &[u8] {
		unsafe { slice::from_raw_parts(self.ptr, self.len) }
	}

	#[inline]
	#[must_use]
	pub fn as_mut_bytes(&mut self) -> &mut [u8] {
		unsafe { slice::from_raw_parts_mut(self.ptr, self.len) }
	}

	#[inline]
	pub fn push_byte(&mut self, byte: u8) {
		if self.len == self.cap {
			self.grow(1);
		}
		unsafe {
			*self.ptr.add(self.len) = byte;
		}
		self.len += 1;
	}

	#[inline]
	pub fn push_bytes(&mut self, bytes: &[u8]) {
		if self.cap - self.len < bytes.len() {
			self.grow(bytes.len());
		}
		unsafe {
			ptr::copy_nonoverlapping(bytes.as_ptr(), self.ptr.add(self.len), bytes.len());
		}
		self.len += bytes.len();
	}

	#[inline]
	pub fn push_str(&mut self, s: &str) {
		self.push_bytes(s.as_bytes());
	}

	#[inline]
	pub fn reserve(&mut self, additional: usize) {
		if self.cap - self.len < additional {
			self.grow(additional);
		}
	}

	#[inline]
	pub fn resize(&mut self, new_len: usize, value: u8) {
		if new_len > self.len {
			let extra = new_len - self.len;
			if self.cap - self.len < extra {
				self.grow(extra);
			}
			unsafe {
				ptr::write_bytes(self.ptr.add(self.len), value, extra);
			}
		}
		self.len = new_len;
	}

	#[inline]
	pub fn truncate(&mut self, new_len: usize) {
		if new_len < self.len {
			self.len = new_len;
		}
	}

	/// Formats arguments into this writer. Defined inherently so `write!(w,
	/// ...)` works without importing `fmt::Write` and never clashes with
	/// `io::Write`.
	#[inline]
	pub fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> fmt::Result {
		fmt::Write::write_fmt(self, args)
	}

	#[inline]
	fn finish_in_place(&mut self) -> ByondValue {
		unsafe {
			*self.ptr.add(self.len) = 0;
			ByondValue::from_nul_terminated(slice::from_raw_parts(self.ptr, self.len + 1))
		}
	}

	#[cold]
	#[inline(never)]
	fn grow(&mut self, additional: usize) {
		let needed = self
			.len
			.checked_add(additional)
			.and_then(|n| n.checked_add(1))
			.expect("string writer capacity overflow");
		if !self.on_heap {
			let cap = needed.max(STACK_LEN * 2);
			let mut heap = Vec::with_capacity(cap);
			heap.extend_from_slice(self.as_bytes());
			let mut heap = ManuallyDrop::new(heap);
			self.ptr = heap.as_mut_ptr();
			self.cap = heap.capacity() - 1;
			self.on_heap = true;
		} else {
			// clear on_heap before Vec takes ownership so an OOM unwind won't
			// double-free
			self.on_heap = false;
			let mut heap = unsafe { Vec::from_raw_parts(self.ptr, self.len, self.cap + 1) };
			heap.reserve(
				additional
					.checked_add(1)
					.expect("string writer capacity overflow"),
			);
			let mut heap = ManuallyDrop::new(heap);
			self.ptr = heap.as_mut_ptr();
			self.cap = heap.capacity() - 1;
			self.on_heap = true;
		}
	}
}

impl Drop for StringWriter<'_> {
	#[inline]
	fn drop(&mut self) {
		if self.on_heap {
			unsafe {
				drop(Vec::from_raw_parts(self.ptr, self.len, self.cap + 1));
			}
		}
	}
}

impl fmt::Write for StringWriter<'_> {
	#[inline]
	fn write_str(&mut self, s: &str) -> fmt::Result {
		self.push_str(s);
		Ok(())
	}

	#[inline]
	fn write_char(&mut self, c: char) -> fmt::Result {
		if c.is_ascii() {
			self.push_byte(c as u8);
		} else {
			let mut buf = [0u8; 4];
			self.push_str(c.encode_utf8(&mut buf));
		}
		Ok(())
	}
}

impl io::Write for StringWriter<'_> {
	#[inline]
	fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
		self.push_bytes(buf);
		Ok(buf.len())
	}

	#[inline]
	fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
		self.push_bytes(buf);
		Ok(())
	}

	#[inline]
	fn flush(&mut self) -> io::Result<()> {
		Ok(())
	}
}

/// Stack-first backing buffer used by `#[byond_fn]` for borrowed `&str`,
/// `&Path`, and `&[u8]` parameters.
#[doc(hidden)]
pub struct StrBuf {
	stack: [MaybeUninit<u8>; STACK_LEN],
	heap: Vec<u8>,
}

impl StrBuf {
	#[inline]
	pub const fn new() -> Self {
		Self {
			stack: [MaybeUninit::uninit(); STACK_LEN],
			heap: Vec::new(),
		}
	}

	#[inline]
	pub fn read_bytes(&mut self, value: &ByondValue) -> ByondResult<&[u8]> {
		match value.get_type() {
			ByondValueType::String => self.read_string_bytes(value),
			ByondValueType::Null => Ok(&[]),
			other => Err(not_a_string(other)),
		}
	}

	#[inline]
	pub fn read_opt_bytes(&mut self, value: &ByondValue) -> ByondResult<Option<&[u8]>> {
		if value.is_null() {
			return Ok(None);
		}
		self.read_bytes(value).map(Some)
	}

	#[inline]
	pub fn read_str(&mut self, value: &ByondValue) -> ByondResult<&str> {
		match value.get_type() {
			ByondValueType::String => self.read_string_str(value),
			ByondValueType::Null => Ok(""),
			other => Err(not_a_string(other)),
		}
	}

	#[inline]
	pub fn read_opt_str(&mut self, value: &ByondValue) -> ByondResult<Option<&str>> {
		if value.is_null() {
			return Ok(None);
		}
		self.read_str(value).map(Some)
	}

	#[inline]
	pub fn read_path(&mut self, value: &ByondValue) -> ByondResult<&Path> {
		self.read_str(value).map(Path::new)
	}

	#[inline]
	pub fn read_opt_path(&mut self, value: &ByondValue) -> ByondResult<Option<&Path>> {
		self.read_opt_str(value).map(|opt| opt.map(Path::new))
	}

	fn read_string_bytes(&mut self, value: &ByondValue) -> ByondResult<&[u8]> {
		match unsafe { value.write_text(self.stack.as_mut_ptr(), STACK_LEN) }? {
			Written::Wrote(len) => {
				Ok(unsafe { slice::from_raw_parts(self.stack.as_ptr().cast(), len - 1) })
			}
			Written::Needs(len) => self.read_heap_bytes(value, len),
		}
	}

	#[cold]
	#[inline(never)]
	fn read_heap_bytes(&mut self, value: &ByondValue, len: usize) -> ByondResult<&[u8]> {
		self.heap.clear();
		self.heap.reserve(len);
		value.append_text(&mut self.heap, false)?;
		Ok(&self.heap)
	}

	fn read_string_str(&mut self, value: &ByondValue) -> ByondResult<&str> {
		match unsafe { value.write_text(self.stack.as_mut_ptr(), STACK_LEN) }? {
			Written::Wrote(len) => {
				let bytes = unsafe { slice::from_raw_parts(self.stack.as_ptr().cast(), len - 1) };
				if std::str::from_utf8(bytes).is_ok() {
					return Ok(unsafe { std::str::from_utf8_unchecked(bytes) });
				}
				self.finish_invalid_utf8_from_stack(len - 1)
			}
			Written::Needs(len) => self.read_heap_str(value, len),
		}
	}

	#[cold]
	#[inline(never)]
	fn finish_invalid_utf8_from_stack(&mut self, len: usize) -> ByondResult<&str> {
		if !cfg!(feature = "lossy-utf8") {
			return Err(ByondError::NonUtf8String);
		}
		let bytes = unsafe { slice::from_raw_parts(self.stack.as_ptr().cast(), len) };
		self.heap = String::from_utf8_lossy(bytes).into_owned().into_bytes();
		Ok(unsafe { std::str::from_utf8_unchecked(&self.heap) })
	}

	#[cold]
	#[inline(never)]
	fn read_heap_str(&mut self, value: &ByondValue, len: usize) -> ByondResult<&str> {
		self.heap.clear();
		self.heap.reserve(len);
		value.append_text(&mut self.heap, false)?;
		if std::str::from_utf8(&self.heap).is_ok() {
			return Ok(unsafe { std::str::from_utf8_unchecked(&self.heap) });
		}
		if !cfg!(feature = "lossy-utf8") {
			return Err(ByondError::NonUtf8String);
		}
		self.heap = String::from_utf8_lossy(&self.heap)
			.into_owned()
			.into_bytes();
		Ok(unsafe { std::str::from_utf8_unchecked(&self.heap) })
	}
}

impl Default for StrBuf {
	#[inline]
	fn default() -> Self {
		Self::new()
	}
}

#[cfg(test)]
mod tests {
	use super::{STACK_LEN, StringWriter};
	use std::{fmt::Write as _, io::Write as _, mem::MaybeUninit};

	#[test]
	fn writer_stays_on_stack_up_to_255_bytes() {
		let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
		let mut w = StringWriter::on_stack(&mut stack);
		assert!(w.is_empty());
		assert_eq!(w.len(), 0);
		assert_eq!(w.as_bytes(), b"");

		w.push_str("meow");
		w.push_byte(b'!');
		assert_eq!(w.as_bytes(), b"meow!");
		assert!(!w.on_heap);

		// fill right up to 255 bytes (256th byte reserved for NUL)
		let fill = vec![b'a'; STACK_LEN - 1 - w.len()];
		w.push_bytes(&fill);
		assert_eq!(w.len(), STACK_LEN - 1);
		assert!(!w.on_heap);
		assert_eq!(&w.as_bytes()[..5], b"meow!");
		assert!(w.as_bytes()[5..].iter().all(|&b| b == b'a'));

		// 1 more byte spills to heap without losing existing bytes
		w.push_byte(b'z');
		assert_eq!(w.len(), STACK_LEN);
		assert!(w.on_heap);
		assert_eq!(&w.as_bytes()[..5], b"meow!");
		assert_eq!(w.as_bytes()[STACK_LEN - 1], b'z');

		// growing again while already on heap preserves everything
		w.push_bytes(&vec![b'q'; 1000]);
		assert_eq!(w.len(), STACK_LEN + 1000);
		assert!(w.on_heap);
		assert_eq!(&w.as_bytes()[..5], b"meow!");
		assert_eq!(w.as_bytes()[STACK_LEN - 1], b'z');
		assert!(w.as_bytes()[STACK_LEN..].iter().all(|&b| b == b'q'));
	}

	#[test]
	fn writer_fmt_and_io_write() {
		let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
		let mut w = StringWriter::on_stack(&mut stack);
		write!(w, "{}.{:06}", 1700000000u64, 42u32).unwrap();
		w.write_char(' ').unwrap();
		w.write_char('é').unwrap();
		w.write_all(b" ok").unwrap();
		assert_eq!(w.as_bytes(), "1700000000.000042 é ok".as_bytes());
		assert!(!w.on_heap);
	}

	#[test]
	fn writer_reserve_resize_truncate() {
		let mut stack = [MaybeUninit::<u8>::uninit(); STACK_LEN];
		let mut w = StringWriter::on_stack(&mut stack);
		w.push_str("abc");
		w.resize(6, b'x');
		assert_eq!(w.as_bytes(), b"abcxxx");
		w.as_mut_bytes()[3..6].copy_from_slice(b"def");
		assert_eq!(w.as_bytes(), b"abcdef");
		w.truncate(4);
		assert_eq!(w.as_bytes(), b"abcd");
		assert!(!w.on_heap);

		// resize across spill boundary
		w.resize(300, b'q');
		assert!(w.on_heap);
		assert_eq!(w.len(), 300);
		assert_eq!(&w.as_bytes()[..4], b"abcd");
		assert!(w.as_bytes()[4..].iter().all(|&b| b == b'q'));
		w.truncate(10);
		assert_eq!(w.len(), 10);

		// reserve across spill boundary from stack
		let mut stack2 = [MaybeUninit::<u8>::uninit(); STACK_LEN];
		let mut w2 = StringWriter::on_stack(&mut stack2);
		w2.push_str("hi");
		w2.reserve(300);
		assert!(w2.on_heap);
		assert_eq!(w2.as_bytes(), b"hi");
	}
}
