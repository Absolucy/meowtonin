// SPDX-License-Identifier: 0BSD
use crate::{ByondError, ByondResult, ByondValue, ToByond};
use std::{
	borrow::Cow,
	ffi::{CStr, CString, OsStr, OsString},
	path::{Path, PathBuf},
};

impl ToByond for &String {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		self.as_str().to_byond()
	}
}

impl ToByond for String {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		self.as_str().to_byond()
	}

	fn into_byond_cow<'a>(self) -> ByondResult<Cow<'a, ByondValue>> {
		Ok(Cow::Owned(ByondValue::new_string_owned(self)))
	}
}

impl ToByond for &CStr {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		Ok(unsafe { ByondValue::from_nul_terminated(self.to_bytes_with_nul()) })
	}
}

impl ToByond for CString {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		self.as_c_str().to_byond()
	}
}

impl ToByond for &str {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		Ok(ByondValue::new_string(*self))
	}
}

impl ToByond for Cow<'_, str> {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		Ok(ByondValue::new_string(self.as_ref()))
	}

	fn into_byond_cow<'a>(self) -> ByondResult<Cow<'a, ByondValue>>
	where
		Self: 'a,
	{
		Ok(Cow::Owned(match self {
			Cow::Borrowed(string) => ByondValue::new_string(string),
			Cow::Owned(string) => ByondValue::new_string_owned(string),
		}))
	}
}

impl ToByond for &Path {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		self.to_str()
			.map(ByondValue::new_string)
			.ok_or(ByondError::NonUtf8String)
	}
}

impl ToByond for PathBuf {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		self.as_path().to_byond()
	}

	fn into_byond_cow<'a>(self) -> ByondResult<Cow<'a, ByondValue>> {
		self.into_os_string().into_byond_cow()
	}
}

impl ToByond for OsString {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		self.as_os_str().to_byond()
	}

	fn into_byond_cow<'a>(self) -> ByondResult<Cow<'a, ByondValue>> {
		self.into_string()
			.map(|string| Cow::Owned(ByondValue::new_string_owned(string)))
			.map_err(|_| ByondError::NonUtf8String)
	}
}

impl ToByond for &OsStr {
	fn to_byond(&self) -> ByondResult<ByondValue> {
		self.to_str()
			.map(ByondValue::new_string)
			.ok_or(ByondError::NonUtf8String)
	}
}
