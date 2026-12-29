// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Who made a model, and a short name for it where there is little room.
//!
//! Both are read from the name alone and are only for the screen. Requests always use
//! the model ID.

use crate::ProviderKind;

/// The hosts of known providers and the names of their marks.
pub const PROVIDERS: [(&str, &str); 32] = [
    ("api.openai.com", "openai"),
    ("chatgpt.com", "openai"),
    ("api.anthropic.com", "anthropic"),
    ("api.deepseek.com", "deepseek"),
    ("api.minimax.io", "minimax"),
    ("generativelanguage.googleapis.com", "gemini"),
    ("openrouter.ai", "openrouter"),
    ("opencode.ai", "opencode"),
    ("api.groq.com", "groq"),
    ("api.mistral.ai", "mistral"),
    ("api.x.ai", "xai"),
    ("api.together.xyz", "together"),
    ("api.fireworks.ai", "fireworks"),
    ("api.cerebras.ai", "cerebras"),
    ("api.perplexity.ai", "perplexity"),
    ("api.cohere.com", "cohere"),
    ("api.moonshot.ai", "moonshot"),
    ("api.z.ai", "zai"),
    ("dashscope-intl.aliyuncs.com", "qwen"),
    ("models.github.ai", "github"),
    ("api.deepinfra.com", "deepinfra"),
    ("api.novita.ai", "novita"),
    ("api.sambanova.ai", "sambanova"),
    ("integrate.api.nvidia.com", "nvidia"),
    ("router.huggingface.co", "huggingface"),
    ("llm.chutes.ai", "chutes"),
    ("api.venice.ai", "venice"),
    ("ai-gateway.vercel.sh", "vercel"),
    ("api.tokenfactory.nebius.com", "nebius"),
    ("api.hyperbolic.xyz", "hyperbolic"),
    ("api.siliconflow.com", "siliconcloud"),
    ("api.featherless.ai", "featherless"),
];

/// The name of a provider's mark. The address must be the provider's own, so another
/// server cannot carry it.
#[must_use]
pub fn provider_mark(endpoint: &str, kind: ProviderKind) -> Option<&'static str> {
    let (scheme, rest) = endpoint.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    if scheme == "http" {
        return match (kind, host) {
            (ProviderKind::LocalLmStudio, _) => Some("lmstudio"),
            (_, "127.0.0.1:11434" | "localhost:11434") => Some("ollama"),
            _ => None,
        };
    }
    if scheme != "https" {
        return None;
    }
    if host.ends_with(".openai.azure.com") && !host.contains('@') {
        return Some("azure");
    }
    let known = PROVIDERS.iter().find(|(own, _)| *own == host);
    known.map(|(_, mark)| *mark)
}

/// Who made a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    Claude,
    Cohere,
    DeepSeek,
    Gemini,
    Gemma,
    Glm,
    Granite,
    Grok,
    Hunyuan,
    Kimi,
    Llama,
    MiMo,
    MiniMax,
    Mistral,
    Nemotron,
    OpenAi,
    Phi,
    Qwen,
    Step,
}

impl Maker {
    pub const ALL: [Self; 19] = [
        Self::Claude,
        Self::Cohere,
        Self::DeepSeek,
        Self::Gemini,
        Self::Gemma,
        Self::Glm,
        Self::Granite,
        Self::Grok,
        Self::Hunyuan,
        Self::Kimi,
        Self::Llama,
        Self::MiMo,
        Self::MiniMax,
        Self::Mistral,
        Self::Nemotron,
        Self::OpenAi,
        Self::Phi,
        Self::Qwen,
        Self::Step,
    ];

    /// The name of its mark.
    #[must_use]
    pub const fn mark(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Cohere => "cohere",
            Self::DeepSeek => "deepseek",
            Self::Gemini => "gemini",
            Self::Gemma => "google",
            Self::Glm => "zai",
            Self::Granite => "ibm",
            Self::Grok => "grok",
            Self::Hunyuan => "hunyuan",
            Self::Kimi => "kimi",
            Self::Llama => "meta",
            Self::MiMo => "xiaomi",
            Self::MiniMax => "minimax",
            Self::Mistral => "mistral",
            Self::Nemotron => "nvidia",
            Self::OpenAi => "openai",
            Self::Phi => "microsoft",
            Self::Qwen => "qwen",
            Self::Step => "stepfun",
        }
    }
}

/// How the short name of a family starts.
#[derive(Clone, Copy)]
enum Start {
    /// The maker's mark says it: "Sonnet 5.5", "V4.1 Flash". Without the mark it is
    /// "Claude Sonnet 5.5".
    Left(&'static str),
    /// "GPT-5.6 Sol", "GLM-5.3"
    Dash(&'static str),
    /// "Kimi K3", "Qwen3.5 9B"
    Word(&'static str),
}

/// The first word of a name, whose it is, and how it is written.
const FAMILIES: [(&str, Maker, Start); 23] = [
    ("claude", Maker::Claude, Start::Left("Claude")),
    ("codestral", Maker::Mistral, Start::Word("Codestral")),
    ("command", Maker::Cohere, Start::Word("Command")),
    ("deepseek", Maker::DeepSeek, Start::Left("DeepSeek")),
    ("devstral", Maker::Mistral, Start::Word("Devstral")),
    ("gemini", Maker::Gemini, Start::Word("Gemini")),
    ("gemma", Maker::Gemma, Start::Word("Gemma")),
    ("glm", Maker::Glm, Start::Dash("GLM")),
    ("gpt", Maker::OpenAi, Start::Dash("GPT")),
    ("granite", Maker::Granite, Start::Word("Granite")),
    ("grok", Maker::Grok, Start::Word("Grok")),
    ("hunyuan", Maker::Hunyuan, Start::Word("Hunyuan")),
    ("hy", Maker::Hunyuan, Start::Word("Hy")),
    ("kimi", Maker::Kimi, Start::Word("Kimi")),
    ("llama", Maker::Llama, Start::Word("Llama")),
    ("magistral", Maker::Mistral, Start::Word("Magistral")),
    ("mimo", Maker::MiMo, Start::Word("MiMo")),
    ("minimax", Maker::MiniMax, Start::Word("MiniMax")),
    ("mistral", Maker::Mistral, Start::Word("Mistral")),
    ("nemotron", Maker::Nemotron, Start::Word("Nemotron")),
    ("phi", Maker::Phi, Start::Word("Phi")),
    ("qwen", Maker::Qwen, Start::Word("Qwen")),
    ("step", Maker::Step, Start::Word("Step")),
];

/// Longer names are no names.
const LONGEST: usize = 200;

/// The words of a name without who offers it and without the kind of file.
fn words(name: &str) -> Vec<&str> {
    let name = name.trim();
    // "DeepSeek: DeepSeek V4.1 Flash" is how some lists write it.
    let name = name.rsplit_once(": ").map_or(name, |(_, name)| name);
    let name = name.rsplit('/').next().unwrap_or(name);
    let name = name
        .strip_suffix(".gguf")
        .or_else(|| name.strip_suffix(".GGUF"))
        .unwrap_or(name);
    let mut words: Vec<_> = name
        .split(|sign: char| "-_: ()".contains(sign))
        .filter(|word| !word.is_empty())
        .collect();
    // "Meta-Llama-3.1-8B"
    if words.len() > 1
        && words[0].eq_ignore_ascii_case("meta")
        && words[1].to_ascii_lowercase().starts_with("llama")
    {
        words.remove(0);
    }
    words
}

/// The family of the first word, and the version that is written onto it: "Qwen3.5".
fn family(first: &str) -> Option<(Maker, Start, &str)> {
    let letters = first
        .find(|sign: char| !sign.is_ascii_alphabetic())
        .unwrap_or(first.len());
    let (word, version) = first.split_at(letters);
    if !version
        .bytes()
        .all(|sign| sign.is_ascii_digit() || sign == b'.')
    {
        return None;
    }
    FAMILIES
        .iter()
        .find(|(known, ..)| word.eq_ignore_ascii_case(known))
        .map(|(_, maker, start)| (*maker, *start, version))
}

/// Who made the model with this ID or name, if the name says so.
#[must_use]
pub fn model_maker(name: &str) -> Option<Maker> {
    if name.len() > LONGEST {
        return None;
    }
    let words = words(name);
    let first = *words.first()?;
    // "o4-mini", "chatgpt-4o-latest", "codex-mini"
    let mut signs = first.bytes();
    let numbered = matches!(signs.next(), Some(b'o' | b'O'))
        && signs.next().is_some_and(|sign| sign.is_ascii_digit())
        && signs.next().is_none();
    let word = first.to_ascii_lowercase();
    if numbered || word == "chatgpt" || word == "codex" {
        return Some(Maker::OpenAi);
    }
    // "nvidia-nemotron-3"
    let second = (word == "nvidia").then(|| words.get(1)).flatten();
    family(second.unwrap_or(&first)).map(|(maker, ..)| maker)
}

fn digits(word: &str, lengths: std::ops::RangeInclusive<usize>) -> bool {
    lengths.contains(&word.len()) && word.bytes().all(|sign| sign.is_ascii_digit())
}

/// "Q4", "IQ3", "FP8", "BF16": how a file or a server stores the numbers.
fn stores(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    ["iq", "q", "fp", "bf", "int"].iter().any(|start| {
        word.strip_prefix(start)
            .is_some_and(|rest| digits(rest, 1..=2))
    })
}

/// "8B", "1.7b": how large the model is.
fn size(word: &str) -> bool {
    word.strip_suffix(['b', 'B']).is_some_and(|number| {
        number.starts_with(|sign: char| sign.is_ascii_digit())
            && number
                .bytes()
                .all(|sign| sign.is_ascii_digit() || sign == b'.')
    })
}

/// Takes away how it is stored, the day it was built, and what every such model is.
fn trim(words: &mut Vec<&str>) {
    if let Some(at) = words.iter().skip(1).position(|word| stores(word)) {
        // What follows belongs to it: "Q4_K_M".
        words.truncate(at + 1);
    }
    let mut first = true;
    words.retain(|word| std::mem::take(&mut first) || !word.eq_ignore_ascii_case("instruct"));
    loop {
        let count = words.len();
        if count > 3
            && digits(words[count - 3], 4..=4)
            && digits(words[count - 2], 2..=2)
            && digits(words[count - 1], 2..=2)
        {
            words.truncate(count - 3);
            continue;
        }
        // "05-2026"
        if count > 2
            && digits(words[count - 2], 2..=2)
            && digits(words[count - 1], 4..=4)
            && words[count - 1].starts_with("20")
        {
            words.truncate(count - 2);
            continue;
        }
        let Some(last) = words.last().filter(|_| count > 1) else {
            return;
        };
        let known = ["latest", "it", "gguf", "ud"];
        let day = digits(last, 4..=4) || digits(last, 6..=6) || digits(last, 8..=8);
        if !day && !known.iter().any(|word| last.eq_ignore_ascii_case(word)) {
            return;
        }
        words.pop();
    }
}

/// "flash" to "Flash", "9b" to "9B". What has capitals already keeps them.
fn written(word: &str) -> String {
    let versioned = |start: char| {
        word.strip_prefix([start, start.to_ascii_uppercase()])
            .is_some_and(|rest| rest.starts_with(|sign: char| sign.is_ascii_digit()))
    };
    let kinds = ["oss", "vl"];
    if size(word)
        || ['v', 'k', 'm', 'r'].into_iter().any(versioned)
        || kinds.iter().any(|kind| word.eq_ignore_ascii_case(kind))
    {
        return word.to_ascii_uppercase();
    }
    if word.bytes().any(|sign| sign.is_ascii_uppercase()) {
        return word.to_owned();
    }
    let mut signs = word.chars();
    signs.next().map_or_else(String::new, |first| {
        first.to_ascii_uppercase().to_string() + signs.as_str()
    })
}

/// A short name for a model of a known family: "DeepSeek-V4.1-Flash-1017" is "V4.1 Flash".
///
/// Without the maker's mark beside it, it is "DeepSeek V4.1 Flash". Nothing when the family
/// is unknown, or when too little would be left to know the model by. The full name is the
/// one to show then.
#[must_use]
pub fn short_model_name(name: &str, marked: bool) -> Option<String> {
    if name.len() > LONGEST {
        return None;
    }
    let mut words = words(name);
    let (maker, start, version) = family(words.first()?)?;
    trim(&mut words);
    let mut parts: Vec<String> = Vec::new();
    for (ix, word) in words.iter().enumerate().skip(1) {
        // IDs write "5.5" as "5-5".
        let before = words[ix - 1];
        if digits(word, 1..=2) && digits(before, 1..=1) {
            if let Some(part) = parts.last_mut() {
                part.push('.');
                part.push_str(word);
                continue;
            }
        }
        // "A3B" tells how much of a "30B" works at a time.
        if size(before) && word.strip_prefix(['a', 'A']).is_some_and(size) {
            continue;
        }
        parts.push(written(word));
    }
    // "claude-3-5-haiku" is an old way to write "Haiku 3.5".
    if maker == Maker::Claude
        && parts.len() == 2
        && parts[0].starts_with(|sign: char| sign.is_ascii_digit())
    {
        parts.swap(0, 1);
    }
    let rest = parts.join(" ");
    let short = match start {
        Start::Left(maker) => {
            let told = rest.bytes().any(|sign| sign.is_ascii_digit());
            if !version.is_empty() || !told {
                return None;
            }
            if marked {
                rest
            } else {
                format!("{maker} {rest}")
            }
        }
        Start::Dash(word) | Start::Word(word) if rest.is_empty() => format!("{word}{version}"),
        Start::Dash(word) if version.is_empty() => format!("{word}-{rest}"),
        Start::Dash(word) | Start::Word(word) => format!("{word}{version} {rest}"),
    };
    (!short.is_empty()).then_some(short)
}

/// The short name of a model among the others to choose from, or its full name when it has
/// none or another model would be called the same.
#[must_use]
pub fn short_model_name_among<'a>(
    name: &str,
    marked: bool,
    others: impl IntoIterator<Item = &'a str>,
) -> String {
    let Some(short) = short_model_name(name, marked) else {
        return name.to_owned();
    };
    let same = others
        .into_iter()
        .any(|other| other != name && short_model_name(other, marked).as_deref() == Some(&short));
    if same {
        name.to_owned()
    } else {
        short
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_get_shorter() {
        for (name, short) in [
            ("DeepSeek-V4.1-Flash-1017", "V4.1 Flash"),
            ("DeepSeek-V4-Pro", "V4 Pro"),
            ("DeepSeek V4.1 Flash", "V4.1 Flash"),
            ("deepseek-v4.1-flash-fast", "V4.1 Flash Fast"),
            ("DeepSeek: DeepSeek V4.1 Flash (free)", "V4.1 Flash Free"),
            ("deepseek/deepseek-v4.1-flash:free", "V4.1 Flash Free"),
            ("deepseek-r1", "R1"),
            ("claude-sonnet-5-5", "Sonnet 5.5"),
            ("Claude Sonnet 5.6", "Sonnet 5.6"),
            ("anthropic/claude-sonnet-5-5-20251001", "Sonnet 5.5"),
            ("claude-opus-4-20250514", "Opus 4"),
            ("claude-3-5-haiku-20241022", "Haiku 3.5"),
            ("gpt-5.6", "GPT-5.6"),
            ("gpt-5.6-sol", "GPT-5.6 Sol"),
            ("openai/gpt-oss-120b", "GPT-OSS 120B"),
            ("openai/gpt-4o-mini", "GPT-4o Mini"),
            ("gpt-4o-2024-08-06", "GPT-4o"),
            ("glm-5.3", "GLM-5.3"),
            ("kimi-k3", "Kimi K3"),
            ("MiniMax-M2.7", "MiniMax M2.7"),
            ("mimo-v2.5-pro", "MiMo V2.5 Pro"),
            ("gemini-4-argon", "Gemini 4 Argon"),
            ("grok-4.6", "Grok 4.6"),
            ("Qwen3.5-9B-Q4_K_M.gguf", "Qwen3.5 9B"),
            ("Qwen/Qwen3-Coder-Next-FP8", "Qwen3 Coder Next"),
            (
                "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF",
                "Qwen3 Coder 30B",
            ),
            (
                "Devstral-Small-2-24B-Instruct-2512-GGUF",
                "Devstral Small 2 24B",
            ),
            ("Meta-Llama-3.1-8B-Instruct", "Llama 3.1 8B"),
            (
                "qwen3-coder-480b-a35b-instruct-turbo",
                "Qwen3 Coder 480B Turbo",
            ),
            ("command-a-plus-05-2026", "Command A Plus"),
            ("accounts/fireworks/models/kimi-k3", "Kimi K3"),
            ("gpt-oss:20b", "GPT-OSS 20B"),
            ("gemma-4-12b-it", "Gemma 4 12B"),
            ("devstral-latest", "Devstral"),
        ] {
            assert_eq!(
                short_model_name(name, true).as_deref(),
                Some(short),
                "{name}"
            );
        }
    }

    #[test]
    fn without_a_mark_the_maker_is_a_word() {
        let plain = |name| short_model_name(name, false).unwrap_or_default();
        assert_eq!(plain("DeepSeek-V4.1-Flash-1017"), "DeepSeek V4.1 Flash");
        assert_eq!(plain("claude-sonnet-5-5"), "Claude Sonnet 5.5");
        assert_eq!(plain("gpt-5.6-sol"), "GPT-5.6 Sol");
    }

    #[test]
    fn what_cannot_be_shortened_safely_has_no_short_name() {
        let long = format!("gpt-5-{}", "x".repeat(LONGEST));
        for name in [
            "",
            " ",
            "-",
            "/",
            ": ",
            ".gguf",
            "deepseek-chat",
            "deepseek",
            "deepseek-1017",
            "claude-sonnet",
            "claude-latest",
            "local-model",
            "o4-mini",
            "stepping-stone",
            "commander-2",
            "hermes-4-70b",
            "\u{0434}\u{0438}\u{043f}-4",
            &long,
        ] {
            assert_eq!(short_model_name(name, true), None, "{name}");
        }
    }

    #[test]
    fn models_that_would_be_called_the_same_keep_their_full_names() {
        let list = [
            "Qwen3.5-4B-Q3_K_M.gguf",
            "Qwen3.5-4B-Q8_0.gguf",
            "Qwen3.5-9B-Q4_K_M.gguf",
            "local-model",
        ];
        let shown = list.map(|name| short_model_name_among(name, true, list));
        assert_eq!(shown, [list[0], list[1], "Qwen3.5 9B", "local-model"]);
    }

    #[test]
    fn only_the_providers_own_address_carries_its_mark() {
        let mark = |endpoint| provider_mark(endpoint, ProviderKind::OpenAiCompatible);
        assert_eq!(mark("https://api.deepseek.com/"), Some("deepseek"));
        assert_eq!(
            mark("https://opencode.ai/inference/go/openai/v1/"),
            Some("opencode")
        );
        assert_eq!(mark("https://chatgpt.com/backend-api/"), Some("openai"));
        assert_eq!(mark("http://127.0.0.1:11434/v1/"), Some("ollama"));
        assert_eq!(mark("https://my.openai.azure.com/v1/"), Some("azure"));
        for other in [
            "http://api.deepseek.com/",
            "https://api.deepseek.com.example.org/",
            "https://api.deepseek.com@example.org/",
            "https://example.org/api.deepseek.com",
            "https://api.deepseek.com:8443/",
            "http://127.0.0.1:8000/v1/",
            "local://llama-cpp/",
            "",
        ] {
            assert_eq!(mark(other), None, "{other}");
        }
        assert_eq!(
            provider_mark("http://127.0.0.1:1234/v1/", ProviderKind::LocalLmStudio),
            Some("lmstudio")
        );
    }

    #[test]
    fn the_name_tells_who_made_it() {
        for (name, maker) in [
            ("deepseek-chat", Some(Maker::DeepSeek)),
            (
                "deepseek/deepseek-r1-distill-llama-70b",
                Some(Maker::DeepSeek),
            ),
            ("Claude Sonnet 5.6", Some(Maker::Claude)),
            ("o4-mini", Some(Maker::OpenAi)),
            ("chatgpt-4o-latest", Some(Maker::OpenAi)),
            ("nvidia-nemotron-3-super", Some(Maker::Nemotron)),
            ("Qwen3.5-0.8B-Q8_0.gguf", Some(Maker::Qwen)),
            ("ornith-1", None),
            ("nvidia", None),
            ("local-model", None),
            ("", None),
        ] {
            assert_eq!(model_maker(name), maker, "{name}");
        }
    }
}
