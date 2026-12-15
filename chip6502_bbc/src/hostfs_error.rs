// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The typed errors HostFS's helpers return to its handlers.
//!
//! Each variant carries its context: the action code, the rejected name or
//! the host's `io::Error`. The handlers are the boundary that turns them into
//! an outcome for the BBC program; the type never leaves the crate. It is
//! written by hand, with `Display`, `Error` and `From<io::Error>`, to keep
//! the library free of `thiserror`.
//!
//! Introduced in Build 9 — HostFS MVP (LOAD and SAVE).

/// A HostFS failure, for the handler at the boundary to report.
#[derive(Debug)]
pub(crate) enum HostFsError {
    /// OSFILE action code we don't implement (MVP handles $00, $05, $FF).
    BadOperation(u8),
    /// Filename rejected by the safety check (empty, "..", path separators).
    BadFilename(String),
    /// Underlying host filesystem failure (not found, permission denied…).
    Io(std::io::Error),
    /// `*MOUNT` named no folder in the library, or a name that could
    /// reach outside it; holds the name as typed.
    InvalidMount(String),
}

impl std::fmt::Display for HostFsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostFsError::BadOperation(a) =>
                write!(f, "unsupported OSFILE action ${a:02X}"),
            HostFsError::BadFilename(n)  => write!(f, "invalid filename: {n:?}"),
            HostFsError::Io(e)           => write!(f, "host I/O error: {e}"),
            HostFsError::InvalidMount(m) => write!(f, "invalid mount point: {m:?}"),
        }
    }
}

impl std::error::Error for HostFsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            HostFsError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for HostFsError {
    fn from(e: std::io::Error) -> Self { HostFsError::Io(e) }
}
