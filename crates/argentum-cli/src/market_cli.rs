// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The console of `argentum market`.

use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

use argentum_cli::{
    market::{
        commands::{Asked, Desk, Owner, HELP},
        Market,
    },
    CommandHost, HostConfig,
};
use argentum_platform::{default_secret_store, AppPaths, SECRET_SERVICE};
use argentum_security::SecretValue;
use argentum_view::market::Need;

use crate::for_terminal;

struct Console;

impl Owner for Console {
    fn say(&self, text: &str) {
        // It can hold what a server or a page says about itself.
        println!("{}", for_terminal(text));
    }

    fn hint(&self, text: &str) {
        eprintln!("{}", for_terminal(text));
    }

    fn agrees(&self, question: &str) -> Option<bool> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return None;
        }
        if question.is_empty() {
            return Some(true);
        }
        print!("{} Type yes: ", for_terminal(question));
        let mut answer = String::new();
        let read = io::stdout()
            .flush()
            .and_then(|()| io::stdin().read_line(&mut answer));
        Some(read.is_ok() && answer.trim().eq_ignore_ascii_case("yes"))
    }

    fn types(&self, need: &Need) -> Result<SecretValue, String> {
        if need.secret {
            return argentum_cli::tui::prompt_provider_secret(&need.name)
                .map_err(|error| error.to_string());
        }
        print!("{}, such as {}: ", need.name, need.example);
        let mut text = String::new();
        io::stdout()
            .flush()
            .and_then(|()| io::stdin().read_line(&mut text))
            .map_err(|error| error.to_string())?;
        Ok(SecretValue::new(text.trim().to_owned()))
    }
}

pub async fn run(values: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let first = values.first().map(String::as_str);
    if matches!(first, None | Some("help" | "--help" | "-h")) {
        print!("{HELP}");
        return Ok(());
    }
    let asked = Asked::parse(&values)?;
    let folder = match &asked.workspace {
        Some(folder) => folder.clone(),
        None => std::env::current_dir()?,
    };
    let folder: PathBuf = folder.canonicalize()?;
    // No provider key is read and no model is contacted for this.
    let secrets = default_secret_store(SECRET_SERVICE);
    let config = HostConfig::discover_local_only(&folder)?;
    let mut config = config.with_extension_secret_store(secrets.clone());
    if let Some(database) = &asked.database {
        config.database = Some(database.clone());
    }
    let database = config.database.clone();
    let database = database.ok_or("There is no place for the data of this project.")?;
    let data = AppPaths::discover()?.data_dir;
    let mut host = CommandHost::start_composed(config).await?;
    host.disconnect_approval_responder();
    let done = match Market::new(host.local_handle(), &folder, &data, &database) {
        Ok(market) => {
            let local = host.local_handle();
            let mut desk = Desk::new(local, market, Some(&data), secrets, &Console);
            desk.run(&asked).await
        }
        Err(why) => Err(why),
    };
    let closed = host.shutdown().await;
    done?;
    Ok(closed?)
}
