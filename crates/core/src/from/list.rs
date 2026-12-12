// SPDX-License-Identifier: 0BSD
use crate::{ByondError, ByondResult, ByondValue, FromByond};
use std::{
	borrow::Cow,
	collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
	hash::{BuildHasher, Hash},
	rc::Rc,
	sync::Arc,
};

impl<Value> FromByond for Vec<Value>
where
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		value.collect_values()
	}
}

impl<Key, Value> FromByond for Vec<(Key, Value)>
where
	Key: FromByond,
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		value
			.iter()?
			.map(|(key, value)| Ok((Key::from_byond(key)?, Value::from_byond(value)?)))
			.collect()
	}
}

impl<const LENGTH: usize, Value> FromByond for [Value; LENGTH]
where
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		let items: Vec<Value> = value.collect_values()?;
		items
			.try_into()
			.map_err(|items: Vec<Value>| ByondError::InvalidConversion {
				expected: Cow::Owned(format!("list of length {LENGTH}")),
				got: Cow::Owned(format!("list of length {}", items.len())),
			})
	}
}

impl<const LENGTH: usize, Key, Value> FromByond for [(Key, Value); LENGTH]
where
	Key: FromByond,
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		let items = Vec::<(Key, Value)>::from_byond_ref(value)?;
		items
			.try_into()
			.map_err(|items: Vec<(Key, Value)>| ByondError::InvalidConversion {
				expected: Cow::Owned(format!("list of length {LENGTH}")),
				got: Cow::Owned(format!("list of length {}", items.len())),
			})
	}
}

impl<Value> FromByond for Box<[Value]>
where
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		Vec::<Value>::from_byond_ref(value).map(Into::into)
	}
}

impl<Value> FromByond for Rc<[Value]>
where
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		Vec::<Value>::from_byond_ref(value).map(Into::into)
	}
}

impl<Value> FromByond for Arc<[Value]>
where
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		Vec::<Value>::from_byond_ref(value).map(Into::into)
	}
}

impl<Key, Value> FromByond for Box<[(Key, Value)]>
where
	Key: FromByond,
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		Vec::<(Key, Value)>::from_byond_ref(value).map(Into::into)
	}
}

impl<Key, Value> FromByond for Rc<[(Key, Value)]>
where
	Key: FromByond,
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		Vec::<(Key, Value)>::from_byond_ref(value).map(Into::into)
	}
}

impl<Key, Value> FromByond for Arc<[(Key, Value)]>
where
	Key: FromByond,
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		Vec::<(Key, Value)>::from_byond_ref(value).map(Into::into)
	}
}

impl<Value> FromByond for VecDeque<Value>
where
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		value.collect_values()
	}
}

impl<Key, Value> FromByond for VecDeque<(Key, Value)>
where
	Key: FromByond,
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		value
			.iter()?
			.map(|(key, value)| Ok((Key::from_byond(key)?, Value::from_byond(value)?)))
			.collect()
	}
}

impl<Key, Value, Hasher> FromByond for HashMap<Key, Value, Hasher>
where
	Key: FromByond + Hash + Eq,
	Value: FromByond,
	Hasher: BuildHasher + Default,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		let mut out = HashMap::with_capacity_and_hasher(value.length()?, Hasher::default());
		for (key, value) in value.iter()? {
			out.insert(Key::from_byond(key)?, Value::from_byond(value)?);
		}
		Ok(out)
	}
}

impl<Value, Hasher> FromByond for HashSet<Value, Hasher>
where
	Value: FromByond + Hash + Eq,
	Hasher: BuildHasher + Default,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		value.collect_values()
	}
}

impl<Key, Value> FromByond for BTreeMap<Key, Value>
where
	Key: FromByond + Ord,
	Value: FromByond,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		let mut out = BTreeMap::new();
		for (key, value) in value.iter()? {
			out.insert(Key::from_byond(key)?, Value::from_byond(value)?);
		}
		Ok(out)
	}
}

impl<Value> FromByond for BTreeSet<Value>
where
	Value: FromByond + Eq + Ord,
{
	fn from_byond(value: ByondValue) -> ByondResult<Self> {
		Self::from_byond_ref(&value)
	}

	fn from_byond_ref(value: &ByondValue) -> ByondResult<Self> {
		value.collect_values()
	}
}
