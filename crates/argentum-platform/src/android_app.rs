// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The app as Android knows it.
//!
//! Calls into Java go through one object of the app, the bridge. It lives as long as the
//! process does, so work goes on while no screen is there.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use jni::objects::{JObject, JString};
use jni::refs::Global;
use jni::{jni_sig, jni_str, Env, JavaVM};

#[derive(Clone)]
pub struct AndroidApp(Arc<Inner>);

struct Inner {
    vm: JavaVM,
    bridge: Global<JObject<'static>>,
    files: PathBuf,
}

impl AndroidApp {
    /// `context` is the `android.content.Context` of the app. The private folder is what
    /// Android itself answers for it.
    pub fn new(
        env: &mut Env<'_>,
        context: &JObject<'_>,
        bridge: &JObject<'_>,
    ) -> jni::errors::Result<Self> {
        let folder = env
            .call_method(
                context,
                jni_str!("getFilesDir"),
                jni_sig!("()Ljava/io/File;"),
                &[],
            )?
            .l()?;
        let path = env
            .call_method(
                &folder,
                jni_str!("getAbsolutePath"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let path = env.cast_local::<JString>(path)?.try_to_string(env)?;
        Ok(Self(Arc::new(Inner {
            vm: env.get_java_vm()?,
            bridge: env.new_global_ref(bridge)?,
            files: path.into(),
        })))
    }

    /// The folder that only this app can read, `Context.getFilesDir()`.
    pub fn files(&self) -> &Path {
        &self.0.files
    }

    /// Calls the bridge from any thread.
    pub fn with_bridge<T, E: From<jni::errors::Error>>(
        &self,
        call: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.0
            .vm
            .attach_current_thread(|env| call(env, self.0.bridge.as_ref()))
    }
}
