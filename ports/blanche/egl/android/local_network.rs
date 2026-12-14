/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};

use jni::errors::Error;
use jni::objects::{JObject, JValue, JValueOwned};
use jni::sys::jboolean;
use jni::{EnvUnowned, JavaVM, jni_sig, jni_str};
use servo::PermissionRequest;

static NEXT_DIALOG: AtomicI64 = AtomicI64::new(1);

// ServoView dispatches both callbacks and replies on the owning GL thread.
thread_local! {
    static DIALOGS: RefCell<HashMap<i64, HashMap<i64, PermissionRequest>>> = RefCell::default();
}

pub(super) fn set_visible(view: i64, visible: bool) {
    DIALOGS.with(|dialogs| {
        if visible {
            dialogs.borrow_mut().entry(view).or_default();
        } else {
            dialogs.borrow_mut().remove(&view);
        }
    });
}

pub(super) fn show(
    jvm: &JavaVM,
    callback: &JObject<'static>,
    view: i64,
    request: PermissionRequest,
) {
    let Some(message) = request.local_network_message() else {
        return;
    };
    let id = NEXT_DIALOG.fetch_add(1, Ordering::Relaxed);
    let queued = DIALOGS.with(|dialogs| {
        let mut dialogs = dialogs.borrow_mut();
        let Some(pending) = dialogs.get_mut(&view) else {
            return false;
        };
        if pending.len() >= 8 {
            return false;
        }
        pending.insert(id, request);
        true
    });
    if !queued {
        return;
    }
    if jvm
        .attach_current_thread(|env| -> Result<(), Error> {
            let string = JValueOwned::from(env.new_string(&message)?);
            env.call_method(
                callback,
                jni_str!("onLocalNetworkRequest"),
                jni_sig!("(JLjava/lang/String;)V"),
                &[JValue::Long(id), (&string).into()],
            )?;
            Ok(())
        })
        .is_err()
    {
        DIALOGS.with(|dialogs| {
            dialogs
                .borrow_mut()
                .get_mut(&view)
                .and_then(|pending| pending.remove(&id))
        });
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_resolveLocalNetwork(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    view: i64,
    id: i64,
    allowed: jboolean,
) {
    if let Some(request) = DIALOGS.with(|dialogs| {
        dialogs
            .borrow_mut()
            .get_mut(&view)
            .and_then(|pending| pending.remove(&id))
    }) {
        if allowed {
            request.allow();
        } else {
            request.deny();
        }
    }
}
