// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The core of the mypy plugin for Odoo.
//!
//! `om_struct` knows what models consist of, this crate decides what mypy needs from it, and the
//! package `om_mypy` hands the answer over to mypy.

mod check;
mod core;
mod domain;
mod field;
mod layout;
mod names;
mod orm;
mod source;

/// The compiled part of the package `om_mypy`.
#[pyo3::pymodule]
mod _native {
    #[pymodule_export]
    #[expect(non_upper_case_globals, reason = "a name of Python")]
    const __version__: &str = env!("CARGO_PKG_VERSION");

    #[pymodule_export]
    use crate::check::Finding;
    #[pymodule_export]
    use crate::core::{Core, Records};
    #[pymodule_export]
    use crate::field::FieldType;
    #[pymodule_export]
    use crate::layout::lay_out;
}
