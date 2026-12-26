// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where the packages of a project's extensions are kept.

use std::{
    io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// The folder that belongs to one project with one database, and to no other.
pub fn project_folder(data: &Path, workspace: &Path, database: &Path) -> io::Result<PathBuf> {
    let whose = serde_json::to_vec(&(workspace, database.canonicalize()?))?;
    Ok(data
        .join("extensions")
        .join(hex::encode(Sha256::digest(whose))))
}

/// Make a folder only its owner can use. Windows checks the access list; on
/// Unix the folder is set to mode 0700, which only its owner can do.
pub fn private_directory(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        argentum_execution::ensure_owner_only_directory(path)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = std::fs::symlink_metadata(path)?;
        if !metadata.is_dir() {
            return Err(io::Error::other(
                "the extension folder is not a plain folder",
            ));
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
        if std::fs::symlink_metadata(path)?.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::other("the extension folder is not private"));
        }
        Ok(())
    }
}
