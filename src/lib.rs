// Copyright 2026 Taras Shabaranskyi
// SPDX-License-Identifier: Apache-2.0

//! The core of the mypy plugin for Odoo.
//!
//! `om_struct` knows what models consist of, this crate decides what mypy needs from it, and the
//! package `om_mypy` hands the answer over to mypy.

mod calls;
mod check;
mod compared;
mod controllers;
mod core;
mod data;
mod domain;
mod field;
mod hooks;
mod layout;
mod lines;
mod made;
mod names;
mod opened;
mod orm;
mod passed;
mod reader;
mod searches;
mod source;
mod sql;
mod stamp;
mod stub;
mod written;
mod xml;

/// The compiled part of the package `om_mypy`.
#[pyo3::pymodule]
mod _native {
    use std::path::PathBuf;

    use pyo3::prelude::*;

    #[pymodule_export]
    #[expect(non_upper_case_globals, reason = "a name of Python")]
    const __version__: &str = env!("CARGO_PKG_VERSION");

    #[pymodule_export]
    use crate::calls::Checked;
    #[pymodule_export]
    use crate::check::Finding;
    #[pymodule_export]
    use crate::core::{Core, Records};
    #[pymodule_export]
    use crate::field::FieldType;
    #[pymodule_export]
    use crate::xml::DataFinding;

    /// A number that differs when a file with one of the ends that the core may read changes.
    #[pyfunction]
    fn stamp(python: Python<'_>, odoo: PathBuf, addons: Vec<PathBuf>, ends: Vec<String>) -> u64 {
        python.detach(move || crate::stamp::stamp(&odoo, addons, &ends))
    }
}
