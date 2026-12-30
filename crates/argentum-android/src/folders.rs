// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The folders a project can be in.
//!
//! The app's own folder is always there. Any other one needs All files access, and it is
//! checked when it is chosen and every time it is opened.

use std::path::{Path, PathBuf};

use argentum_platform::{
    shared_path_from_tree, validate_shared_workspace, SharedWorkspaceRefusal,
    ValidatedSharedWorkspace,
};

/// Whether Android lets the app read folders of the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// This version of Android has no such setting.
    Never,
    Off,
    On,
}

impl Access {
    pub fn from_code(code: i32) -> Self {
        match code {
            2 => Self::On,
            1 => Self::Off,
            _ => Self::Never,
        }
    }
}

/// Opens a folder outside the app's own. `root` is the storage that all apps share.
pub fn open(
    folder: &Path,
    access: Access,
    root: Option<&Path>,
) -> Result<ValidatedSharedWorkspace, String> {
    if access != Access::On {
        return Err(why(SharedWorkspaceRefusal::PermissionMissing).to_owned());
    }
    root.ok_or(SharedWorkspaceRefusal::OutsideSharedStorage)
        .and_then(|root| validate_shared_workspace(folder, root))
        .map_err(|refusal| why(refusal).to_owned())
}

/// The path of a folder that was chosen in the picker of the system.
pub fn chosen(authority: &str, tree: &str, root: Option<&Path>) -> Result<PathBuf, String> {
    root.ok_or(SharedWorkspaceRefusal::OutsideSharedStorage)
        .and_then(|root| {
            let path = shared_path_from_tree(authority, tree, root)?;
            validate_shared_workspace(&path, root)
        })
        .map(ValidatedSharedWorkspace::into_path)
        .map_err(|refusal| why(refusal).to_owned())
}

fn why(refusal: SharedWorkspaceRefusal) -> &'static str {
    match refusal {
        SharedWorkspaceRefusal::NotLocalStorage
        | SharedWorkspaceRefusal::OtherVolume
        | SharedWorkspaceRefusal::OutsideSharedStorage => {
            tr!("Choose a folder in the internal storage of this phone.")
        }
        SharedWorkspaceRefusal::StorageRoot => {
            tr!("That is the whole storage. Choose a folder in it.")
        }
        SharedWorkspaceRefusal::AppDataFolder => {
            tr!("Android keeps that folder for other apps. Choose another one.")
        }
        SharedWorkspaceRefusal::NotAFolder => tr!("The folder is not there."),
        SharedWorkspaceRefusal::PermissionMissing => {
            tr!("Android does not let Argentum open folders of this phone. Choose the folder again to change that.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROVIDER: &str = "com.android.externalstorage.documents";

    fn storage() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().expect("a folder");
        let root = std::fs::canonicalize(folder.path()).expect("its real path");
        std::fs::create_dir_all(root.join("Documents/app")).expect("a project");
        std::fs::create_dir_all(root.join("Android/data")).expect("a folder of other apps");
        (folder, root)
    }

    #[test]
    fn a_folder_opens_only_while_android_allows_it() {
        let (_keep, root) = storage();
        let folder = root.join("Documents/app");
        for access in [Access::Never, Access::Off] {
            let refused = open(&folder, access, Some(&root));
            assert!(refused.unwrap_err().contains("Android does not let"));
        }
        assert_eq!(
            open(&folder, Access::On, Some(&root))
                .expect("it is allowed")
                .path(),
            folder
        );
        assert!(open(&folder, Access::On, None).is_err());
    }

    #[test]
    fn the_whole_storage_and_what_is_outside_it_are_no_projects() {
        let (_keep, root) = storage();
        let elsewhere = tempfile::tempdir().expect("another folder");
        for folder in [
            root.clone(),
            root.join("Android/data"),
            root.join("missing"),
        ] {
            assert!(
                open(&folder, Access::On, Some(&root)).is_err(),
                "{folder:?}"
            );
        }
        assert!(open(elsewhere.path(), Access::On, Some(&root)).is_err());
        assert!(open(&root.join("Documents/../.."), Access::On, Some(&root)).is_err());
    }

    #[test]
    fn a_chosen_folder_becomes_its_path() {
        let (_keep, root) = storage();
        let folder = chosen(PROVIDER, "primary:Documents/app", Some(&root));
        assert_eq!(folder.expect("a path"), root.join("Documents/app"));
        for (provider, tree) in [
            ("com.example.cloud", "primary:Documents/app"),
            (PROVIDER, "1234-5678:Documents/app"),
            (PROVIDER, "primary:"),
            (PROVIDER, "primary:../outside"),
            (PROVIDER, "primary:Android/data"),
        ] {
            assert!(chosen(provider, tree, Some(&root)).is_err(), "{tree}");
        }
    }

    #[test]
    fn only_the_known_codes_mean_yes() {
        assert_eq!(Access::from_code(2), Access::On);
        assert_eq!(Access::from_code(1), Access::Off);
        for code in [0, -1, 3, i32::MAX] {
            assert_eq!(Access::from_code(code), Access::Never);
        }
    }
}
