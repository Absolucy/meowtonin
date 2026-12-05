// SPDX-License-Identifier: 0BSD
use crate::{ByondError, ByondResult, ByondValue, ByondValueType, FromByond};
use std::{
	borrow::Cow,
	ffi::{CStr, CString},
	mem::MaybeUninit,
	path::PathBuf,
};

fn not_a_string(got: ByondValueType) -> ByondError {
	ByondError::InvalidConversion {
		expected: Cow::Borrowed("string"),
		got: got.name(),
	}
}

// keep the type check before get_string, ToString on an object can run DM code
impl FromByond for CString {
	const CONVERTS_WITHOUT_DM: bool = true;

	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		match value.get_type() {
			ByondValueType::String => {
				let mut stack = [MaybeUninit::uninit(); 256];
				Ok(match value.string_bytes_with_nul(&mut stack)? {
					Cow::Borrowed(bytes) => {
						unsafe { CStr::from_bytes_with_nul_unchecked(bytes) }.to_owned()
					}
					Cow::Owned(bytes) => unsafe { CString::from_vec_with_nul_unchecked(bytes) },
				})
			}
			ByondValueType::Null => Ok(CString::default()),
			other => Err(not_a_string(other)),
		}
	}
}

impl FromByond for String {
	const CONVERTS_WITHOUT_DM: bool = true;

	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		match value.get_type() {
			ByondValueType::String => value.get_string(),
			ByondValueType::Null => Ok(String::new()),
			other => Err(not_a_string(other)),
		}
	}
}

impl FromByond for PathBuf {
	const CONVERTS_WITHOUT_DM: bool = true;

	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		String::from_byond_ref(value).map(PathBuf::from)
	}
}
