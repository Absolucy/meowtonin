// SPDX-License-Identifier: 0BSD
use crate::{
	ByondError, ByondResult, ByondValue, ByondValueType,
	sys::{ByondValueData, CByondValue},
};
use std::borrow::Cow;

impl ByondValue {
	pub fn new_num<Num>(num: Num) -> Self
	where
		Num: Into<f32>,
	{
		// old version kept commented just in case it's needed later
		/*
		let mut value = MaybeUninit::zeroed();
		byond().ByondValue_SetNum(value.as_mut_ptr(), num.into());
		Self(value.assume_init()) // numbers are not refcounted
		*/

		Self(CByondValue {
			type_: ByondValueType::Number.0,
			junk1: 0,
			junk2: 0,
			junk3: 0,
			data: ByondValueData { num: num.into() },
		})
	}

	pub fn get_number(&self) -> ByondResult<f32> {
		if self.is_number() {
			// old version kept commented just in case it's needed later
			/* Ok(unsafe { byond().ByondValue_GetNum(&self.0) }) */
			Ok(unsafe { self.0.data.num })
		} else {
			Err(ByondError::InvalidConversion {
				expected: Cow::Borrowed("number"),
				got: self.get_type().name(),
			})
		}
	}
}
