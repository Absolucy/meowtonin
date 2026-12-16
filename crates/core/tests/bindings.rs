// SPDX-License-Identifier: 0BSD
use meowtonin::{ByondValue, bindings::generate_dm, byond_fn, sync::ByondCallee};
use std::{borrow::Cow, path::Path};

/// Adds two numbers.
///
/// Cats only.
#[byond_fn(name = "test_lib_add")]
fn add(
	/// the first number
	a: f32,
	/// the second number
	b: f32,
) -> f32 {
	a + b
}

#[byond_fn(variadic)]
fn log_all(args: Vec<ByondValue>) {
	let _ = args;
}

#[byond_fn]
fn ping() {}

/// Says hi.
#[byond_fn]
fn greet(
	name: String,
	/// what to say
	greeting: Option<String>,
	mark: Option<String>,
) -> String {
	format!("{greeting:?} {name}{mark:?}")
}

#[byond_fn]
fn ignore_first(_: f32, mut count: f32) -> f32 {
	count += 1.0;
	count
}

#[byond_fn]
fn borrow_all(target: &ByondValue, copy: Cow<ByondValue>, extra: Option<&ByondValue>) -> bool {
	target.is_equivalent(&copy) && extra.is_none()
}

#[byond_fn(variadic)]
fn count_borrowed(args: &[ByondValue]) -> usize {
	args.len()
}

#[byond_fn(variadic)]
fn tag_all(prefix: String, rest: &[ByondValue]) -> String {
	format!("{prefix}{}", rest.len())
}

#[byond_fn(variadic)]
fn keep_rest(target: &ByondValue, rest: Vec<ByondValue>) -> bool {
	rest.iter().any(|value| value.is_equivalent(target))
}

/// Adds two numbers, eventually.
#[byond_fn]
fn slow_add(a: f32, b: Option<f32>, callee: ByondCallee) {
	callee.spawn(move || a + b.unwrap_or_default());
}

#[byond_fn]
fn borrow_text<'a>(
	text: &'a str,
	path: &Path,
	bytes: &[u8],
	extra: Option<&str>,
	opt_path: Option<&Path>,
	opt_bytes: Option<&[u8]>,
) -> Cow<'a, str> {
	let _ = (path, bytes, opt_path, opt_bytes);
	match extra {
		Some(suffix) => Cow::Owned(format!("{text}{suffix}")),
		None => Cow::Borrowed(text),
	}
}

#[byond_fn]
fn trim_borrow(text: &str) -> Result<&str, String> {
	Ok(text.trim())
}

#[test]
fn generated_dm_matches() {
	assert_eq!(
		generate_dm("test_lib"),
		include_str!("bindings.expected.dm")
	);
}
