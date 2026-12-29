// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Code checks: what a language server of this computer says about the project, as an
//! editor would show it. Argentum brings no server. It uses the ones that are here.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CODE_CAPABILITY: &str = "module.code-checks";
/// The one tool of the module.
pub const CODE_TOOL: &str = "inspect_code";
/// How long a server stays when nobody asks it, as the owner reads it.
pub const IDLE_MINUTES: u64 = 15;
/// The most files that one call looks at.
pub const MAX_CODE_FILES: usize = 10;

/// Where a server is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeProgram {
    /// A program that every terminal finds.
    Path(&'static str),
    /// The same, for one that rustup can put a stand-in for, which works only when a
    /// toolchain has the real one.
    Toolchain(&'static str),
    /// A script in a package that npm installed for the whole computer, with the program
    /// that npm starts it with. The package has at least this main version.
    Package {
        starter: &'static str,
        package: &'static str,
        script: &'static str,
        least: u32,
    },
    /// What an extension of Visual Studio Code brought.
    Extension {
        name: &'static str,
        file: &'static str,
    },
    /// Below the folder that Windows keeps programs in.
    Installed(&'static str),
}

/// A language, and the server that knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeLanguage {
    pub id: &'static str,
    pub label: &'static str,
    /// The server, as people know it.
    pub server: &'static str,
    /// The first of these that is here is used, with these arguments.
    pub programs: &'static [(CodeProgram, &'static [&'static str])],
    /// What the server does besides reading, for the owner who allows it.
    pub does: &'static str,
    /// Where to get it.
    pub home: &'static str,
    /// File endings, each with the name that the server knows them by.
    pub endings: &'static [(&'static str, &'static str)],
}

const STDIO: &[&str] = &["--stdio"];

pub const RUST: CodeLanguage = CodeLanguage {
    id: "rust",
    label: "Rust",
    server: "rust-analyzer",
    programs: &[
        (CodeProgram::Toolchain("rust-analyzer"), &[]),
        (
            CodeProgram::Extension {
                name: "rust-lang.rust-analyzer-",
                file: "server/rust-analyzer",
            },
            &[],
        ),
    ],
    does: "It reads the project, builds it with cargo check and runs its build scripts and macros",
    home: "https://rust-analyzer.github.io/",
    endings: &[("rs", "rust")],
};

pub const LANGUAGES: &[CodeLanguage] = &[
    RUST,
    CodeLanguage {
        id: "typescript",
        label: "TypeScript and JavaScript",
        server: "TypeScript",
        programs: &[
            (
                // From this version on TypeScript is a server itself.
                CodeProgram::Package {
                    starter: "tsc",
                    package: "typescript",
                    script: "bin/tsc",
                    least: 7,
                },
                &["--lsp", "--stdio"],
            ),
            (
                CodeProgram::Package {
                    starter: "typescript-language-server",
                    package: "typescript-language-server",
                    script: "lib/cli.mjs",
                    least: 4,
                },
                STDIO,
            ),
        ],
        does: "It reads the project and can load the plugins that its settings name",
        home: "https://www.typescriptlang.org/download/",
        endings: &[
            ("ts", "typescript"),
            ("tsx", "typescriptreact"),
            ("mts", "typescript"),
            ("cts", "typescript"),
            ("js", "javascript"),
            ("jsx", "javascriptreact"),
            ("mjs", "javascript"),
            ("cjs", "javascript"),
        ],
    },
    CodeLanguage {
        id: "python",
        label: "Python",
        server: "Pyright",
        programs: &[
            (CodeProgram::Path("pyright-langserver"), STDIO),
            (
                CodeProgram::Package {
                    starter: "pyright-langserver",
                    package: "pyright",
                    script: "langserver.index.js",
                    least: 1,
                },
                STDIO,
            ),
        ],
        does: "It reads the project and can start Python to find its packages",
        home: "https://microsoft.github.io/pyright/",
        endings: &[("py", "python"), ("pyi", "python")],
    },
    CodeLanguage {
        id: "go",
        label: "Go",
        server: "gopls",
        programs: &[(CodeProgram::Path("gopls"), &[])],
        does: "It reads the project and runs the go command, which can load modules",
        home: "https://go.dev/gopls/",
        endings: &[("go", "go")],
    },
    CodeLanguage {
        id: "c",
        label: "C and C++",
        server: "clangd",
        programs: &[
            (CodeProgram::Path("clangd"), &[]),
            (CodeProgram::Installed("LLVM/bin/clangd"), &[]),
        ],
        does: "It reads the project",
        home: "https://clangd.llvm.org/",
        endings: &[
            ("c", "c"),
            ("h", "cpp"),
            ("cc", "cpp"),
            ("cpp", "cpp"),
            ("cxx", "cpp"),
            ("hh", "cpp"),
            ("hpp", "cpp"),
            ("hxx", "cpp"),
        ],
    },
];

/// The language of a file and the name its server knows it by, from the ending.
#[must_use]
pub fn language_of(path: &str) -> Option<(&'static CodeLanguage, &'static str)> {
    let name = path.rsplit(['/', '\\']).next()?;
    let (stem, ending) = name.rsplit_once('.')?;
    let ending = ending.to_ascii_lowercase();
    LANGUAGES
        .iter()
        .filter(|_| !stem.is_empty())
        .find_map(|language| {
            let (_, known) = language.endings.iter().find(|(end, _)| *end == ending)?;
            Some((language, *known))
        })
}

/// A language with its server, and whether that is on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeServer {
    pub language: String,
    pub server: String,
    pub home: String,
    pub found: bool,
    /// It runs now, for this project.
    #[serde(default)]
    pub running: bool,
}

/// What the agent asked, checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CodeCall {
    /// Files of one language, from the project folder.
    pub paths: Vec<String>,
    /// A name in the first file. With it the call is about that name, and without it
    /// about what is wrong in the files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

impl CodeCall {
    pub fn read(arguments: &Value) -> Result<Self, String> {
        let fields = arguments
            .as_object()
            .ok_or("the arguments must be an object")?;
        if let Some(other) = fields
            .keys()
            .find(|key| !["paths", "symbol", "line"].contains(&key.as_str()))
        {
            return Err(format!("there is no field {other}"));
        }
        let paths = fields
            .get("paths")
            .and_then(Value::as_array)
            .ok_or("paths must be a list of files")?;
        let paths = paths
            .iter()
            .map(|path| {
                path.as_str()
                    .map(|path| path.trim().replace('\\', "/"))
                    .filter(|path| !path.is_empty() && !path.contains(char::is_control))
                    .ok_or("each path must be a file of the project")
            })
            .collect::<Result<Vec<_>, _>>()?;
        if paths.is_empty() || paths.len() > MAX_CODE_FILES {
            return Err(format!("paths takes 1 to {MAX_CODE_FILES} files"));
        }
        let symbol = match fields.get("symbol") {
            None | Some(Value::Null) => None,
            Some(name) => {
                let name = name.as_str().map(str::trim).unwrap_or_default();
                let named = !name.is_empty()
                    && name.chars().count() <= 200
                    && !name.contains(|letter: char| letter.is_control() || letter.is_whitespace());
                if !named {
                    return Err("symbol must be one name, such as Store::open".into());
                }
                Some(name.to_owned())
            }
        };
        let line = match fields.get("line") {
            None | Some(Value::Null) => None,
            Some(line) => Some(
                line.as_u64()
                    .and_then(|line| u32::try_from(line).ok())
                    .filter(|line| *line > 0)
                    .ok_or("line must be a number from 1")?,
            ),
        };
        if symbol.is_none() && line.is_some() {
            return Err("line belongs to a symbol".into());
        }
        if symbol.is_some() && paths.len() > 1 {
            return Err("a symbol is looked up from one file".into());
        }
        let call = Self {
            paths,
            symbol,
            line,
        };
        call.language()?;
        Ok(call)
    }

    /// The one language of its files.
    pub fn language(&self) -> Result<&'static CodeLanguage, String> {
        let mut all = self
            .paths
            .iter()
            .map(|path| language_of(path).ok_or_else(|| format!("no language server for {path}")));
        let (first, _) = all.next().ok_or("paths is empty")??;
        for next in all {
            if next?.0.id != first.id {
                return Err("the files of one call must be of one language".into());
            }
        }
        Ok(first)
    }

    /// What it does, in a few words for the chat.
    #[must_use]
    pub fn words(&self) -> String {
        let first = self.paths.first().map_or("", String::as_str);
        match (&self.symbol, self.paths.len()) {
            (Some(symbol), _) => format!("Looked up {symbol}"),
            (None, 0 | 1) => format!("Checked {first}"),
            (None, more) => format!("Checked {more} files"),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_file_has_the_language_of_its_ending() {
        let known = |path| language_of(path).map(|(language, name)| (language.id, name));
        assert_eq!(known("src/lib.rs"), Some(("rust", "rust")));
        assert_eq!(
            known(r"ui\App.TSX"),
            Some(("typescript", "typescriptreact"))
        );
        assert_eq!(known("a.b.py"), Some(("python", "python")));
        for none in ["", "README", ".rs", "notes.md", "folder.rs/file"] {
            assert_eq!(known(none), None, "{none}");
        }
        let mut endings: Vec<_> = LANGUAGES
            .iter()
            .flat_map(|language| language.endings)
            .map(|(ending, _)| *ending)
            .collect();
        let all = endings.len();
        endings.sort_unstable();
        endings.dedup();
        assert_eq!(endings.len(), all, "an ending has one language");
    }

    #[test]
    fn a_call_names_files_of_one_language() {
        let call = CodeCall::read(&json!({"paths": ["src\\a.rs", " src/b.rs "]})).unwrap();
        assert_eq!(call.paths, ["src/a.rs", "src/b.rs"]);
        assert_eq!(call.language().unwrap().id, "rust");
        assert_eq!(call.words(), "Checked 2 files");
        let asked = json!({"paths": ["a.py"], "symbol": "Store.open", "line": 3});
        let call = CodeCall::read(&asked).unwrap();
        assert_eq!(serde_json::to_value(&call).unwrap(), asked);
        assert_eq!(call.words(), "Looked up Store.open");

        for (wrong, why) in [
            (json!([]), "object"),
            (json!({}), "paths"),
            (json!({"paths": []}), "1 to 10"),
            (json!({"paths": vec!["a.rs"; 11]}), "1 to 10"),
            (json!({"paths": [3]}), "each path"),
            (json!({"paths": ["a.rs", "b.go"]}), "one language"),
            (json!({"paths": ["notes.md"]}), "no language server"),
            (json!({"paths": ["a.rs"], "line": 2}), "belongs"),
            (json!({"paths": ["a.rs"], "symbol": "a b"}), "one name"),
            (
                json!({"paths": ["a.rs"], "symbol": "a", "line": 0}),
                "from 1",
            ),
            (
                json!({"paths": ["a.rs", "b.rs"], "symbol": "a"}),
                "one file",
            ),
            (json!({"paths": ["a.rs"], "server": "x"}), "no field"),
        ] {
            let error = CodeCall::read(&wrong).unwrap_err();
            assert!(error.contains(why), "{wrong}: {error}");
        }
    }
}
