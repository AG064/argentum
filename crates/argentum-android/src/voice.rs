// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Connects voice input and reading aloud to the speech services of the phone.

use std::sync::Arc;

use android_activity::AndroidApp;
use argentum_speech::phone::{self, Device};
use jni::objects::{JObject, JString, JValue};
use jni::refs::Global;

use crate::shared_storage::with_activity;

struct Speech {
    vm: jni::JavaVM,
    /// Held for as long as the process lives, because speech can end after Android
    /// took the activity away.
    activity: Global<JObject<'static>>,
}

impl Device for Speech {
    fn call(&self, what: &str, text: &str) -> Option<String> {
        self.vm
            .attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
                let what = env.new_string(what)?;
                let text = env.new_string(text)?;
                let answer = env
                    .call_method(
                        self.activity.as_ref(),
                        jni::jni_str!("argentumVoice"),
                        jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                        &[JValue::Object(what.as_ref()), JValue::Object(text.as_ref())],
                    )?
                    .l()?;
                if answer.is_null() {
                    return Ok(None);
                }
                let answer = env.cast_local::<JString>(answer)?;
                Ok(Some(answer.try_to_string(env)?))
            })
            .ok()
            .flatten()
    }
}

pub(crate) fn connect(app: &AndroidApp) {
    match with_activity(app, |env, activity| env.new_global_ref(activity)) {
        Some(activity) => phone::connect(Arc::new(Speech {
            vm: unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) },
            activity,
        })),
        None => tracing::warn!("voice could not reach the activity"),
    }
}
