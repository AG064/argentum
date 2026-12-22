// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Connects phone use to its accessibility service, and Settings > Workspace to
//! the page in Android settings where the owner turns that service on.

use std::sync::Arc;

use android_activity::AndroidApp;
use argentum_extensions::phone::{self, Device};
use argentum_ui::{App, UiHandle};
use jni::objects::{JObject, JString, JValue};
use jni::refs::Global;
use slint::ComponentHandle;

use crate::shared_storage::with_activity;

struct Service {
    vm: jni::JavaVM,
    /// Held for as long as the process lives, because a run can ask after Android
    /// took the activity away.
    activity: Global<JObject<'static>>,
}

impl Device for Service {
    fn call(&self, request: &str) -> Option<String> {
        self.vm
            .attach_current_thread(|env| -> jni::errors::Result<Option<String>> {
                let request = env.new_string(request)?;
                let answer = env
                    .call_method(
                        self.activity.as_ref(),
                        jni::jni_str!("argentumPhoneCall"),
                        jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                        &[JValue::Object(request.as_ref())],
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

pub(crate) fn connect(ui: &UiHandle, app: AndroidApp) {
    match with_activity(&app, |env, activity| env.new_global_ref(activity)) {
        Some(activity) => phone::connect(Arc::new(Service {
            vm: unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) },
            activity,
        })),
        None => tracing::warn!("phone use could not reach the activity"),
    }
    let window = ui.window();
    let state = window.global::<App>();
    state.set_phone_use_supported(true);
    state.set_phone_use_on(is_on(&app));
    let weak = ui.weak_window();
    let status_app = app.clone();
    state.on_refresh_phone_use(move || {
        if let Some(window) = weak.upgrade() {
            let state = window.global::<App>();
            let on = is_on(&status_app);
            if state.get_phone_use_on() != on {
                state.set_phone_use_on(on);
            }
        }
    });
    state.on_open_phone_use_settings(move || {
        let opened = with_activity(&app, |env, activity| {
            env.call_method(
                activity,
                jni::jni_str!("argentumOpenPhoneUseSettings"),
                jni::jni_sig!("()Z"),
                &[],
            )?
            .z()
        });
        if opened != Some(true) {
            tracing::warn!("could not open the accessibility settings");
        }
    });
}

fn is_on(app: &AndroidApp) -> bool {
    with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("argentumPhoneUseOn"),
            jni::jni_sig!("()Z"),
            &[],
        )?
        .z()
    })
    .unwrap_or(false)
}

/// The owner pressed Stop on the screen.
///
/// # Safety
///
/// Only the JVM may call this, on a thread attached to it. The pointers are not
/// read here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_argentum_bridge_ArgentumPhoneUse_nativeOnStop(
    _env: *mut jni::sys::JNIEnv,
    _class: jni::sys::jclass,
) {
    phone::stop_by_owner();
}
