//! The Converter: a Lua Definition or scraper result into owned values.
//!
//! The module reads Lua through the [`source::Source`] trait, so the same rules
//! run over a real `mlua` value or an owned tree. Action tables live in
//! [`action`]; the Element walk lives in [`elements`].

pub(crate) mod action;
pub(crate) mod elements;
pub(crate) mod path;
pub(crate) mod source;
pub(crate) mod template_props;

#[allow(unused_imports)]
pub(crate) use elements::{convert, convert_with_dir, convert_with_issued};

#[cfg(test)]
mod tests;
