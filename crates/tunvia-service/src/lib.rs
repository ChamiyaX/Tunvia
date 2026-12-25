// SPDX-License-Identifier: GPL-3.0-or-later
//! The privileged half of Tunvia. The binary is a thin shell around this library, so the
//! supervisor can be tested without administrator rights and without a TUN adapter.
#![cfg(windows)]
pub mod core_api;
pub mod cores;
pub mod install;
pub mod logbuf;
pub mod netwatch;
pub mod pipe;
pub mod probe;
pub mod supervisor;
pub mod win;
