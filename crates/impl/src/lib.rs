// SPDX-License-Identifier: 0BSD
mod metadata;

use darling::FromMeta;
use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;
use quote::{ToTokens, quote};
use syn::{
	GenericArgument, ItemFn, PatType, PathArguments, ReturnType, Type, parse_macro_input,
	spanned::Spanned,
};

#[derive(Debug, FromMeta, Clone)]
#[darling(derive_syn_parse)]
struct ByondFnArgs {
	#[darling(default)]
	variadic: bool,
	#[darling(default)]
	debug_log: bool,
	name: Option<String>,
}

#[derive(Clone, Copy)]
enum BorrowedRef {
	ByondValue,
	Str,
	Path,
	Bytes,
}

fn is_shared_ref(ty: &Type) -> bool {
	matches!(ty, Type::Reference(reference) if reference.mutability.is_none())
}

fn borrowed_ref(ty: &Type) -> Option<BorrowedRef> {
	let Type::Reference(reference) = ty else {
		return None;
	};
	if reference.mutability.is_some() {
		return None;
	}
	match &*reference.elem {
		Type::Slice(slice) if is_named(&slice.elem, "u8") => Some(BorrowedRef::Bytes),
		elem if is_named(elem, "str") => Some(BorrowedRef::Str),
		elem if is_named(elem, "Path") => Some(BorrowedRef::Path),
		_ => Some(BorrowedRef::ByondValue),
	}
}

fn is_named(ty: &Type, name: &str) -> bool {
	let Type::Path(path) = ty else {
		return false;
	};
	path.qself.is_none()
		&& path
			.path
			.segments
			.last()
			.is_some_and(|segment| segment.ident == name)
}

/// The type argument of `Name<T>` (or `Name<'_, T>`), if `ty` is a path
/// ending in `name`.
fn generic_arg<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
	if !is_named(ty, name) {
		return None;
	}
	let Type::Path(path) = ty else {
		return None;
	};
	let PathArguments::AngleBracketed(args) = &path.path.segments.last()?.arguments else {
		return None;
	};
	args.args.iter().find_map(|arg| match arg {
		GenericArgument::Type(ty) => Some(ty),
		_ => None,
	})
}

fn arg_error_message(param: &PatType, idx: usize) -> String {
	format!(
		"failed to parse argument {idx} ({pat}: {ty})",
		idx = idx + 1,
		pat = param.pat.to_token_stream(),
		ty = metadata::tidy_signature(&param.ty.to_token_stream()),
	)
}

fn generate_str_buf_arg(
	param: &PatType,
	idx: usize,
	arg_name: &syn::Ident,
	parsed_name: &syn::Ident,
	method: &str,
) -> (TokenStream2, TokenStream2) {
	let buf_name = syn::Ident::new(&format!("__buf_{idx}"), param.pat.span());
	let method_ident = syn::Ident::new(method, proc_macro2::Span::call_site());
	let error_message = arg_error_message(param, idx);
	let parse = quote! {
		let mut #buf_name = ::meowtonin::value::string::StrBuf::new();
		let #parsed_name = #buf_name.#method_ident(#arg_name)
			.map_err(|err| ::std::format!("{}: {}", #error_message, err))?;
	};
	(parse, quote! { #parsed_name })
}

/// Generates the code that turns one borrowed argument into what the original
/// function takes, and the expression the wrapper passes it as.
fn generate_arg(param: &PatType, idx: usize) -> (TokenStream2, TokenStream2) {
	let PatType { pat, ty, .. } = param;
	let arg_name = syn::Ident::new(&format!("__arg_{idx}"), pat.span());
	let parsed_name = syn::Ident::new(&format!("__parsed_{idx}"), pat.span());

	// argv outlives the call, so &ByondValue borrows it directly;
	// &str/&Path/&[u8] read into a stack buffer on the wrapper frame instead of
	// heap-allocating
	if let Some(kind) = borrowed_ref(ty) {
		return match kind {
			BorrowedRef::ByondValue => (quote! {}, quote! { #arg_name }),
			BorrowedRef::Str => {
				generate_str_buf_arg(param, idx, &arg_name, &parsed_name, "read_str")
			}
			BorrowedRef::Path => {
				generate_str_buf_arg(param, idx, &arg_name, &parsed_name, "read_path")
			}
			BorrowedRef::Bytes => {
				generate_str_buf_arg(param, idx, &arg_name, &parsed_name, "read_bytes")
			}
		};
	}
	if let Some(kind) = generic_arg(ty, "Option").and_then(borrowed_ref) {
		return match kind {
			BorrowedRef::ByondValue => {
				let parse = quote! {
					let #parsed_name = if #arg_name.is_null() {
						::std::option::Option::None
					} else {
						::std::option::Option::Some(#arg_name)
					};
				};
				(parse, quote! { #parsed_name })
			}
			BorrowedRef::Str => {
				generate_str_buf_arg(param, idx, &arg_name, &parsed_name, "read_opt_str")
			}
			BorrowedRef::Path => {
				generate_str_buf_arg(param, idx, &arg_name, &parsed_name, "read_opt_path")
			}
			BorrowedRef::Bytes => {
				generate_str_buf_arg(param, idx, &arg_name, &parsed_name, "read_opt_bytes")
			}
		};
	}
	// only Cow<ByondValue>: Cow<str> and friends still go through FromByond
	if generic_arg(ty, "Cow").is_some_and(|inner| is_named(inner, "ByondValue")) {
		let parse = quote! {
			let #parsed_name = ::std::borrow::Cow::Borrowed(#arg_name);
		};
		return (parse, quote! { #parsed_name });
	}

	let error_message = arg_error_message(param, idx);
	let parse = quote! {
		let #parsed_name: #ty = <#ty as ::meowtonin::FromByond>::from_byond_ref(#arg_name)
			.map_err(|err| ::std::format!("{}: {}", #error_message, err))?;
	};
	(parse, quote! { #parsed_name })
}

/// Generates the return type conversion code based on the function's return
/// type
fn generate_return_conversion(ret_type: &ReturnType) -> TokenStream2 {
	match ret_type {
		ReturnType::Default => quote! {
			Ok(::meowtonin::ByondValue::NULL)
		},
		ReturnType::Type(_, ty) => {
			let ty_name = quote!(#ty).to_string();
			if ty_name.contains("Result") {
				quote! {
					ret
						.map_err(::std::boxed::Box::from)
						.and_then(|inner_ret| ::meowtonin::ByondValue::new_value(inner_ret)
							.map_err(::std::boxed::Box::from))
				}
			} else {
				quote! {
					::meowtonin::ByondValue::new_value(ret).map_err(::std::boxed::Box::from)
				}
			}
		}
	}
}

/// Generates the wrapper function that handles argument parsing, calls the
/// original function, and converts its return value
fn generate_wrapper_fn(
	wrapper_ident: &syn::Ident,
	func_name: &syn::Ident,
	params: &[&PatType],
	output: &ReturnType,
	args: &ByondFnArgs,
	borrowed_variadic: bool,
	awaits: bool,
) -> TokenStream2 {
	let return_conversion = generate_return_conversion(output);
	let fixed = if args.variadic {
		&params[..params.len() - 1]
	} else {
		params
	};
	let (parsers, mut call_args): (Vec<_>, Vec<_>) = fixed
		.iter()
		.enumerate()
		.map(|(idx, param)| generate_arg(param, idx))
		.unzip();
	let mut wrapper_params = (0..fixed.len())
		.map(|idx| {
			let name = syn::Ident::new(&format!("__arg_{idx}"), proc_macro2::Span::call_site());
			quote! { #name: &::meowtonin::ByondValue }
		})
		.collect::<Vec<_>>();
	if args.variadic {
		wrapper_params.push(quote! { __rest: &[::meowtonin::ByondValue] });
		call_args.push(if borrowed_variadic {
			quote! { __rest }
		} else {
			quote! { __rest.to_vec() }
		});
	}
	if awaits {
		wrapper_params.push(quote! { __callee: ::meowtonin::sync::ByondCallee });
		call_args.push(quote! { __callee });
	}

	// omit `: #return_type` on `ret` so lifetime-parameterized returns like
	// `Cow<'a, str>` or `&'a str` can borrow straight from the stack StrBufs
	let call_and_convert = match output {
		ReturnType::Default => quote! {
			super::#func_name(#(#call_args),*);
			#return_conversion
		},
		ReturnType::Type(_, _) => quote! {
			let ret = super::#func_name(#(#call_args),*);
			#return_conversion
		},
	};

	// has to be `super::`, a bare name would find the export below it instead
	quote! {
		fn #wrapper_ident(#(#wrapper_params),*)
			-> ::std::result::Result<::meowtonin::ByondValue, ::std::boxed::Box<dyn ::std::error::Error>>
		{
			#(#parsers)*

			#call_and_convert
		}
	}
}

fn generate_debug_msg(func_name: &str, msg_type: &str, args: &ByondFnArgs) -> TokenStream2 {
	if !args.debug_log {
		return quote! {};
	}
	let msg = format!("debug: {func_name} {msg_type}");
	quote! {
		{ println!(#msg) };
	}
}

/// Generates the FFI export function that handles panic catching and error
/// conversion
fn generate_export_fn(
	func_name: &syn::Ident,
	wrapper_ident: &syn::Ident,
	fixed_len: usize,
	args: &ByondFnArgs,
	awaits: bool,
) -> TokenStream2 {
	let func_name_str = func_name.to_string();

	let debug_start = generate_debug_msg(&func_name_str, "start", args);
	let debug_end = generate_debug_msg(&func_name_str, "end", args);
	let debug_crash = generate_debug_msg(&func_name_str, "CRASH!!!", args);

	let let_args = if args.variadic || fixed_len > 0 {
		quote! {
			let __args = unsafe { ::meowtonin::borrow_args(__argc, __argv) };
		}
	} else {
		quote! {}
	};

	let mut call_args = (0..fixed_len)
		.map(|idx| {
			quote! {
				__args.get(#idx).unwrap_or(&::meowtonin::ByondValue::NULL)
			}
		})
		.collect::<Vec<_>>();
	if args.variadic {
		// get, not index: DM can pass fewer args than there are fixed params
		call_args.push(quote! { __args.get(#fixed_len..).unwrap_or(&[]) });
	}
	if awaits {
		call_args.push(quote! { __callee });
	}
	let do_call = quote! {
		#wrapper_ident(#(#call_args),*)
	};

	if awaits {
		return quote! {
			#[unsafe(no_mangle)]
			#[inline(never)]
			pub unsafe extern "C-unwind" fn #func_name(
				__argc: ::meowtonin::sys::u4c,
				__argv: *mut ::meowtonin::sys::CByondValue,
				__callee: ::meowtonin::sys::CByondValue,
			) {
				::meowtonin::setup_once();
				let __callee = unsafe { ::meowtonin::sync::ByondCallee::from_raw(__callee) };
				#debug_start
				#let_args
				let __error = match ::std::panic::catch_unwind(move || {
					#do_call
				}) {
					Ok(Ok(_)) => {
						#debug_end
						return;
					}
					Ok(Err(err)) => format!("{}: {}", #func_name_str, err),
					Err(_err) => ::meowtonin::panic::get_stack_trace()
						.unwrap_or_else(|| "unknown error".to_owned()),
				};
				#debug_crash
				::meowtonin::sync::report_await_error(__error);
			}
		};
	}

	quote! {
		#[unsafe(no_mangle)]
		#[inline(never)]
		pub unsafe extern "C-unwind" fn #func_name(
			__argc: ::meowtonin::sys::u4c,
			__argv: *mut ::meowtonin::sys::CByondValue
		) -> ::meowtonin::sys::CByondValue {
			::meowtonin::setup_once();
			let __retval: std::result::Result<::meowtonin::ByondValue, std::string::String>;
			{
				#debug_start
				#let_args

				match ::std::panic::catch_unwind(move || {
					#do_call
				}) {
					Ok(Ok(value)) => {
						__retval = Ok(value);
					},
					Ok(Err(err)) => {
						__retval = Err(format!("{}: {}", #func_name_str, err));
					},
					Err(_err) => match ::meowtonin::panic::get_stack_trace() {
						Some(message) => {
							__retval = Err(message);
						}
						None => {
							__retval = Err("unknown error".to_owned());
						}
					}
				}
			}
			match __retval {
				Ok(value) => {
					#debug_end
					value.detach()
				},
				Err(error) => {
					#debug_crash
					::meowtonin::panic::byond_crash(error)
				}
			}
		}
	}
}

/// Main proc macro attribute that generates BYOND FFI bindings
///
/// With `variadic`, the last parameter (`Vec<ByondValue>` or `&[ByondValue]`)
/// gets every argument after the ones the parameters before it take.
///
/// A function whose last parameter is a `ByondCallee` becomes a
/// `byond,await:` export: the calling proc sleeps until the callee is finished.
/// It must return `()`. **Needs BYOND 516.1690 or later**, or 516.1689 through
/// the procs `generate_dm` writes; see `ByondCallee`.
#[proc_macro_attribute]
pub fn byond_fn(attr: TokenStream, item: TokenStream) -> TokenStream {
	let args: ByondFnArgs = match syn::parse(attr) {
		Ok(v) => v,
		Err(e) => {
			return e.to_compile_error().into();
		}
	};

	let mut func = parse_macro_input!(item as ItemFn);
	let param_docs = metadata::take_param_docs(&mut func);

	let func_name = &func.sig.ident;
	let wrapper_name = format!("__byond_{func_name}_inner");
	let wrapper_ident = syn::Ident::new(&wrapper_name, func_name.span());

	let mod_name = format!("__byond_export_{func_name}");
	let mod_ident = syn::Ident::new(&mod_name, func_name.span());

	let mut params = metadata::typed_params(&func);
	let callees = params
		.iter()
		.filter(|param| is_named(&param.ty, "ByondCallee"))
		.collect::<Vec<_>>();
	if let Some(callee) = callees.get(1) {
		return syn::Error::new_spanned(callee, "only one `ByondCallee` parameter is allowed")
			.to_compile_error()
			.into();
	}
	let awaits = !callees.is_empty();
	if awaits {
		let callee = *callees[0];
		let error = if !std::ptr::eq(callee, *params.last().unwrap()) {
			Some((
				callee.to_token_stream(),
				"`ByondCallee` has to be the last parameter",
			))
		} else if args.variadic {
			Some((
				callee.to_token_stream(),
				"`variadic` functions can't take a `ByondCallee`",
			))
		} else if let ReturnType::Type(_, ty) = &func.sig.output {
			Some((
				ty.to_token_stream(),
				"await functions return `()`, wake the proc through the `ByondCallee` instead",
			))
		} else {
			None
		};
		if let Some((tokens, message)) = error {
			return syn::Error::new_spanned(tokens, message)
				.to_compile_error()
				.into();
		}
		params.pop();
	}
	if args.variadic && params.is_empty() {
		return syn::Error::new_spanned(
			&func.sig,
			"`variadic` functions need a trailing `Vec<ByondValue>` or `&[ByondValue]` parameter",
		)
		.to_compile_error()
		.into();
	}
	let borrowed_variadic =
		args.variadic && params.last().is_some_and(|param| is_shared_ref(&param.ty));
	let wrapper_fn = generate_wrapper_fn(
		&wrapper_ident,
		func_name,
		&params,
		&func.sig.output,
		&args,
		borrowed_variadic,
		awaits,
	);

	let export_fn = generate_export_fn(
		func_name,
		&wrapper_ident,
		params.len() - usize::from(args.variadic),
		&args,
		awaits,
	);

	let dm_name = args.name.clone().unwrap_or_else(|| func_name.to_string());
	let submit =
		metadata::submit_tokens(&func, &params, &param_docs, &dm_name, args.variadic, awaits);

	quote! {
		#func

		#[doc(hidden)]
		mod #mod_ident {
			use super::*;

			#wrapper_fn
			#export_fn
			#submit
		}
	}
	.into()
}
