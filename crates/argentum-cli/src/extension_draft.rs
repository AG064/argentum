// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! `argentum extensions import-draft`: turn an MCP server that `argentum import`
//! found in another agent's settings into an inactive extension definition.
//!
//! The draft becomes a package with no code: `plugin.json`, a `LICENSE` note
//! and an `mcp.json` that declares the one server. That package is installed
//! with its checksum like any other, and the definition is saved inactive. The
//! owner reviews it and types ACTIVATE, which pins the local program's SHA-256
//! or the exact HTTPS origin and its resolved addresses. No secret value is
//! copied from the draft: the draft never had one, and a key for a remote
//! server is entered only at the masked `extensions key` prompt.

use std::io::Read;
use std::path::{Path, PathBuf};

use argentum_domain::extensions::{ExtensionDefinition, ExtensionTransport, ExtensionTrust};
use argentum_domain::imports::{ImportedMcpServer, ImportedMcpTransport};
use argentum_domain::Sha256Digest;
use argentum_extensions::package;
use sha2::{Digest, Sha256};

/// The package and server id for a draft name: `_` becomes `-`.
pub fn package_id(name: &str) -> Option<String> {
    let id = name.replace('_', "-");
    package::valid_id(&id).then_some(id)
}

/// The namespace the definition is saved under.
pub fn namespace(name: &str) -> Option<String> {
    package_id(name).map(|id| format!("{id}.{id}"))
}

/// Write the code-free package for a draft into `directory`, which must not
/// exist yet. A local program is declared by the file name of the program the
/// owner chose, such as `npx.cmd` for a draft that says `npx`.
pub fn write_package(
    server: &ImportedMcpServer,
    directory: &Path,
    program: Option<&Path>,
) -> Result<(), String> {
    let id = package_id(&server.name).ok_or("the draft name cannot be a package name")?;
    let declaration = match &server.transport {
        ImportedMcpTransport::Stdio { command, args } => {
            let command = match program.and_then(Path::file_name) {
                Some(name) if !Path::new(command).is_absolute() => {
                    name.to_string_lossy().into_owned()
                }
                _ => command.clone(),
            };
            serde_json::json!({"type": "stdio", "command": command, "args": args})
        }
        ImportedMcpTransport::Http { url } => {
            serde_json::json!({"type": "streamable-http", "url": url})
        }
    };
    std::fs::create_dir(directory).map_err(|error| format!("cannot create the draft: {error}"))?;
    let write = |name: &str, bytes: Vec<u8>| {
        std::fs::write(directory.join(name), bytes)
            .map_err(|error| format!("cannot write {name}: {error}"))
    };
    write(
        "plugin.json",
        serde_json::to_vec_pretty(&serde_json::json!({
            "$schema": package::PLUGIN_SCHEMA,
            "name": id,
            "version": "0",
            "description": format!(
                "MCP server imported as a draft from {}. Review it before you activate it.",
                server.origin.label()
            ),
            "license": "NOASSERTION",
        }))
        .map_err(|error| error.to_string())?,
    )?;
    write(
        "LICENSE",
        b"This package contains no code. It only declares an MCP server found in another \
agent's settings. The server's own license applies to the server.\n"
            .to_vec(),
    )?;
    write(
        "mcp.json",
        serde_json::to_vec_pretty(&serde_json::json!({
            "$schema": package::MCP_SCHEMA,
            "mcpServers": { id: declaration },
        }))
        .map_err(|error| error.to_string())?,
    )
}

fn file_sha256(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|_| format!("cannot read the program {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| format!("cannot read the program {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// What the owner supplies beside the draft.
pub struct DraftChoices<'a> {
    /// Absolute path of the local program, when the draft names a bare
    /// command such as `npx`.
    pub program: Option<&'a Path>,
    /// Tools the owner allows. Others are refused.
    pub allowed_tools: Vec<String>,
    /// Resolved addresses of a remote server, pinned at activation.
    pub addresses: Vec<String>,
}

/// The inactive definition for an installed draft package.
pub fn definition(
    server: &ImportedMcpServer,
    package_root: &Path,
    package_sha256: &str,
    workspace: &Path,
    choices: DraftChoices<'_>,
) -> Result<ExtensionDefinition, String> {
    let namespace = namespace(&server.name).ok_or("the draft name cannot be a namespace")?;
    let (transport, trust) = match &server.transport {
        ImportedMcpTransport::Stdio { command, args } => {
            let program: PathBuf = match choices.program {
                Some(program) => program.to_path_buf(),
                None if Path::new(command).is_absolute() => PathBuf::from(command),
                None => {
                    return Err(format!(
                        "the draft runs `{command}`; give its absolute path with --program"
                    ))
                }
            };
            if !program.is_absolute() {
                return Err("--program must be an absolute path".into());
            }
            let named = if Path::new(command).is_absolute() {
                Path::new(command).canonicalize().ok() == program.canonicalize().ok()
            } else {
                program.file_stem() == Path::new(command).file_stem()
            };
            if !named {
                return Err(format!(
                    "--program must be the `{command}` program the draft names"
                ));
            }
            (
                ExtensionTransport::Stdio {
                    program_sha256: Sha256Digest(file_sha256(&program)?),
                    program: program.to_string_lossy().into_owned(),
                    args: args.clone(),
                    cwd: workspace.to_string_lossy().into_owned(),
                    environment: Default::default(),
                    inputs: Default::default(),
                    credential_name: None,
                },
                ExtensionTrust::ReviewedCurrentUserCode,
            )
        }
        ImportedMcpTransport::Http { url } => {
            let parsed = url::Url::parse(url).map_err(|_| "the draft's address is not a URL")?;
            if parsed.scheme() != "https" {
                return Err("only an https MCP server can be imported as a draft".into());
            }
            if choices.addresses.is_empty() {
                return Err("the server's host name did not resolve".into());
            }
            (
                ExtensionTransport::StreamableHttp {
                    endpoint: url.clone(),
                    addresses: choices.addresses,
                    local_demo: false,
                    credential_account: (!server.header_names.is_empty())
                        .then(|| "default".to_owned()),
                },
                ExtensionTrust::ReviewedRemoteService,
            )
        }
    };
    Ok(ExtensionDefinition {
        namespace,
        package_root: package_root.to_string_lossy().into_owned(),
        package_sha256: Sha256Digest(package_sha256.to_owned()),
        source_id: format!(
            "imported draft: {}: {}",
            server.origin.label(),
            server.source_path
        )
        .chars()
        .take(2048)
        .collect(),
        source_revision: "imported-draft".into(),
        transport,
        allowed_tools: choices.allowed_tools,
        resource_prefixes: Vec::new(),
        trust,
        image_scope: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::imports::ImportOrigin;

    fn draft(transport: ImportedMcpTransport) -> ImportedMcpServer {
        ImportedMcpServer {
            name: "my_server".into(),
            origin: ImportOrigin::ClaudeCodeUser,
            source_path: "~/.claude.json".into(),
            transport,
            env_names: vec!["API_TOKEN".into()],
            header_names: vec!["Authorization".into()],
            enabled: false,
        }
    }

    #[test]
    fn a_draft_becomes_a_code_free_package_that_passes_inspection() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("draft");
        let server = draft(ImportedMcpTransport::Stdio {
            command: "npx".into(),
            args: vec!["-y".into(), "@example/server".into()],
        });
        write_package(&server, &directory, None).unwrap();
        let inspection = package::inspect(&directory).expect("valid package");
        assert!(matches!(
            inspection.servers.get("my-server"),
            Some(package::ServerDeclaration::Stdio { command, args, env })
                if command == "npx" && args.len() == 2 && env.is_empty()
        ));
        let names = std::fs::read_dir(&directory).unwrap().count();
        assert_eq!(names, 3, "only plugin.json, LICENSE and mcp.json");
        assert!(
            write_package(&server, &directory, None).is_err(),
            "never overwrites"
        );
        let chosen = root.path().join("chosen");
        write_package(&server, &chosen, Some(Path::new("/tools/npx.cmd"))).unwrap();
        assert!(matches!(
            package::inspect(&chosen).unwrap().servers.get("my-server"),
            Some(package::ServerDeclaration::Stdio { command, .. }) if command == "npx.cmd"
        ));
        assert_eq!(
            namespace("my_server").as_deref(),
            Some("my-server.my-server")
        );
        assert_eq!(namespace("Bad Name"), None);
    }

    #[test]
    fn a_local_draft_pins_the_program_and_copies_no_secret() {
        let root = tempfile::tempdir().unwrap();
        let program = root
            .path()
            .join(if cfg!(windows) { "npx.cmd" } else { "npx" });
        std::fs::write(&program, b"program bytes").unwrap();
        let server = draft(ImportedMcpTransport::Stdio {
            command: "npx".into(),
            args: vec!["serve".into()],
        });
        let choices = |program: Option<&'static Path>| DraftChoices {
            program,
            allowed_tools: vec!["read".into()],
            addresses: Vec::new(),
        };
        assert!(definition(
            &server,
            root.path(),
            &"a".repeat(64),
            root.path(),
            choices(None)
        )
        .unwrap_err()
        .contains("--program"));
        let leaked: &'static Path = Box::leak(program.clone().into_boxed_path());
        let defined = definition(
            &server,
            root.path(),
            &"a".repeat(64),
            root.path(),
            choices(Some(leaked)),
        )
        .unwrap();
        let ExtensionTransport::Stdio {
            program_sha256,
            environment,
            args,
            ..
        } = &defined.transport
        else {
            panic!("stdio");
        };
        assert_eq!(
            program_sha256.0,
            hex::encode(Sha256::digest(b"program bytes"))
        );
        assert!(environment.is_empty(), "no environment value is copied");
        assert_eq!(args, &vec!["serve".to_owned()]);
        assert_eq!(defined.namespace, "my-server.my-server");
        let other = root.path().join("other-tool");
        std::fs::write(&other, b"x").unwrap();
        let other: &'static Path = Box::leak(other.into_boxed_path());
        assert!(definition(
            &server,
            root.path(),
            &"a".repeat(64),
            root.path(),
            choices(Some(other))
        )
        .is_err());
    }

    #[test]
    fn a_remote_draft_is_https_only_and_its_key_goes_to_the_masked_prompt() {
        let root = tempfile::tempdir().unwrap();
        let choices = |addresses: Vec<String>| DraftChoices {
            program: None,
            allowed_tools: Vec::new(),
            addresses,
        };
        let plain = draft(ImportedMcpTransport::Http {
            url: "http://mcp.example/".into(),
        });
        assert!(definition(
            &plain,
            root.path(),
            &"a".repeat(64),
            root.path(),
            choices(vec!["203.0.113.1:80".into()])
        )
        .is_err());
        let secure = draft(ImportedMcpTransport::Http {
            url: "https://mcp.example/mcp".into(),
        });
        assert!(definition(
            &secure,
            root.path(),
            &"a".repeat(64),
            root.path(),
            choices(Vec::new())
        )
        .is_err());
        let defined = definition(
            &secure,
            root.path(),
            &"a".repeat(64),
            root.path(),
            choices(vec!["203.0.113.1:443".into()]),
        )
        .unwrap();
        let ExtensionTransport::StreamableHttp {
            endpoint,
            addresses,
            local_demo,
            credential_account,
        } = &defined.transport
        else {
            panic!("http");
        };
        assert_eq!(endpoint, "https://mcp.example/mcp");
        assert_eq!(addresses, &vec!["203.0.113.1:443".to_owned()]);
        assert!(!local_demo);
        assert_eq!(credential_account.as_deref(), Some("default"));
        assert!(!serde_json::to_string(&defined)
            .unwrap()
            .contains("Authorization"));
    }
}
