// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The items Argentum knows. The list is part of the program, so looking through it
//! contacts nobody. Versions, sizes, checksums and prices were read from the
//! publishers on the day in [`CHECKED`].

use argentum_domain::UiColor;

use super::{Area, Entry, Fits, Item, Kind, Need, Sign, Text, Variant};

pub const CHECKED: &str = "December 25, 2026";
/// The module that MCP servers and skills work through.
pub const EXTENSIONS: &str = "extension.external";
/// The module that models of this computer run with.
pub const ENGINE: &str = "local-models";

const fn t(text: &'static str) -> Text {
    Text::Borrowed(text)
}

/// It does this without a question.
const fn does(area: Area, what: &'static str) -> Entry {
    Entry {
        area,
        what: t(what),
        asks: false,
    }
}

const fn asks(area: Area, what: &'static str) -> Entry {
    Entry {
        area,
        what: t(what),
        asks: true,
    }
}

fn item(
    kind: Kind,
    id: &'static str,
    mark: &'static str,
    name: &'static str,
    line: &'static str,
    about: &'static str,
) -> Item {
    Item {
        id: t(id),
        kind,
        name: t(name),
        line: t(line),
        about: t(about),
        mark: t(mark),
        publisher: t("Argentum"),
        license: t("AGPL-3.0"),
        source: None,
        words: t(""),
        choice: t(""),
        variants: Vec::new(),
        parent: None,
        suits: None,
        colors: None,
        own: false,
        found: false,
    }
}

impl Item {
    fn by(mut self, publisher: &'static str, license: &'static str, source: &'static str) -> Self {
        self.publisher = t(publisher);
        self.license = t(license);
        self.source = Some(t(source));
        self
    }

    fn words(mut self, words: &'static str) -> Self {
        self.words = t(words);
        self
    }

    fn suits(mut self, sign: Sign, why: &'static str) -> Self {
        self.suits = Some((sign, t(why)));
        self
    }

    fn through(mut self, parent: &'static str) -> Self {
        self.parent = Some(t(parent));
        self
    }

    /// Has one form, with this access.
    fn reaches(mut self, access: Vec<Entry>) -> Self {
        self.variants = vec![Variant {
            id: t("built-in"),
            access,
            ..Variant::default()
        }];
        self
    }

    fn choice(mut self, choice: &'static str, variants: Vec<Variant>) -> Self {
        self.choice = t(choice);
        self.variants = variants;
        self
    }
}

fn key(name: &'static str) -> Option<Need> {
    Some(Need {
        name: t(name),
        example: t("Paste it here"),
        secret: true,
    })
}

/// A search service: its host, and what it costs.
fn service(
    id: &'static str,
    name: &'static str,
    host: &'static str,
    cost: &'static str,
    need: Option<Need>,
) -> Variant {
    let mut access = vec![
        asks(Area::Sites, host),
        does(Area::Sends, "The words it searches for"),
        asks(Area::Tools, "Search the web"),
    ];
    if let Some(need) = need.as_ref().filter(|need| need.secret) {
        access.push(does(Area::Keys, "").named(need.name.clone()));
    }
    Variant {
        id: t(id),
        name: t(name),
        cost: Some(t(cost)),
        need,
        access,
        ..Variant::default()
    }
}

impl Entry {
    fn named(mut self, what: Text) -> Self {
        self.what = what;
        self
    }
}

fn modules() -> Vec<Item> {
    use Area::{Device, Files, Programs, Sends, Sites, Tools};
    use Kind::Module;
    vec![
        item(
            Module,
            "module.web-search",
            "search",
            "Web search",
            "Finds pages for the agent",
            "The agent looks things up while it works. Choose who runs the search.",
        )
        .words("internet google searxng tavily brave duckduckgo")
        .choice(
            "Search with",
            vec![
                service(
                    "searxng",
                    "SearXNG",
                    "The server you enter",
                    "Free, on your own server",
                    Some(Need {
                        name: t("Server address"),
                        example: t("https://search.example.com"),
                        secret: false,
                    }),
                ),
                service(
                    "tavily",
                    "Tavily",
                    "api.tavily.com",
                    "1,000 searches a month free, then $8 per 1,000",
                    key("Tavily key"),
                ),
                service(
                    "brave",
                    "Brave Search",
                    "api.search.brave.com",
                    "$5 per 1,000 searches, $5 a month free, needs a card",
                    key("Brave Search key"),
                ),
                Variant {
                    unofficial: true,
                    ..service(
                        "duckduckgo",
                        "DuckDuckGo",
                        "html.duckduckgo.com",
                        "Free",
                        None,
                    )
                },
            ],
        ),
        item(
            Module,
            "module.web-fetch",
            "globe",
            "Web pages",
            "Reads a page as text",
            "The agent opens an address and reads the page as text. No scripts run and no cookies are kept.",
        )
        .words("internet fetch read url address website")
        .reaches(vec![
            asks(Sites, "Any address the agent asks for"),
            asks(Tools, "Read a web page"),
        ]),
        item(
            Module,
            "module.web-request",
            "arrow-right-left",
            "Web requests",
            "Calls a web API",
            "The agent sends a request to a web API. You see the method, address and body before it goes out. Your keys are never added.",
        )
        .words("internet http api rest post get")
        .reaches(vec![
            asks(Sites, "Any address the agent asks for"),
            asks(Sends, "What the request holds"),
            asks(Tools, "Send a web request"),
        ]),
        item(
            Module,
            "module.images",
            "image",
            "Images",
            "Adds pictures to a message",
            "Attach a picture to a message for a model that reads images.",
        )
        .words("pictures photo screenshot vision attach")
        .reaches(vec![does(
            Sends,
            "Pictures you attach, to the model you write to",
        )]),
        item(
            Module,
            "module.voice-input",
            "mic",
            "Voice input",
            "Writes down what you say",
            "Speak instead of typing. The words land in the message box, and you send them.",
        )
        .words("speech dictation microphone talk live")
        .reaches(vec![does(Device, "Microphone, while you record")]),
        item(
            Module,
            "module.read-aloud",
            "volume",
            "Read aloud",
            "Speaks a reply",
            "Adds a button to every reply that reads it to you. The voice runs on this computer.",
        )
        .words("speech voice speak listen warden")
        .reaches(vec![does(Device, "Speakers")]),
        item(
            Module,
            "desktop.control",
            "mouse-pointer",
            "Computer use",
            "Works in your other apps",
            "The agent reads the windows you have open and uses their buttons and fields.",
        )
        .words("desktop control mouse keyboard windows screen automation")
        .reaches(vec![
            does(Device, "Text in your open windows"),
            asks(Device, "Mouse and keyboard, in the apps you allow"),
            does(Tools, "Look at the desktop"),
            asks(Tools, "Use an application"),
        ]),
        item(
            Module,
            "module.learn-corrections",
            "graduation-cap",
            "Learn from corrections",
            "Tests new instructions on past mistakes",
            "Keeps what you correct as a test, and tries new instructions against it before you use them.",
        )
        .words("memory improve feedback tests")
        .reaches(vec![
            does(Files, "Copies of build, CI and readme files of those projects"),
            does(Sends, "Those copies to your model, when you compare"),
        ]),
        item(
            Module,
            "module.hooks",
            "webhook",
            "Hooks",
            "Runs your commands around a step",
            "Your own commands run before or after a tool, and when a run starts or ends. One that fails before a tool stops it.",
        )
        .words("commands scripts events automation")
        .reaches(vec![asks(Programs, "The commands you write")]),
        item(
            Module,
            EXTENSIONS,
            "plug",
            "MCP servers and skills",
            "Lets others add tools",
            "MCP servers bring tools of other programs and services. Skills bring instructions for one kind of work. Each one is turned on by itself.",
        )
        .words("extensions plugins model context protocol")
        .reaches(vec![does(Programs, "The MCP servers you turn on")]),
        item(
            Module,
            ENGINE,
            "cpu",
            "Local models",
            "Runs models on this computer",
            "Runs open models with llama.cpp. Nothing you write leaves this computer.",
        )
        .by("ggml-org", "MIT", "https://github.com/ggml-org/llama.cpp")
        .words("llama.cpp engine offline private gpu gguf")
        .choice(
            "",
            vec![Variant {
                id: t("vulkan-x64"),
                version: t("b12650"),
                bytes: Some(38_939_284),
                sha256: Some(t(
                    "6dea3c0aa58319337bfbe32046d3b36573e8ac742ebefbccc6dedd9b283b6876",
                )),
                access: vec![
                    does(Programs, "llama.cpp, reachable from this computer only"),
                    does(Files, "Models it downloaded"),
                ],
                ..Variant::default()
            }],
        ),
    ]
}

fn servers() -> Vec<Item> {
    use Area::{Keys, Programs, Sends, Sites, Tools};
    use Kind::Server;
    let token = || does(Keys, "GitHub token");
    vec![
        item(
            Server,
            "server.github",
            "Gh",
            "GitHub",
            "Issues, pull requests and code",
            "Works with your repositories: issues, pull requests, reviews and workflow runs.",
        )
        .by("GitHub", "MIT", "https://github.com/github/github-mcp-server")
        .words("git repository issue pr actions")
        .through(EXTENSIONS)
        .suits(Sign::GitHub, "This project is on GitHub")
        .choice(
            "Runs",
            vec![
                Variant {
                    id: t("remote"),
                    name: t("At GitHub"),
                    need: key("GitHub token"),
                    access: vec![
                        does(Sites, "api.githubcopilot.com"),
                        token(),
                        does(Sends, "What each tool is given"),
                        asks(Tools, "Every tool it offers"),
                    ],
                    ..Variant::default()
                },
                Variant {
                    id: t("windows-x64"),
                    name: t("On this computer"),
                    version: t("2.4.2"),
                    bytes: Some(10_060_420),
                    sha256: Some(t(
                        "56b1fdcaa3a1cb6b596a8ca22a37e5d597846553ad9b7f551eada6651ad63aa0",
                    )),
                    need: key("GitHub token"),
                    access: vec![
                        does(Programs, "github-mcp-server"),
                        does(Sites, "api.github.com"),
                        token(),
                        asks(Tools, "Every tool it offers"),
                    ],
                    ..Variant::default()
                },
            ],
        ),
        item(
            Server,
            "server.playwright",
            "Pw",
            "Playwright",
            "Opens and tests web pages",
            "Drives a real browser: opens pages, clicks, fills in forms and takes pictures of the result.",
        )
        .by(
            "Microsoft",
            "Apache-2.0",
            "https://github.com/microsoft/playwright-mcp",
        )
        .words("browser chrome test automation")
        .through(EXTENSIONS)
        .suits(Sign::Browser, "This project has browser tests")
        .choice(
            "",
            vec![Variant {
                id: t("npm"),
                version: t("0.0.88"),
                bytes: Some(101_195),
                requires: Some(t("Node.js")),
                access: vec![
                    does(Programs, "Node.js and a browser"),
                    does(Sites, "Any address its browser opens"),
                    asks(Tools, "Every tool it offers"),
                ],
                ..Variant::default()
            }],
        ),
        item(
            Server,
            "server.context7",
            "C7",
            "Context7",
            "Current documentation of libraries",
            "Looks up the documentation of a library in the version you use.",
        )
        .by("Upstash", "MIT", "https://github.com/upstash/context7")
        .words("docs api reference packages")
        .through(EXTENSIONS)
        .choice(
            "",
            vec![Variant {
                id: t("remote"),
                access: vec![
                    does(Sites, "mcp.context7.com"),
                    does(Sends, "The library and the question"),
                    asks(Tools, "Every tool it offers"),
                ],
                ..Variant::default()
            }],
        ),
        item(
            Server,
            "server.postgres",
            "Pg",
            "Postgres",
            "Reads and tunes a database",
            "Shows tables, runs queries and explains slow ones. It starts in read-only mode.",
        )
        .by(
            "Crystal DBA",
            "MIT",
            "https://github.com/crystaldba/postgres-mcp",
        )
        .words("sql database query index")
        .through(EXTENSIONS)
        .suits(Sign::Postgres, "This project uses Postgres")
        .choice(
            "",
            vec![Variant {
                id: t("pypi"),
                version: t("0.4.0"),
                requires: Some(t("Python and uv")),
                need: Some(Need {
                    name: t("Database address"),
                    example: t("postgres://"),
                    secret: true,
                }),
                access: vec![
                    does(Programs, "Python, in read-only mode"),
                    does(Sites, "The database you enter"),
                    does(Keys, "Database address"),
                    asks(Tools, "Every tool it offers"),
                ],
                ..Variant::default()
            }],
        ),
    ]
}

fn skills() -> Vec<Item> {
    let skill = |id, mark, name, line, about, folder: &'static str, bytes| {
        item(Kind::Skill, id, mark, name, line, about)
            .by("Anthropic", "Apache-2.0", folder)
            .through(EXTENSIONS)
            .choice(
                "",
                vec![Variant {
                    id: t("folder"),
                    version: t("719bc4d"),
                    bytes: Some(bytes),
                    access: vec![does(Area::Files, "Reads its own folder")],
                    ..Variant::default()
                }],
            )
    };
    let mut skills = vec![
        skill(
            "skill.frontend-design",
            "Fd",
            "Frontend design",
            "Layout, type and color of a page",
            "Guides the agent when it designs a page, so the result does not look like a template.",
            "https://github.com/anthropics/skills/tree/main/skills/frontend-design",
            19_564,
        )
        .words("ui css web design"),
        skill(
            "skill.webapp-testing",
            "Wt",
            "Web app testing",
            "Tests a local web app in a browser",
            "Shows the agent how to test a web app that runs on this computer, with Playwright.",
            "https://github.com/anthropics/skills/tree/main/skills/webapp-testing",
            22_394,
        )
        .words("playwright browser qa"),
        skill(
            "skill.mcp-builder",
            "Mb",
            "MCP builder",
            "Writes a new MCP server",
            "Guides the agent through planning, writing and testing an MCP server.",
            "https://github.com/anthropics/skills/tree/main/skills/mcp-builder",
            159_159,
        )
        .words("tools server python typescript"),
    ];
    // Scripts in a skill run like any other command.
    for skill in &mut skills {
        if skill.id != "skill.frontend-design" {
            let runs = asks(Area::Programs, "Its scripts");
            skill.variants[0].access.push(runs);
        }
    }
    skills
}

struct File(&'static str, u64, &'static str, Fits);

/// Fits were worked out for 8 GB of graphics memory and 32 GB of main memory. The
/// runtime replaces them with those of the computer it runs on.
fn models() -> Vec<Item> {
    use Fits::{Graphics, Split, TooLarge};
    let model = |id, mark, name, line, about, files: Vec<File>| {
        let variants = files
            .into_iter()
            .map(|File(name, bytes, sha256, fits)| Variant {
                id: t(name),
                name: t(name),
                bytes: Some(bytes),
                sha256: Some(t(sha256)),
                fits: Some(fits),
                ..Variant::default()
            });
        item(Kind::Model, id, mark, name, line, about)
            .through(ENGINE)
            .choice("Size", variants.collect())
    };
    vec![
        model(
            "model.qwen3.5-9b",
            "Qw",
            "Qwen3.5 9B",
            "All-round, quick on a graphics card",
            "A small all-round model for chat, code and tools.",
            vec![
                File(
                    "Q3_K_M",
                    4_673_643_744,
                    "8fed90306e4f019e2bf35f3766470b7bc59ea1a9dae00f5ceb20b43cb5514393",
                    Graphics,
                ),
                File(
                    "Q4_K_M",
                    5_680_522_464,
                    "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8",
                    Graphics,
                ),
                File(
                    "Q5_K_M",
                    6_577_841_376,
                    "dc2a39aef291f91a9116ad214058da0d86eb648743a124bd8c333787c4b9c91c",
                    Split,
                ),
                File(
                    "Q8_0",
                    9_527_502_048,
                    "809626574d0cb43d4becfa56169980da2bb448f2299270f7be443cb89d0a6ae4",
                    Split,
                ),
            ],
        )
        .by(
            "Qwen, packed by Unsloth",
            "Apache-2.0",
            "https://huggingface.co/unsloth/Qwen3.5-9B-GGUF",
        )
        .words("alibaba gguf small"),
        model(
            "model.qwen3.5-4b",
            "Qw",
            "Qwen3.5 4B",
            "For older graphics cards",
            "A small model for short answers and simple edits.",
            vec![
                File(
                    "Q4_K_M",
                    2_740_937_888,
                    "00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4",
                    Graphics,
                ),
                File(
                    "Q3_K_M",
                    2_293_388_448,
                    "d6981ab4d77ba712b48ef69d69042d75b5e39b9dce5fb5a5b054fd08e06afb95",
                    Graphics,
                ),
            ],
        )
        .by(
            "Qwen, packed by Unsloth",
            "Apache-2.0",
            "https://huggingface.co/unsloth/Qwen3.5-4B-GGUF",
        )
        .words("alibaba gguf small"),
        model(
            "model.gemma-4-12b",
            "Ge",
            "Gemma 4 12B",
            "Writing and languages",
            "A mid-size model that writes well in many languages.",
            vec![
                File(
                    "Q3_K_M",
                    5_693_872_960,
                    "dbf58f4c413b82b27106867eb42f7087e4172a172f6f201e2e11598a6582e504",
                    Graphics,
                ),
                File(
                    "Q4_K_M",
                    7_121_861_440,
                    "0a270ec9fe6b34f4a0d33992b6135117b484ebc4766ab76b51d4ae8c457e4c42",
                    Split,
                ),
                File(
                    "Q5_K_M",
                    8_413_576_000,
                    "32c554c7d1338a23837ae39b3db482213a4a642f96df3b2619f516a2375d16cd",
                    Split,
                ),
                File(
                    "Q8_0",
                    12_669_647_680,
                    "f20e7ff1be28c283eeeb18fc895733791c56a5851d5cd3fe9691b7f7d12afa72",
                    Split,
                ),
            ],
        )
        .by(
            "Google, packed by Unsloth",
            "Apache-2.0",
            "https://huggingface.co/unsloth/gemma-4-12b-it-GGUF",
        )
        .words("google gguf translate"),
        model(
            "model.qwen3-coder-next",
            "Qw",
            "Qwen3 Coder Next",
            "Large, for code",
            "A large model for long coding work. It needs a lot of memory.",
            vec![
                File(
                    "UD-Q2_K_XL",
                    26_760_515_584,
                    "0d2a9559ca1f30a1fcba6b8c31947f371e43039ca589fbccc567059a1579dc0d",
                    Split,
                ),
                File(
                    "Q3_K_M",
                    38_322_487_328,
                    "b12ec74934e548b3e9cb80d05660a9a6a5af1a2aec6fbf5f9e9b4a36626aee75",
                    TooLarge,
                ),
                File(
                    "Q4_K_M",
                    48_528_320_544,
                    "9e6032d2f3b50a60f17ce8bf5a1d85c71af9b53b89c7978020ae7c660f29b090",
                    TooLarge,
                ),
            ],
        )
        .by(
            "Qwen, packed by Unsloth",
            "Apache-2.0",
            "https://huggingface.co/unsloth/Qwen3-Coder-Next-GGUF",
        )
        .words("alibaba gguf programming"),
    ]
}

fn themes() -> Vec<Item> {
    let theme = |id, name, by, source, colors: [u32; 3], words| {
        let mut one = item(Kind::Theme, id, "palette", name, "", "")
            .by(by, "MIT", source)
            .words(words)
            .choice(
                "",
                vec![Variant {
                    id: t("colors"),
                    ..Variant::default()
                }],
            );
        one.colors = Some(colors.map(|color| {
            let [_, r, g, b] = color.to_be_bytes();
            UiColor { r, g, b, a: 255 }
        }));
        one
    };
    vec![
        theme(
            "theme.nord",
            "Nord",
            "Sven Greb",
            "https://github.com/nordtheme/nord",
            [0x2E3440, 0xECEFF4, 0x88C0D0],
            "dark blue cold",
        ),
        theme(
            "theme.catppuccin-mocha",
            "Catppuccin Mocha",
            "Catppuccin",
            "https://github.com/catppuccin/catppuccin",
            [0x1E1E2E, 0xCDD6F4, 0xCBA6F7],
            "dark purple pastel",
        ),
        theme(
            "theme.rose-pine",
            "Ros\u{e9} Pine",
            "Ros\u{e9} Pine",
            "https://github.com/rose-pine/rose-pine-theme",
            [0x191724, 0xE0DEF4, 0xEBBCBA],
            "rose dark pink warm",
        ),
        theme(
            "theme.dracula",
            "Dracula",
            "Dracula",
            "https://github.com/dracula/dracula-theme",
            [0x282A36, 0xF8F8F2, 0xBD93F9],
            "dark purple",
        ),
        theme(
            "theme.tokyo-night",
            "Tokyo Night",
            "Enkia",
            "https://github.com/enkia/tokyo-night-vscode-theme",
            [0x1A1B26, 0xC0CAF5, 0x7AA2F7],
            "dark blue",
        ),
        theme(
            "theme.gruvbox",
            "Gruvbox",
            "Pavel Pertsev",
            "https://github.com/morhetz/gruvbox",
            [0x282828, 0xEBDBB2, 0xFE8019],
            "dark warm orange retro",
        ),
        theme(
            "theme.catppuccin-latte",
            "Catppuccin Latte",
            "Catppuccin",
            "https://github.com/catppuccin/catppuccin",
            [0xEFF1F5, 0x4C4F69, 0x8839EF],
            "light purple pastel",
        ),
        theme(
            "theme.solarized-light",
            "Solarized Light",
            "Ethan Schoonover",
            "https://github.com/altercation/solarized",
            [0xFDF6E3, 0x586E75, 0x268BD2],
            "light cream blue",
        ),
    ]
}

/// Every item, by kind.
pub fn catalog() -> Vec<Item> {
    let mut items = modules();
    items.extend(servers());
    items.extend(skills());
    items.extend(models());
    items.extend(themes());
    items
}
