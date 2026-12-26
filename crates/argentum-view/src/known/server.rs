// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A server of the owner that speaks the usual chat interface.

use argentum_domain::{ProviderKind, ProviderProfile};

/// The host of an address, for example `192.168.1.20:8000`.
pub fn host(address: &str) -> Option<&str> {
    let rest = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    (!host.is_empty() && !host.contains(['@', ' '])).then_some(host)
}

/// The profile of a server, under a name that is still free. `None` when the address is
/// not one.
pub fn own_server(
    address: &str,
    model: &str,
    taken: impl Fn(&str) -> bool,
    selected: bool,
) -> Option<ProviderProfile> {
    let label = host(address)?;
    let id = (1..100)
        .map(|number| match number {
            1 => "openai-compatible".to_owned(),
            number => format!("server-{number}"),
        })
        .find(|id| !taken(id))?;
    Some(ProviderProfile {
        id,
        label: label.chars().take(80).collect(),
        kind: ProviderKind::OpenAiCompatible,
        endpoint: address.to_owned(),
        model: model.to_owned(),
        selected,
    })
}

/// How a model's room is divided: all of it, what may go in, the longest answer it can
/// give, the answer that is asked for, and what is kept free because counting is an
/// estimate.
pub fn room(tokens: u64) -> [u64; 5] {
    let answer = (tokens / 4).clamp(256, 128_000);
    let asked = answer.min(16_384);
    let spare = (tokens / 32).clamp(128, 1024);
    [tokens, tokens, answer, asked, spare]
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::context_budget::ModelBudget;

    #[test]
    fn the_room_of_a_model_is_one_the_runtime_takes() {
        let profile = own_server("http://127.0.0.1:8000/v1", "m", |_| false, true).expect("server");
        assert_eq!(profile.label, "127.0.0.1:8000");
        for tokens in [1024, 4096, 8192, 32_768, 131_072, 1_000_000, 100_000_000] {
            let [all, input, answer, asked, spare] = room(tokens);
            let budget = ModelBudget {
                revision: uuid::Uuid::new_v4(),
                profile_id: profile.id.clone(),
                provider_kind: profile.kind,
                endpoint: profile.endpoint.clone(),
                model: profile.model.clone(),
                usable_context_tokens: all,
                input_limit_tokens: Some(input),
                maximum_output_tokens: u32::try_from(answer).expect("answer"),
                requested_output_tokens: u32::try_from(asked).expect("asked"),
                uncertainty_tokens: spare,
            };
            assert_eq!(budget.validate(&profile), Ok(()), "{tokens}");
        }
    }

    #[test]
    fn a_server_gets_a_free_name_and_an_address_with_a_host() {
        let second = own_server(
            "https://a.example/v1",
            "m",
            |id| id == "openai-compatible",
            false,
        );
        assert_eq!(second.expect("server").id, "server-2");
        for wrong in [
            "",
            "ftp://a",
            "http://",
            "https://me:key@a.example/v1",
            "a.example",
        ] {
            assert_eq!(own_server(wrong, "m", |_| false, false), None, "{wrong}");
        }
    }
}
