// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// A program of this computer by its name. One inside an untrusted folder, such as the
/// project, is none.
pub fn find_program(program: &str, untrusted_roots: &[&Path]) -> Option<PathBuf> {
    resolve_fixed_executable(program, untrusted_roots)
}

/// The same for a program of a Rust toolchain. rustup puts a stand-in for it on the
/// path that does nothing useful unless a toolchain has the real one.
pub fn find_toolchain_program(program: &str, untrusted_roots: &[&Path]) -> Option<PathBuf> {
    let found = resolve_fixed_executable(program, untrusted_roots)?;
    let rustup = found.with_file_name(on_this_system("rustup"));
    if !is_stand_in(&found, &rustup) {
        return Some(found);
    }
    let homes = [
        std::env::var_os("RUSTUP_HOME").map(PathBuf::from),
        home().map(|home| home.join(".rustup")),
    ];
    let file = Path::new("bin").join(on_this_system(program));
    homes
        .into_iter()
        .flatten()
        .filter_map(|home| std::fs::read_dir(home.join("toolchains")).ok())
        .flatten()
        .flatten()
        .any(|toolchain| toolchain.path().join(&file).is_file())
        .then_some(found)
}

fn is_stand_in(program: &Path, rustup: &Path) -> bool {
    let size = |path: &Path| std::fs::metadata(path).map(|about| about.len()).ok();
    // A link to rustup, or a copy of it under this name.
    std::fs::canonicalize(program)
        .is_ok_and(|real| real.file_stem().is_some_and(|name| name == "rustup"))
        || size(rustup).is_some_and(|rustup| size(program) == Some(rustup))
}

fn on_this_system(program: &str) -> String {
    format!("{program}{}", std::env::consts::EXE_SUFFIX)
}

fn home() -> Option<PathBuf> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(name).map(PathBuf::from)
}

/// What an extension of Visual Studio Code brought, from its newest version.
pub fn find_extension_program(
    extension: &str,
    file: &str,
    untrusted_roots: &[&Path],
) -> Option<PathBuf> {
    let folder = home()?.join(".vscode/extensions");
    find_extension_in(&folder, extension, file, untrusted_roots)
}

fn find_extension_in(
    folder: &Path,
    extension: &str,
    file: &str,
    untrusted_roots: &[&Path],
) -> Option<PathBuf> {
    let mut found: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let version = name.to_str()?.strip_prefix(extension)?;
            let numbers = version.split('-').next()?.split('.');
            let numbers = numbers
                .map(|part| part.parse().ok())
                .collect::<Option<_>>()?;
            Some((numbers, entry.path().join(on_this_system(file))))
        })
        .filter(|(_, program)| is_own(program, untrusted_roots))
        .collect();
    found.sort();
    found.pop().map(|(_, program)| program)
}

/// A program below the folder that Windows keeps programs in.
pub fn find_installed_program(file: &str, untrusted_roots: &[&Path]) -> Option<PathBuf> {
    let folder = std::env::var_os("ProgramFiles").map(PathBuf::from)?;
    let program = folder.join(on_this_system(file));
    is_own(&program, untrusted_roots).then_some(program)
}

fn is_own(file: &Path, untrusted_roots: &[&Path]) -> bool {
    let roots = untrusted_roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .collect::<Vec<_>>();
    std::fs::canonicalize(file)
        .is_ok_and(|real| real.is_file() && !is_untrusted(&real, &roots, None))
}

/// Node, and a script of a package that npm installed for the whole computer, where the
/// program itself is only a batch file that starts the two.
pub fn find_node_script(
    starter: &str,
    package: &str,
    script: &str,
    least: u32,
    untrusted_roots: &[&Path],
) -> Option<(PathBuf, PathBuf)> {
    let path = std::env::var_os("PATH")?;
    let entries = std::env::split_paths(&path).collect::<Vec<_>>();
    let package = find_package_in(starter, package, least, &entries)?;
    let script = package.join(script);
    let node = resolve_fixed_executable("node", untrusted_roots)?;
    is_own(&script, untrusted_roots).then_some((node, script))
}

fn find_package_in(
    starter: &str,
    package: &str,
    least: u32,
    entries: &[PathBuf],
) -> Option<PathBuf> {
    let starter = if cfg!(windows) {
        format!("{starter}.cmd")
    } else {
        starter.to_owned()
    };
    entries
        .iter()
        .filter(|entry| entry.is_absolute() && entry.join(&starter).is_file())
        .find_map(|entry| {
            // npm keeps packages beside the program on Windows, and in lib elsewhere.
            let packages = if cfg!(windows) {
                entry.join("node_modules")
            } else {
                entry.parent()?.join("lib/node_modules")
            };
            let package = packages.join(package);
            let about = std::fs::read_to_string(package.join("package.json")).ok()?;
            let about: serde_json::Value = serde_json::from_str(&about).ok()?;
            let version = about.get("version")?.as_str()?.split('.').next()?;
            (version.parse::<u32>().ok()? >= least).then_some(package)
        })
}

pub(crate) fn resolve_fixed_executable(
    program: &str,
    untrusted_roots: &[&Path],
) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let entries = std::env::split_paths(&path).collect::<Vec<_>>();
    let current = std::env::current_dir()
        .ok()
        .and_then(|directory| std::fs::canonicalize(directory).ok());
    resolve_fixed_executable_from_paths(program, &entries, untrusted_roots, current.as_deref())
}

pub(crate) fn resolve_fixed_executable_from_paths(
    program: &str,
    entries: &[PathBuf],
    untrusted_roots: &[&Path],
    current: Option<&Path>,
) -> Option<PathBuf> {
    let names = executable_names(program)?;
    let roots = untrusted_roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .collect::<Vec<_>>();
    let current = current.and_then(|path| std::fs::canonicalize(path).ok());

    for entry in entries {
        if !entry.is_absolute() {
            continue;
        }
        let Ok(entry) = std::fs::canonicalize(entry) else {
            continue;
        };
        if is_untrusted(&entry, &roots, current.as_deref()) {
            continue;
        }
        for name in &names {
            let launch_path = entry.join(name);
            let Ok(candidate) = std::fs::canonicalize(&launch_path) else {
                continue;
            };
            if candidate.is_file()
                && is_executable(&candidate)
                && !is_untrusted(&candidate, &roots, current.as_deref())
            {
                // Keep the validated absolute alias as the launch path. Windows
                // rustup proxies select cargo or rustc from argv[0]; replacing
                // cargo.exe with its canonical rustup.exe target changes the
                // command and makes fixed Cargo runners unusable.
                return Some(launch_path);
            }
        }
    }
    None
}

fn executable_names(program: &str) -> Option<Vec<OsString>> {
    let path = Path::new(program);
    if path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return None;
    }
    #[cfg(windows)]
    {
        if path.extension().is_some() {
            Some(vec![OsString::from(program)])
        } else {
            Some(vec![
                OsString::from(format!("{program}.exe")),
                OsString::from(format!("{program}.com")),
            ])
        }
    }
    #[cfg(not(windows))]
    {
        Some(vec![OsString::from(program)])
    }
}

fn is_untrusted(path: &Path, roots: &[PathBuf], current: Option<&Path>) -> bool {
    roots.iter().any(|root| path_is_within(path, root))
        || current.is_some_and(|current| path_is_within(path, current))
}

#[cfg(windows)]
fn path_is_within(path: &Path, root: &Path) -> bool {
    let path = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let root = root
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase();
    path == root || path.starts_with(&format!("{root}\\"))
}

#[cfg(not(windows))]
fn path_is_within(path: &Path, root: &Path) -> bool {
    path == root || path.starts_with(root)
}

#[cfg(windows)]
fn is_executable(_path: &Path) -> bool {
    true
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    path.metadata()
        .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(any(windows, unix)))]
fn is_executable(_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn resolver_preserves_the_fixed_cargo_launch_alias() {
        let resolved = resolve_fixed_executable("cargo", &[]).expect("Cargo executable");
        let name = resolved
            .file_name()
            .and_then(|value| value.to_str())
            .expect("Cargo executable name")
            .to_ascii_lowercase();
        #[cfg(windows)]
        assert!(matches!(name.as_str(), "cargo.exe" | "cargo.com"));
        #[cfg(not(windows))]
        assert_eq!(name, "cargo");
    }

    #[test]
    fn resolver_skips_relative_workspace_and_launch_entries() {
        let root = tempfile::tempdir().expect("resolution root");
        let workspace = root.path().join("workspace");
        let launch = root.path().join("launch");
        let trusted = root.path().join("trusted");
        for directory in [&workspace, &launch, &trusted] {
            fs::create_dir_all(directory).expect("candidate directory");
        }
        #[cfg(windows)]
        let executable_name = "fixed-tool.exe";
        #[cfg(not(windows))]
        let executable_name = "fixed-tool";
        for directory in [&workspace, &launch, &trusted] {
            let candidate = directory.join(executable_name);
            fs::write(&candidate, "fixture").expect("candidate file");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut permissions = fs::metadata(&candidate).expect("metadata").permissions();
                permissions.set_mode(0o700);
                fs::set_permissions(&candidate, permissions).expect("executable permission");
            }
        }

        let resolved = resolve_fixed_executable_from_paths(
            "fixed-tool",
            &[
                PathBuf::from("."),
                workspace.clone(),
                launch.clone(),
                trusted.clone(),
            ],
            &[&workspace],
            Some(&launch),
        )
        .expect("trusted executable");

        assert_eq!(
            resolved,
            fs::canonicalize(trusted.join(executable_name)).expect("trusted canonical path")
        );
    }

    #[test]
    fn a_package_of_node_is_found_beside_what_starts_it() {
        let all = tempfile::tempdir().expect("folder");
        let (bin, packages) = if cfg!(windows) {
            (all.path().join("npm"), all.path().join("npm/node_modules"))
        } else {
            (all.path().join("bin"), all.path().join("lib/node_modules"))
        };
        fs::create_dir_all(packages.join("server")).expect("package");
        fs::create_dir_all(&bin).expect("bin");
        let about = r#"{"name":"server","version":"7.0.2"}"#;
        fs::write(packages.join("server/package.json"), about).expect("package");
        let find = |least| find_package_in("serve", "server", least, std::slice::from_ref(&bin));
        assert_eq!(find(7), None, "nothing starts it");
        let starter = if cfg!(windows) { "serve.cmd" } else { "serve" };
        fs::write(bin.join(starter), "").expect("starter");
        assert_eq!(find(7), Some(packages.join("server")));
        assert_eq!(find(8), None, "it is too old");
    }

    #[test]
    fn the_newest_extension_counts_and_none_of_the_project() {
        let all = tempfile::tempdir().expect("folder");
        for version in [
            "0.3.99-win32-x64",
            "0.3.3121-win32-x64",
            "0.3.abc",
            "0.4.1-x",
        ] {
            let folder = all
                .path()
                .join(format!("rust-lang.rust-analyzer-{version}"));
            fs::create_dir_all(folder.join("server")).expect("extension");
            if version != "0.4.1-x" {
                fs::write(folder.join("server").join(on_this_system("ra")), "").expect("program");
            }
        }
        let find = |roots: &[&Path]| {
            find_extension_in(all.path(), "rust-lang.rust-analyzer-", "server/ra", roots)
        };
        let found = find(&[]).expect("the newest that has the program");
        assert!(found.to_string_lossy().contains("0.3.3121"), "{found:?}");
        assert_eq!(find(&[all.path()]), None);
    }

    #[test]
    fn a_stand_in_of_rustup_is_known() {
        let all = tempfile::tempdir().expect("folder");
        let place = |name: &str, text: &str| {
            let path = all.path().join(on_this_system(name));
            fs::write(&path, text).expect("program");
            path
        };
        let rustup = place("rustup", "the same");
        assert!(is_stand_in(&place("analyzer", "the same"), &rustup));
        assert!(!is_stand_in(&place("other", "its own"), &rustup));
        fs::remove_file(&rustup).expect("gone");
        assert!(!is_stand_in(&place("analyzer", "the same"), &rustup));
    }
}
