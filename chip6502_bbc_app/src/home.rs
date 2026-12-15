// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! Finding the chip6502 home: the folder that holds the user's `roms` folder.
//!
//! Three places are tried in order: the folder named by `CHIP6502_HOME`, the
//! folder holding the executable, and the `chip6502_bbc` crate in the
//! checkout that built the program. A `CHIP6502_HOME` with no `roms` folder
//! is an error, not a reason to try the next place. The decision itself is
//! in `choose`, which takes plain values so the tests can try every case.
//!
//! Introduced in Build 2 — The Machine, Its Memory Map and Timing.

use std::path::{Path, PathBuf};

/// The environment variable that overrides the lookup (step 1).
pub const HOME_ENV_VAR: &str = "CHIP6502_HOME";

/// Why no chip6502 home could be found.
#[derive(Debug, thiserror::Error)]
pub enum HomeError {
    /// `CHIP6502_HOME` names a folder with no `roms` folder in it.
    #[error("{} is set to {path}, but there is no roms folder there", HOME_ENV_VAR)]
    EnvHasNoRoms { path: PathBuf },

    /// None of the places tried has a `roms` folder.
    #[error(
        "could not find a roms folder. Looked in:\n{}\n\
         Create a roms folder next to the program and copy OS120.ROM and \
         BASIC2.ROM into it, or set {} to a folder that has one.",
        list_paths(.tried),
        HOME_ENV_VAR
    )]
    NotFound { tried: Vec<PathBuf> },
}

/// Each tried home's `roms` folder, one indented line apiece.
fn list_paths(paths: &[PathBuf]) -> String {
    paths.iter()
        .map(|p| format!("  {}", p.join("roms").display()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Find the chip6502 home on this machine, trying steps 1 to 3 in order.
pub fn locate() -> Result<PathBuf, HomeError> {
    let from_env = std::env::var_os(HOME_ENV_VAR)
        .filter(|v| !v.is_empty())          // `CHIP6502_HOME=` means unset
        .map(PathBuf::from);
    let candidates = [exe_dir(), checkout_home()].into_iter()
        .flatten()
        .collect();
    choose(from_env, candidates, |home| home.join("roms").is_dir())
}

/// The lookup rule itself, kept free of the environment and the file
/// system so the tests can try every case. `has_roms` returns whether
/// this home has a roms folder.
pub(crate) fn choose(
    from_env: Option<PathBuf>,
    candidates: Vec<PathBuf>,
    has_roms: impl Fn(&Path) -> bool,
) -> Result<PathBuf, HomeError> {
    if let Some(path) = from_env {
        return if has_roms(&path) { Ok(path) } else {
            Err(HomeError::EnvHasNoRoms { path })
        };
    }
    match candidates.iter().find(|home| has_roms(home)) {
        Some(home) => Ok(home.clone()),
        None => Err(HomeError::NotFound { tried: candidates }),
    }
}

/// Step 2: the folder holding the running executable. `current_exe`
/// can fail (rarely, and only on unusual systems); the other two steps
/// still work then, so report it and carry on rather than stopping.
fn exe_dir() -> Option<PathBuf> {
    match std::env::current_exe() {
        Ok(exe) => exe.parent().map(Path::to_path_buf),
        Err(e) => {
            tracing::warn!(target: "bbc::lifecycle",
                "cannot locate the executable ({e}); skipping its folder");
            None
        }
    }
}

/// Step 3: the `chip6502_bbc` crate in the checkout that built this
/// binary. `CARGO_MANIFEST_DIR` is this crate (`chip6502_bbc_app`); its
/// sibling holds `roms/` and `hostfs/`. Going up with `parent()` rather
/// than `/..` keeps a `..` out of the path: Linux resolves `a/../b` by
/// stepping into `a` first, so it fails whenever `a` is missing.
fn checkout_home() -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|workspace| workspace.join("chip6502_bbc"))
}
