// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What only the app in Kotlin can do: its screen, its speech, other apps and the folders
//! of the phone.

use std::path::PathBuf;

use argentum_platform::AndroidApp;
use jni::objects::{JObject, JString, JValue};
use jni::{jni_sig, jni_str, Env};

#[cfg(not(feature = "sample"))]
use crate::folders::Access;

/// The app from any thread.
#[derive(Clone)]
pub(crate) struct Bridge(pub AndroidApp);

fn text(env: &mut Env<'_>, answer: JObject<'_>) -> jni::errors::Result<Option<String>> {
    if answer.is_null() {
        return Ok(None);
    }
    let answer = env.cast_local::<JString>(answer)?;
    Ok(Some(answer.try_to_string(env)?))
}

impl Bridge {
    fn call<T>(
        &self,
        call: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> jni::errors::Result<T>,
    ) -> Option<T> {
        match self.0.with_bridge(call) {
            Ok(answer) => Some(answer),
            Err(error) => {
                eprintln!("The app did not answer: {error}");
                None
            }
        }
    }

    pub fn show(&self, part: &str, json: &str) {
        self.call(|env, bridge| {
            let part = env.new_string(part)?;
            let json = env.new_string(json)?;
            env.call_method(
                bridge,
                jni_str!("show"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                &[JValue::Object(part.as_ref()), JValue::Object(json.as_ref())],
            )?
            .v()
        });
    }

    #[cfg(not(feature = "sample"))]
    pub fn open(&self, address: &str) -> bool {
        self.call(|env, bridge| {
            let address = env.new_string(address)?;
            env.call_method(
                bridge,
                jni_str!("open"),
                jni_sig!("(Ljava/lang/String;)Z"),
                &[JValue::Object(address.as_ref())],
            )?
            .z()
        })
        .unwrap_or(false)
    }

    #[cfg(not(feature = "sample"))]
    pub fn access(&self) -> Access {
        let code = self.call(|env, bridge| {
            env.call_method(bridge, jni_str!("filesAccess"), jni_sig!("()I"), &[])?
                .i()
        });
        Access::from_code(code.unwrap_or_default())
    }

    /// The storage that all apps share, such as `/storage/emulated/0`.
    pub fn storage(&self) -> Option<PathBuf> {
        self.call(|env, bridge| {
            let root = env
                .call_method(
                    bridge,
                    jni_str!("storage"),
                    jni_sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            text(env, root)
        })
        .flatten()
        .filter(|root| root.starts_with('/'))
        .map(PathBuf::from)
    }
}

impl argentum_speech::phone::Device for Bridge {
    fn call(&self, what: &str, said: &str) -> Option<String> {
        self.call(|env, bridge| {
            let what = env.new_string(what)?;
            let said = env.new_string(said)?;
            let answer = env
                .call_method(
                    bridge,
                    jni_str!("voice"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                    &[JValue::Object(what.as_ref()), JValue::Object(said.as_ref())],
                )?
                .l()?;
            text(env, answer)
        })
        .flatten()
    }
}

impl argentum_extensions::phone::Device for Bridge {
    fn call(&self, request: &str) -> Option<String> {
        self.call(|env, bridge| {
            let request = env.new_string(request)?;
            let answer = env
                .call_method(
                    bridge,
                    jni_str!("control"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                    &[JValue::Object(request.as_ref())],
                )?
                .l()?;
            text(env, answer)
        })
        .flatten()
    }
}
