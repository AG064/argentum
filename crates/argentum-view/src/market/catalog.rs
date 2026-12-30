// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The items Argentum knows. The list is part of the program, so looking through it
//! contacts nobody. Versions, sizes, checksums and prices were read from the
//! publishers on the day in [`CHECKED`].

use argentum_domain::{UiMaterial, UiPreferences};

use super::{Area, Entry, Fits, Item, Kind, Need, Run, Sign, Text, Variant};
use argentum_domain::{code::CODE_CAPABILITY, helpers::HELPERS_CAPABILITY};

use crate::{desk::widgets::WIDGETS, jobs::PicturePart};

/// Whether a program of this computer can be a server. Only Windows can hold one to its
/// limits so far.
pub const PROGRAMS: bool = cfg!(windows);
/// Whether models run on this system. llama.cpp is offered for Windows only.
const MODELS: bool = cfg!(windows);

pub const CHECKED: time::Date = time::macros::date!(2026 - 12 - 26);
/// The module that MCP servers and skills work through.
pub const EXTENSIONS: &str = "extension.external";
/// The module that models of this computer run with.
pub const ENGINE: &str = "local-models";
/// The module that works in other applications.
pub const CONTROL: &str = "desktop.control";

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
        preset: None,
        own: false,
        found: false,
        pictures: None,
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
        variable: t(""),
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
        .words("internet google searxng tavily brave")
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
                        variable: t(""),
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
            "browser.reader",
            "globe",
            "Page reader",
            "Opens web pages beside the chat",
            "Links open as text in the side panel, and a selected part can go into your next message. No scripts run, no pictures load and no cookies are kept. The agent cannot use it.",
        )
        .words("internet browser web page url address website link read")
        .reaches(vec![does(Sites, "The pages you open")]),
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
            CONTROL,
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
            WIDGETS,
            "layout-dashboard",
            "Widgets",
            "Small cards that the agent makes",
            "Ask for one in a chat: test results, a build, open issues, a checklist. It stands in the sidebar, above the message box, in the side panel, in the status bar, on the new chat page or over the window, and you can move it.",
        )
        .words("dashboard cards sidebar panel figures charts status custom interface")
        .reaches(vec![
            does(Files, "Files of the project that a widget shows"),
            asks(Programs, "A command that a widget runs"),
            asks(Sites, "A page that a widget reads"),
            asks(Tools, "Change the widgets"),
        ]),
        item(
            Module,
            HELPERS_CAPABILITY,
            "users",
            "Helpers",
            "Lets the agent hand out parts of a task",
            "Each helper works on its part in a context of its own and gives back one answer, so the chat stays short. Several can work at the same time.",
        )
        .words("subagents agents parallel delegate team context")
        .reaches(vec![
            does(Tools, "Start helpers, which can do what the agent can"),
            does(Sends, "What a helper reads to your model, in requests of its own"),
        ]),
        item(
            Module,
            CODE_CAPABILITY,
            "code",
            "Code checks",
            "Shows the agent errors and types",
            "The agent asks the language server of your project what an editor would show you: errors, types, and where a name is used. That is quicker than a build. Argentum brings no language server and uses the ones on this computer.",
        )
        .words("lsp language server diagnostics lint errors types references rust typescript python go c++ editor")
        .reaches(vec![
            does(Files, "The project"),
            asks(Programs, "A language server, and what it starts, such as cargo"),
            asks(Tools, "Check code"),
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
        .reaches(vec![does(Programs, "The commands you write")]),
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
                run: Run::Engine,
                ..Variant::default()
            }],
        ),
    ]
}

/// An MCP server that answers at an address, with nothing to install.
fn remote(address: &'static str, need: Option<Need>, access: Vec<Entry>) -> Vec<Variant> {
    vec![Variant {
        id: t("remote"),
        need,
        access,
        run: Run::Remote(t(address)),
        ..Variant::default()
    }]
}

fn servers() -> Vec<Item> {
    use Area::{Keys, Programs, Sends, Sites, Tools};
    use Kind::Server;
    let tools = || asks(Tools, "Every tool it offers");
    // The browser that every computer of its kind has.
    let browser = if cfg!(windows) { "msedge" } else { "chrome" };
    vec![
        item(
            Server,
            "server.github",
            "brand-github",
            "GitHub",
            "Issues, pull requests and code",
            "Works with your repositories: issues, pull requests, reviews and workflow runs.",
        )
        .by(
            "GitHub",
            "MIT",
            "https://github.com/github/github-mcp-server",
        )
        .words("git repository issue pr actions")
        .suits(Sign::GitHub, "This project is on GitHub")
        .choice(
            "",
            remote(
                "https://api.githubcopilot.com/mcp/",
                key("GitHub token"),
                vec![
                    does(Sites, "api.githubcopilot.com"),
                    does(Keys, "GitHub token"),
                    does(Sends, "What each tool is given"),
                    tools(),
                ],
            ),
        ),
        item(
            Server,
            "server.playwright",
            "brand-microsoft",
            "Playwright",
            "Opens and tests web pages",
            "Drives a real browser: opens pages, clicks, fills in forms and takes pictures of the result.",
        )
        .by(
            "Microsoft",
            "Apache-2.0",
            "https://github.com/microsoft/playwright-mcp",
        )
        .words("browser chrome edge test automation")
        .suits(Sign::Browser, "This project has browser tests")
        .choice(
            "",
            vec![Variant {
                id: t("npm"),
                version: t("0.0.88"),
                requires: Some(t("Node.js")),
                access: vec![
                    does(Programs, "Node.js and a browser"),
                    does(Sites, "registry.npmjs.org, for its own files"),
                    does(Sites, "Any address its browser opens"),
                    tools(),
                ],
                run: Run::Node {
                    package: t("@playwright/mcp@0.0.88"),
                    day: t("2026-12-26"),
                    args: vec![t("--browser"), t(browser)],
                },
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
        .choice(
            "",
            remote(
                "https://mcp.context7.com/mcp",
                None,
                vec![
                    does(Sites, "mcp.context7.com"),
                    does(Sends, "The library and the question"),
                    tools(),
                ],
            ),
        ),
        item(
            Server,
            "server.deepwiki",
            "brand-devin",
            "DeepWiki",
            "Explains public repositories",
            "Answers questions about a public GitHub repository from pages written about its code.",
        )
        .by(
            "Cognition",
            "",
            "https://docs.devin.ai/work-with-devin/deepwiki-mcp",
        )
        .words("docs github code wiki devin")
        .choice(
            "",
            remote(
                "https://mcp.deepwiki.com/mcp",
                None,
                vec![
                    does(Sites, "mcp.deepwiki.com"),
                    does(Sends, "The repository and the question"),
                    tools(),
                ],
            ),
        ),
        item(
            Server,
            "server.microsoft-learn",
            "brand-microsoft",
            "Microsoft Learn",
            "Documentation of Windows, .NET and Azure",
            "Searches the documentation of Microsoft and finds code samples in it.",
        )
        .by(
            "Microsoft",
            "CC-BY-4.0",
            "https://github.com/MicrosoftDocs/mcp",
        )
        .words("docs csharp dotnet windows powershell azure")
        .suits(Sign::Microsoft, "This project uses .NET")
        .choice(
            "",
            remote(
                "https://learn.microsoft.com/api/mcp",
                None,
                vec![
                    does(Sites, "learn.microsoft.com"),
                    does(Sends, "The words it searches for"),
                    tools(),
                ],
            ),
        ),
        item(
            Server,
            "server.huggingface",
            "brand-huggingface",
            "Hugging Face",
            "Finds models, data and papers",
            "Searches the models, datasets, demos and papers on Hugging Face.",
        )
        .by(
            "Hugging Face",
            "MIT",
            "https://github.com/huggingface/hf-mcp-server",
        )
        .words("ai datasets spaces hub machine learning")
        .choice(
            "",
            remote(
                "https://huggingface.co/mcp",
                None,
                vec![
                    does(Sites, "huggingface.co"),
                    does(Sends, "The words it searches for"),
                    tools(),
                ],
            ),
        ),
        item(
            Server,
            "server.cloudflare-docs",
            "brand-cloudflare",
            "Cloudflare docs",
            "Documentation of Cloudflare",
            "Searches the documentation of Workers, Pages, R2 and the rest of Cloudflare.",
        )
        .by(
            "Cloudflare",
            "Apache-2.0",
            "https://github.com/cloudflare/mcp-server-cloudflare",
        )
        .words("docs workers pages wrangler")
        .suits(Sign::Cloudflare, "This project runs on Cloudflare")
        .choice(
            "",
            remote(
                "https://docs.mcp.cloudflare.com/mcp",
                None,
                vec![
                    does(Sites, "docs.mcp.cloudflare.com"),
                    does(Sends, "The words it searches for"),
                    tools(),
                ],
            ),
        ),
    ]
    .into_iter()
    .map(|server| server.through(EXTENSIONS))
    .collect()
}

/// The skills of the project itself, from the folder `skills`. They are part of the
/// program, so nothing is downloaded. A changed text needs a new version here.
fn own_skills() -> Vec<Item> {
    macro_rules! skill {
        ($folder:literal, $version:literal, $name:literal, $line:literal, $about:literal) => {{
            let mut skill = item(
                Kind::Skill,
                concat!("skill.", $folder),
                "book-open",
                $name,
                $line,
                $about,
            )
            .through(EXTENSIONS)
            .choice(
                "",
                vec![Variant {
                    id: t("folder"),
                    version: t($version),
                    access: vec![does(Area::Files, "Reads its own folder")],
                    run: Run::Packed(vec![(
                        t("SKILL.md"),
                        t(include_str!(concat!(
                            "../../../../skills/",
                            $folder,
                            "/SKILL.md"
                        ))),
                    )]),
                    ..Variant::default()
                }],
            );
            skill.source = Some(t(concat!(
                "https://github.com/AG064/argentum/tree/HEAD/skills/",
                $folder
            )));
            skill
        }};
    }
    let mut skills = vec![
        skill!(
            "review-changes",
            "1",
            "Change review",
            "Finds what is wrong with a change",
            "The agent reads a change and the code around it, proves each problem it reports, and says whether the change can go in."
        )
        .words("code review diff pull request merge check"),
        skill!(
            "find-the-cause",
            "1",
            "Bug hunt",
            "Finds the cause before it fixes",
            "The agent makes a bug happen again, narrows it down to its cause, and fixes that with a test."
        )
        .words("debug crash error failing test flaky bisect"),
        skill!(
            "release-notes",
            "1",
            "Release notes",
            "Says what changed, for your users",
            "The agent goes through the Git history since the last release and writes what users can see and what they have to do."
        )
        .words("changelog release version history"),
        skill!(
            "project-instructions",
            "1",
            "Project instructions",
            "Writes AGENTS.md for your project",
            "The agent finds out how your project is built and tested, and writes down what it would otherwise get wrong."
        )
        .words("agents.md rules setup init claude.md"),
        skill!(
            "write-a-skill",
            "1",
            "Skill writer",
            "Turns how you work into a skill",
            "The agent writes down how you do a kind of task, so that it does it that way the next time."
        )
        .words("create skill teach template"),
        skill!(
            "design-a-widget",
            "1",
            "Widget design",
            "Plans a widget that is worth its place",
            "Guides the agent when it makes a widget: one question, values it has checked, and only what helps."
        )
        .words("dashboard card status interface"),
    ];
    if let Some(widget) = skills.last_mut() {
        widget.variants[0].requires = Some(t("The Widgets module"));
    }
    skills
}

/// The commit of `anthropics/skills` that was read.
const SKILLS: &str = "719bc4d770751e89b8937629f83a2f87bcdef070";
const APACHE: &str = "bc6b3af2f331cbc7fb0da1344efb2cbe5877a31498b4d70dbc7000f3405a1362";

fn skills() -> Vec<Item> {
    let skill = |id,
                 mark,
                 name,
                 line,
                 about,
                 folder,
                 bytes,
                 files: Vec<(&'static str, &'static str)>| {
        let mut access = vec![does(Area::Files, "Reads its own folder")];
        // Scripts in a skill run like any other command.
        if files.iter().any(|(path, _)| path.ends_with(".py")) {
            access.push(asks(Area::Programs, "Its scripts"));
        }
        let mut skill = item(Kind::Skill, id, mark, name, line, about)
            .by("Anthropic", "Apache-2.0", "")
            .through(EXTENSIONS)
            .choice(
                "",
                vec![Variant {
                    id: t("folder"),
                    version: t(SKILLS.split_at(7).0),
                    bytes: Some(bytes),
                    access,
                    run: Run::Files {
                        base: format!(
                            "https://raw.githubusercontent.com/anthropics/skills/{SKILLS}/skills/{folder}/"
                        )
                        .into(),
                        files: files.into_iter().map(|(at, sum)| (t(at), t(sum))).collect(),
                    },
                    ..Variant::default()
                }],
            );
        let page = format!("https://github.com/anthropics/skills/tree/{SKILLS}/skills/{folder}");
        skill.source = Some(page.into());
        skill
    };
    vec![
        skill(
            "skill.frontend-design",
            "brand-anthropic",
            "Frontend design",
            "Layout, type and color of a page",
            "Guides the agent when it designs a page, so the result does not look like a template.",
            "frontend-design",
            19_564,
            vec![
                (
                    "LICENSE.txt",
                    "0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594",
                ),
                (
                    "SKILL.md",
                    "d91970639e9f5c37682ac7ab60094d35f1c7c1f38d731bd56396563aee10c1d3",
                ),
            ],
        )
        .words("ui css web design"),
        skill(
            "skill.webapp-testing",
            "brand-anthropic",
            "Web app testing",
            "Tests a local web app in a browser",
            "Shows the agent how to test a web app that runs on this computer, with Playwright.",
            "webapp-testing",
            22_394,
            vec![
                ("LICENSE.txt", APACHE),
                (
                    "SKILL.md",
                    "51b7349e77ec63b7744a6f63647e7566a0b4d2e301121cc10e8c2113af6556a2",
                ),
                (
                    "examples/console_logging.py",
                    "ea46877289acb82da7e7ce59d0bc37c8977cd57e2a006d0c88d7a1c625bf95da",
                ),
                (
                    "examples/element_discovery.py",
                    "d63c89604a22f8845d724e95dda45db49b1bf57c25ce0a83afbb7b8da3d402f0",
                ),
                (
                    "examples/static_html_automation.py",
                    "9d533aafb875ee3ab8b8ebf8f5b9003ac8d999da3d09b285cce252e623140064",
                ),
                (
                    "scripts/with_server.py",
                    "b0dcf4918935b795f4eda9821579b9902119235ff4447f687a30286e7d0925fd",
                ),
            ],
        )
        .words("playwright browser qa"),
        skill(
            "skill.mcp-builder",
            "brand-anthropic",
            "MCP builder",
            "Writes a new MCP server",
            "Guides the agent through planning, writing and testing an MCP server.",
            "mcp-builder",
            159_159,
            vec![
                ("LICENSE.txt", APACHE),
                (
                    "SKILL.md",
                    "b483b56d6673134497e45489c317f26ae0f1429c194db0297e43073e17e6748c",
                ),
                (
                    "reference/evaluation.md",
                    "8c99479f8a2d22a636c38e274537aac3610879e26f34e0709825077c4576f427",
                ),
                (
                    "reference/mcp_best_practices.md",
                    "80fb4369a349447cf18ecdd7494fe7938b6065377e9f08c077cec411093a3007",
                ),
                (
                    "reference/node_mcp_server.md",
                    "ee3c95d812e450f6168b734390d0c9ef6f8ebeef041d73a122c972dfbd4d476a",
                ),
                (
                    "reference/node_mcp_server_v2.md",
                    "49b2fe48f33910b743ae3a56353fffa5d5f252f531053f24f2da4e5914c0d3aa",
                ),
                (
                    "reference/python_mcp_server.md",
                    "2da52f77e675191014ca2e146a4b95aa04d0ca7dd7e2b100322df15ade685e80",
                ),
                (
                    "scripts/connections.py",
                    "9403668a2041568772082a8b334122c1f88daf0541fb393af4522d0094a47a6e",
                ),
                (
                    "scripts/evaluation.py",
                    "49ed1d17cdce5da101b210197740713f49b935c29d4f339542a14b132658e6f7",
                ),
                (
                    "scripts/example_evaluation.xml",
                    "9272b348ddcc4b06ba562367ccd0770e018158c0068ac5116d5e34aaeff8777a",
                ),
                (
                    "scripts/requirements.txt",
                    "d5d7558b2368ecea9dfeed7d1fbc71ee9e0750bebd1282faa527d528a344c3c7",
                ),
            ],
        )
        .words("tools server python typescript"),
    ]
}

struct File(&'static str, u64, &'static str, Fits);

/// The size and the checksum of what lets a model read pictures.
type Eyes = Option<(u64, &'static str)>;

/// Fits were worked out for 8 GB of graphics memory and 32 GB of main memory. The
/// runtime replaces them with those of the computer it runs on.
fn models() -> Vec<Item> {
    use Fits::{Graphics, Split, TooLarge};
    let model = |id,
                 mark,
                 name,
                 line,
                 about,
                 (repo, stem): (&'static str, &'static str),
                 eyes: Eyes,
                 files: Vec<File>| {
        let variants = files
            .into_iter()
            .map(|File(name, bytes, sha256, fits)| Variant {
                id: t(name),
                name: t(name),
                bytes: Some(bytes),
                pictures: eyes.map(|(bytes, sha256)| PicturePart {
                    bytes,
                    sha256: sha256.to_owned(),
                }),
                sha256: Some(t(sha256)),
                fits: Some(fits),
                run: Run::Hub {
                    repo: t(repo),
                    file: format!("{stem}-{name}.gguf").into(),
                },
                ..Variant::default()
            });
        item(Kind::Model, id, mark, name, line, about)
            .through(ENGINE)
            .choice("Size", variants.collect())
    };
    vec![
        model(
            "model.qwen3.5-9b",
            "brand-qwen",
            "Qwen3.5 9B",
            "All-round, quick on a graphics card",
            "A small all-round model for chat, code and tools.",
            ("unsloth/Qwen3.5-9B-GGUF", "Qwen3.5-9B"),
            Some((
                918_166_080,
                "f70dc3509053962b0d0d3ee8a7eacebf5d60aa560cad78254ae8698516ae029f",
            )),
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
            "brand-qwen",
            "Qwen3.5 4B",
            "For older graphics cards",
            "A small model for short answers and simple edits.",
            ("unsloth/Qwen3.5-4B-GGUF", "Qwen3.5-4B"),
            Some((
                672_423_616,
                "cd88edcf8d031894960bb0c9c5b9b7e1fea6ebee02b9f7ce925a00d12891f864",
            )),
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
            "brand-google",
            "Gemma 4 12B",
            "Writing and languages",
            "A mid-size model that writes well in many languages.",
            ("unsloth/gemma-4-12b-it-GGUF", "gemma-4-12b-it"),
            Some((
                175_115_840,
                "91f086971e56d7a7d8d39e271873fccdb49541bd259d6e02c401a4f1cb7a219e",
            )),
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
            "brand-qwen",
            "Qwen3 Coder Next",
            "Large, for code",
            "A large model for long coding work. It needs a lot of memory.",
            ("unsloth/Qwen3-Coder-Next-GGUF", "Qwen3-Coder-Next"),
            None,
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

/// Who made a theme, under which license, where it is, and other words for it.
type Maker = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

const MAKERS: &[Maker] = &[
    (
        "nord",
        "Sven Greb",
        "MIT",
        "https://github.com/nordtheme/nord",
        "blue cold",
    ),
    (
        "catppuccin-mocha",
        "Catppuccin",
        "MIT",
        "https://github.com/catppuccin/catppuccin",
        "purple pastel",
    ),
    (
        "catppuccin-latte",
        "Catppuccin",
        "MIT",
        "https://github.com/catppuccin/catppuccin",
        "purple pastel",
    ),
    (
        "tokyo-night",
        "Enkia",
        "MIT",
        "https://github.com/enkia/tokyo-night-vscode-theme",
        "blue neon",
    ),
    (
        "dracula",
        "Dracula",
        "MIT",
        "https://github.com/dracula/dracula-theme",
        "purple",
    ),
    (
        "one-dark",
        "GitHub",
        "MIT",
        "https://github.com/atom/atom/tree/master/packages/one-dark-ui",
        "atom gray",
    ),
    (
        "gruvbox",
        "Pavel Pertsev",
        "MIT",
        "https://github.com/morhetz/gruvbox",
        "warm orange retro",
    ),
    (
        "rose-pine",
        "Ros\u{e9} Pine",
        "MIT",
        "https://github.com/rose-pine/rose-pine-theme",
        "rose pink warm",
    ),
    (
        "rose-pine-dawn",
        "Ros\u{e9} Pine",
        "MIT",
        "https://github.com/rose-pine/rose-pine-theme",
        "rose pink warm",
    ),
    (
        "everforest",
        "Sainnhe Park",
        "MIT",
        "https://github.com/sainnhe/everforest",
        "green forest",
    ),
    (
        "kanagawa",
        "Tommaso Laurenzi",
        "MIT",
        "https://github.com/rebelot/kanagawa.nvim",
        "blue ink wave",
    ),
    (
        "solarized-dark",
        "Ethan Schoonover",
        "MIT",
        "https://github.com/altercation/solarized",
        "teal blue",
    ),
    (
        "solarized-light",
        "Ethan Schoonover",
        "MIT",
        "https://github.com/altercation/solarized",
        "cream blue",
    ),
    (
        "github-light",
        "GitHub",
        "MIT",
        "https://github.com/primer/github-vscode-theme",
        "white blue",
    ),
];

/// The themes of the program, each with its own page.
fn themes() -> Vec<Item> {
    let themes = crate::settings::themes().map(|preset| {
        let mut one = item(Kind::Theme, "", "palette", preset.label, "", preset.detail).choice(
            "",
            vec![Variant {
                id: t("colors"),
                ..Variant::default()
            }],
        );
        let light = UiPreferences {
            preset: preset.id.into(),
            ..UiPreferences::default()
        };
        let light = light
            .resolved_colors()
            .get("canvas")
            .is_some_and(|back| crate::palette::is_light(*back));
        let mut words = vec![if light { "light" } else { "dark" }];
        match preset.style.material {
            UiMaterial::Glass => words.push("glass transparent clear blur"),
            UiMaterial::Frosted | UiMaterial::Solid => {}
        }
        if let Some((_, by, license, source, more)) =
            MAKERS.iter().find(|(id, ..)| *id == preset.id)
        {
            one = one.by(by, license, source);
            words.push(more);
        }
        one.id = format!("theme.{}", preset.id).into();
        one.words = words.join(" ").into();
        one.preset = Some(preset.id);
        one
    });
    themes.collect()
}

/// Every item, by kind.
pub fn catalog() -> Vec<Item> {
    let mut items = modules();
    items.extend(servers());
    items.extend(own_skills());
    items.extend(skills());
    items.extend(models());
    items.extend(themes());
    items
}

/// The items for a phone. It has apps where a computer has windows, and one column.
pub fn offered_on_phone() -> Vec<Item> {
    let mut items = offered();
    // It works with a browser that only a computer has.
    items.retain(|item| item.id != "skill.webapp-testing");
    for item in &mut items {
        match &*item.id {
            CONTROL => *item = phone_use(),
            "module.read-aloud" => {
                item.about = t(said!(
                    "Adds a button to every reply that reads it to you, with the voice of your phone."
                ));
            }
            WIDGETS => {
                item.about = t(said!(
                    "Ask for one in a chat: test results, a build, open issues, a checklist. It stands in the sidebar, above the message box, in the panel or on the new chat page, and you can move it."
                ));
            }
            _ => {}
        }
    }
    items
}

fn phone_use() -> Item {
    item(
        Kind::Module,
        CONTROL,
        "pointer",
        said!("Phone use"),
        said!("Works in your other apps"),
        said!("The agent reads the app that is open and presses its buttons and fields."),
    )
    .words("phone control tap touch apps screen automation accessibility")
    .reaches(vec![
        does(Area::Device, said!("Text in the app that is open")),
        asks(
            Area::Device,
            said!("Taps and typing, in the apps you allow"),
        ),
        does(Area::Tools, said!("Look at the phone")),
        asks(Area::Tools, said!("Use an app")),
    ])
}

/// The items that work on this system.
pub fn offered() -> Vec<Item> {
    let mut items = catalog();
    let is_program = |one: &Variant| matches!(one.run, Run::Node { .. } | Run::Program(_));
    items.retain_mut(|item| {
        item.variants.retain(|one| PROGRAMS || !is_program(one));
        let model = item.kind == Kind::Model || item.id == ENGINE;
        let code = item.id == CODE_CAPABILITY;
        !item.variants.is_empty() && (MODELS || !model) && (PROGRAMS || !code)
    });
    items
}
