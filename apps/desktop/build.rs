// SPDX-License-Identifier: GPL-3.0-or-later

//! Fallback linker helper for Linux hosts that have runtime `libxkbcommon.so.0`
//! and `libxkbcommon-x11.so.0` installed without the `-dev` unversioned `.so` symlinks.

use std::env;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }

    let lib_dirs = [
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/usr/lib64",
        "/usr/lib",
    ];
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR set by cargo"));
    let mut added_search_dir = false;

    for (unversioned, soname) in [
        ("libxkbcommon.so", "libxkbcommon.so.0"),
        ("libxkbcommon-x11.so", "libxkbcommon-x11.so.0"),
    ] {
        if lib_dirs.iter().any(|d| Path::new(d).join(unversioned).exists()) {
            continue;
        }
        if let Some(target) = lib_dirs
            .iter()
            .map(|d| Path::new(d).join(soname))
            .find(|p| p.exists())
        {
            let link = out_dir.join(unversioned);
            if link.exists() || link.symlink_metadata().is_ok() {
                let _ = std::fs::remove_file(&link);
            }
            if std::os::unix::fs::symlink(&target, &link).is_ok() {
                added_search_dir = true;
            }
        }
    }

    if added_search_dir {
        println!("cargo:rustc-link-search=native={}", out_dir.display());
    }
}
