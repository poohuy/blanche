/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![allow(non_snake_case)]

mod local_network;

use std::cell::RefCell;
use std::collections::HashMap;
use std::os::raw::{c_char, c_int, c_void};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use android_logger::{self, Config, FilterBuilder};
use euclid::{Point2D, Rect, Scale, Size2D};
use jni::errors::{Error, ThrowRuntimeExAndDefault};
use jni::objects::{Global, JObject, JString, JValue, JValueOwned};
use jni::strings::JNIStr;
use jni::sys::{jboolean, jfloat, jint, jobject};
use jni::{Env, EnvUnowned, JavaVM, jni_sig, jni_str};
use keyboard_types::{Key, NamedKey};
use log::{debug, error, info, warn};
use raw_window_handle::{AndroidNdkWindowHandle, DisplayHandle, RawWindowHandle, WindowHandle};
use servo::{
    self, DevicePixel, EventLoopWaker, InputMethodControl, LoadStatus, SelectElement, WebViewId,
};

use super::app::{App, AppInitOptions};
use super::host_trait::HostTrait;
use crate::prefs::{ArgumentParsingResult, parse_command_line_arguments};
use crate::running_app_state::RunningAppState;

struct AndroidEngine {
    state: Rc<RunningAppState>,
    arguments: Vec<String>,
    log_filter: Option<String>,
}

struct AndroidView {
    app: Rc<App>,
    // Keep the NDK reference alive until the renderer releases or replaces its surface.
    surface: Option<NativeWindow>,
}

impl AndroidView {
    fn register(id: i64, app: Rc<App>) {
        VIEWS.with(|views| views.borrow_mut().insert(id, Self { app, surface: None }));
    }
}

thread_local! {
    #[expect(clippy::missing_const_for_thread_local,
        reason = "Android std uses a lazy TLS key even for this const initializer")]
    static ENGINE: RefCell<Option<AndroidEngine>> = const { RefCell::new(None) };
    static VIEWS: RefCell<HashMap<i64, AndroidView>> = RefCell::default();
}

struct HostCallbacks {
    jvm: JavaVM,
    callbacks: Global<JObject<'static>>,
    view_id: i64,
}

unsafe extern "C" {
    fn ANativeWindow_release(window: *mut c_void);
    fn ANativeWindow_fromSurface(env: *mut jni::sys::JNIEnv, surface: jobject) -> *mut c_void;
}

#[unsafe(no_mangle)]
pub extern "C" fn android_main() {
    // FIXME(mukilan): this android_main is only present to stop
    // the java side 'System.loadLibrary('blanche') call from
    // failing due to undefined reference to android_main introduced
    // by winit's android-activity crate. There is no way to disable
    // this currently.
}

fn view(id: i64) -> Option<Rc<App>> {
    VIEWS.with(|views| views.borrow().get(&id).map(|view| view.app.clone()))
}

fn with_window(id: i64, action: impl FnOnce(&App)) {
    if let Some(app) = view(id) &&
        app.state.window(app.window_id).is_some()
    {
        action(&app);
    }
}

fn initialization_error(env: &mut Env, message: &JNIStr) -> Error {
    env.throw(message).err().unwrap_or(Error::JavaException)
}

/// Register an Android window and start the process engine on its first registration.
#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_init<'local>(
    mut env: EnvUnowned<'local>,
    dispatcher: JObject<'local>,
    view_id: i64,
    context: JObject<'local>,
    args: JString<'local>,
    url: JString<'local>,
    logStr: JString<'local>,
    experimental_mode: jboolean,
    callbacks_obj: JObject<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<_> {
        let mut args: Vec<String> = if args.is_null() {
            Vec::new()
        } else {
            let json = args.try_to_string(env)?;
            serde_json::from_str(&json).map_err(|_| {
                initialization_error(
                    env,
                    jni_str!("Engine options must be a JSON array of strings"),
                )
            })?
        };
        let url = (!url.is_null())
            .then(|| url.try_to_string(env))
            .transpose()?;
        let log_str = (!logStr.is_null())
            .then(|| logStr.try_to_string(env))
            .transpose()?;

        // The engine and all its windows live on one process-long rendering thread.
        static RENDER_THREAD: OnceLock<std::thread::ThreadId> = OnceLock::new();
        let current = std::thread::current().id();
        if RENDER_THREAD.get_or_init(|| current) != &current || view(view_id).is_some() {
            return Err(initialization_error(
                env,
                jni_str!("Invalid Android rendering session"),
            ));
        }
        set_default_config_dir(env, &context)?;
        let jvm = env.get_java_vm()?;
        let host = Rc::new(HostCallbacks {
            jvm: jvm.clone(),
            callbacks: env.new_global_ref(callbacks_obj)?,
            view_id,
        });
        let existing = ENGINE.with(|engine| {
            engine.borrow().as_ref().map(|engine| {
                (
                    engine.state.clone(),
                    engine.arguments == args && engine.log_filter == log_str,
                )
            })
        });
        if let Some((state, matches)) = existing {
            if !matches {
                return Err(initialization_error(
                    env,
                    jni_str!("Changing engine startup options requires a process restart"),
                ));
            }
            let app = App::for_window(state, host, url);
            AndroidView::register(view_id, app);
            return Ok(());
        }
        let arguments = args.clone();
        if experimental_mode {
            args.push("--enable-experimental-web-platform-features".to_owned());
        }

        let ArgumentParsingResult::ChromeProcess(opts, mut preferences, blanche_preferences) =
            parse_command_line_arguments(args.as_slice())
        else {
            return Err(initialization_error(
                env,
                jni_str!("Cannot start a browser window with these engine options"),
            ));
        };

        configure_dns_helper(env, &context)?;

        // Note: Android debug logs are stripped from a release build.
        // debug!() will only show in a debug build. Use info!() if logs
        // should show up in adb logcat with a release build.
        let filters = [
            "servo",
            "blanche",
            "blanche::egl:gl_glue",
            // Show redirected stdout / stderr by default
            "blanche::egl::log",
            // Show JS errors by default.
            "script::dom::bindings::error",
            // Show GL errors by default.
            "servo_canvas::webgl_thread",
            "paint::paint",
            "servo_constellation::constellation",
        ];
        let mut filter_builder = FilterBuilder::new();
        for &module in &filters {
            filter_builder.filter_module(module, log::LevelFilter::Debug);
        }
        if let Some(log_str) = &log_str {
            for module in log_str.split(',') {
                filter_builder.filter_module(module, log::LevelFilter::Debug);
            }
        }

        android_logger::init_once(
            Config::default()
                .with_max_level(log::LevelFilter::Debug)
                .with_filter(filter_builder.build())
                .with_tag("blanche"),
        );

        // In production mode we don't redirect stdout / stderr, so any
        // panic messages would be lost without this hook.
        std::panic::set_hook(Box::new(|info| {
            let current_thread = std::thread::current();
            let thread_name = current_thread.name().unwrap_or("<unnamed>");
            error!("Panic in Rust code (thread: {thread_name}):");
            error!("{info}");
        }));

        info!("init");

        // We only redirect stdout and stderr for non-production builds, since it is
        // only used for debugging purposes. This saves us one thread in production.
        #[cfg(not(servo_production))]
        if let Err(e) = super::log::redirect_stdout_and_stderr() {
            error!("Failed to redirect stdout and stderr to logcat due to: {e:?}");
        }

        let event_loop_waker = Box::new(WakeupCallback {
            jvm: Arc::new(jvm),
            dispatcher: Arc::new(env.new_global_ref(dispatcher)?),
        });
        crate::init_crypto();

        preferences.set_value("viewport_meta_enabled", servo::PrefValue::Bool(true));

        crate::init_tracing(blanche_preferences.tracing_filter.as_deref());

        let app = App::new(AppInitOptions {
            host,
            event_loop_waker,
            initial_url: url,
            opts,
            preferences,
            blanche_preferences,
            #[cfg(feature = "webxr")]
            xr_discovery: None,
        });
        ENGINE.with(|engine| {
            *engine.borrow_mut() = Some(AndroidEngine {
                state: app.state.clone(),
                arguments,
                log_filter: log_str,
            })
        });
        AndroidView::register(view_id, app);
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_addPlatformWindow<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    size: JObject<'local>,
    density: jfloat,
    surface: JObject<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<_> {
        let Some(app) = view(view_id) else {
            return Ok(());
        };
        let viewport_rect = jni_coordinate_to_rust_viewport_rect(env, &size)?;
        let Some(surface) = NativeWindow::from_surface(env, &surface) else {
            return Ok(());
        };
        let hidpi_scale_factor = Scale::new(
            app.blanche_preferences()
                .device_pixel_ratio_override
                .unwrap_or(density),
        );
        let attached = app.add_platform_window(
            DisplayHandle::android(),
            surface.handle(),
            viewport_rect,
            hidpi_scale_factor,
            app.window_id,
        );
        local_network::set_visible(view_id, attached);
        if attached {
            VIEWS.with(|views| {
                if let Some(view) = views.borrow_mut().get_mut(&view_id) {
                    view.surface = Some(surface);
                }
            });
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_setExperimentalMode<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    enable: jboolean,
) {
    debug!("setExperimentalMode {enable}");
    env.with_env(|_| -> jni::errors::Result<_> {
        if let Some(app) = view(view_id) {
            app.state.set_experimental_preferences_enabled(enable);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_resize<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    size: JObject<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<_> {
        let viewport_rect = jni_coordinate_to_rust_viewport_rect(env, &size)?;
        debug!("resize {viewport_rect:#?}");
        with_window(view_id, |s| s.resize(viewport_rect));
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_performUpdates<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        if let Some(state) = ENGINE.with(|engine| engine.borrow().as_ref().map(|e| e.state.clone()))
        {
            state.spin_event_loop(None);
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_loadUri<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    url: JString<'local>,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("loadUri");
        with_window(view_id, |s| s.load_uri(&url.to_string()));
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_reload<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("reload");
        with_window(view_id, |s| s.reload());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_stop<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("stop");
        with_window(view_id, |s| s.stop());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_goBack<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("goBack");
        with_window(view_id, |s| s.go_back());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_goForward<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("goForward");
        with_window(view_id, |s| s.go_forward());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_doFrame<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        with_window(view_id, |s| s.notify_vsync_legacy());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

enum KeyCode {
    Delete,
    ForwardDelete,
    Enter,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
}

impl TryFrom<i32> for KeyCode {
    type Error = ();

    // Values derived from <https://developer.android.com/reference/android/view/KeyEvent>
    fn try_from(keycode: i32) -> Result<KeyCode, ()> {
        Ok(match keycode {
            66 => KeyCode::Enter,
            67 => KeyCode::Delete,
            112 => KeyCode::ForwardDelete,
            21 => KeyCode::ArrowLeft,
            22 => KeyCode::ArrowRight,
            19 => KeyCode::ArrowUp,
            20 => KeyCode::ArrowDown,
            _ => return Err(()),
        })
    }
}

impl From<KeyCode> for Key {
    fn from(keycode: KeyCode) -> Key {
        Key::Named(match keycode {
            KeyCode::Enter => NamedKey::Enter,
            KeyCode::Delete => NamedKey::Backspace,
            KeyCode::ForwardDelete => NamedKey::Delete,
            KeyCode::ArrowLeft => NamedKey::ArrowLeft,
            KeyCode::ArrowRight => NamedKey::ArrowRight,
            KeyCode::ArrowUp => NamedKey::ArrowUp,
            KeyCode::ArrowDown => NamedKey::ArrowDown,
        })
    }
}

fn key_from_unicode_keycode(unicode: u32, keycode: i32) -> Option<Key> {
    char::from_u32(unicode)
        .filter(|c| *c != '\0')
        .map(|c| Key::Character(String::from(c)))
        .or_else(|| KeyCode::try_from(keycode).ok().map(Key::from))
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_keydown<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    keycode: jint,
    unicode: jint,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("keydown {keycode}");
        if let Some(key) = key_from_unicode_keycode(unicode as u32, keycode) {
            with_window(view_id, move |s| s.key_down(key));
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_keyup<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    keycode: jint,
    unicode: jint,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("keyup {keycode}");
        if let Some(key) = key_from_unicode_keycode(unicode as u32, keycode) {
            with_window(view_id, move |s| s.key_up(key));
        }
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_touchDown<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    x: jfloat,
    y: jfloat,
    pointer_id: jint,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("touchDown");
        with_window(view_id, |s| s.touch_down(x, y, pointer_id));
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_touchUp<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    x: jfloat,
    y: jfloat,
    pointer_id: jint,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("touchUp");
        with_window(view_id, |s| s.touch_up(x, y, pointer_id));
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_touchMove<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    x: jfloat,
    y: jfloat,
    pointer_id: jint,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("touchMove");
        with_window(view_id, |s| s.touch_move(x, y, pointer_id));
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_touchCancel<'local>(
    mut env: EnvUnowned<'local>,
    _: JObject<'local>,
    view_id: i64,
    x: jfloat,
    y: jfloat,
    pointer_id: jint,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("touchCancel");
        with_window(view_id, |s| s.touch_cancel(x, y, pointer_id));
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_pausePainting(
    mut env: EnvUnowned,
    _: JObject<'_>,
    view_id: i64,
) {
    env.with_env(|_| -> jni::errors::Result<_> {
        debug!("pausePainting");
        local_network::set_visible(view_id, false);
        with_window(view_id, |s| s.pause_painting());
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "C" fn Java_org_blanche_webview_JNIServo_closeView(
    _: EnvUnowned<'_>,
    _: JObject<'_>,
    view_id: i64,
) {
    local_network::set_visible(view_id, false);
    let view = VIEWS.with(|views| views.borrow_mut().remove(&view_id));
    if let Some(view) = view &&
        let Some(window) = view.app.state.window(view.app.window_id)
    {
        view.app.pause_painting_in_window(&window);
        window.schedule_close();
        view.app.spin_event_loop();
    }
}

#[derive(Clone)]
pub struct WakeupCallback {
    jvm: Arc<JavaVM>,
    dispatcher: Arc<Global<JObject<'static>>>,
}

impl EventLoopWaker for WakeupCallback {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        if self
            .jvm
            .attach_current_thread(|env| -> Result<(), Error> {
                env.call_method(&**self.dispatcher, jni_str!("wakeup"), jni_sig!("()V"), &[])?;
                Ok(())
            })
            .is_err()
        {
            warn!("Failed to wake the Android rendering thread");
        }
    }
}

impl HostTrait for HostCallbacks {
    fn show_local_network_permission(&self, request: servo::PermissionRequest) {
        local_network::show(&self.jvm, &self.callbacks, self.view_id, request);
    }

    fn show_alert(&self, message: String) {
        self.jvm
            .attach_current_thread(|env| -> Result<(), Error> {
                let Ok(string) = new_string_as_jvalue(env, &message) else {
                    return Ok(());
                };
                env.call_method(
                    &self.callbacks,
                    jni_str!("onAlert"),
                    jni_sig!("(Ljava/lang/String;)V"),
                    &[(&string).into()],
                )?;
                Ok(())
            })
            .unwrap_or_else(|_| warn!("Android window callback failed"));
    }

    fn notify_load_status_changed(&self, load_status: LoadStatus) {
        debug!("notify_load_status_changed: {load_status:?}");
        self.jvm
            .attach_current_thread(|env| match load_status {
                LoadStatus::Started => env
                    .call_method(
                        &self.callbacks,
                        jni_str!("onLoadStarted"),
                        jni_sig!("()V"),
                        &[],
                    )
                    .map(|_| ()),
                LoadStatus::HeadParsed => Ok(()),
                LoadStatus::Complete | LoadStatus::Stopped => env
                    .call_method(
                        &self.callbacks,
                        jni_str!("onLoadEnded"),
                        jni_sig!("()V"),
                        &[],
                    )
                    .map(|_| ()),
            })
            .unwrap_or_else(|_| warn!("Android window callback failed"));
    }

    fn on_shutdown_complete(&self) {
        debug!("on_shutdown_complete");
    }

    fn on_title_changed(&self, title: Option<String>) {
        debug!("on_title_changed");
        self.jvm
            .attach_current_thread(|env| -> Result<(), Error> {
                let title = title.unwrap_or_default();
                let Ok(title_string) = new_string_as_jvalue(env, &title) else {
                    return Ok(());
                };
                env.call_method(
                    &self.callbacks,
                    jni_str!("onTitleChanged"),
                    jni_sig!("(Ljava/lang/String;)V"),
                    &[(&title_string).into()],
                )?;
                Ok(())
            })
            .unwrap_or_else(|_| warn!("Android window callback failed"));
    }

    fn on_url_changed(&self, url: String) {
        debug!("on_url_changed");
        self.jvm
            .attach_current_thread(|env| -> Result<(), Error> {
                let Ok(url_string) = new_string_as_jvalue(env, &url) else {
                    return Ok(());
                };

                env.call_method(
                    &self.callbacks,
                    jni_str!("onUrlChanged"),
                    jni_sig!("(Ljava/lang/String;)V"),
                    &[(&url_string).into()],
                )?;
                Ok(())
            })
            .unwrap_or_else(|_| warn!("Android window callback failed"));
    }

    fn on_history_changed(&self, can_go_back: bool, can_go_forward: bool) {
        debug!("on_history_changed");
        self.jvm
            .attach_current_thread(|env| -> Result<(), Error> {
                let can_go_back = JValue::Bool(can_go_back as jboolean);
                let can_go_forward = JValue::Bool(can_go_forward as jboolean);
                env.call_method(
                    &self.callbacks,
                    jni_str!("onHistoryChanged"),
                    jni_sig!("(ZZ)V"),
                    &[can_go_back, can_go_forward],
                )?;
                Ok(())
            })
            .unwrap_or_else(|_| warn!("Android window callback failed"));
    }

    fn on_ime_show(&self, control: InputMethodControl) {
        let password = control.input_method_type() == servo::InputMethodType::Password;
        self.jvm
            .attach_current_thread(|env| -> Result<(), Error> {
                env.call_method(
                    &self.callbacks,
                    jni_str!("onImeShow"),
                    jni_sig!("(Z)V"),
                    &[JValue::Bool(password as jboolean)],
                )?;
                Ok(())
            })
            .unwrap_or_else(|_| warn!("Android window callback failed"));
    }

    fn on_ime_hide(&self) {
        self.jvm
            .attach_current_thread(|env| -> Result<(), Error> {
                env.call_method(&self.callbacks, jni_str!("onImeHide"), jni_sig!("()V"), &[])?;
                Ok(())
            })
            .unwrap_or_else(|_| warn!("Android window callback failed"));
    }

    fn on_show_select_element(&self, _webview_id: WebViewId, _prompt: SelectElement) {}

    fn on_panic(&self, _reason: String, _backtrace: Option<String>) {}
}

unsafe extern "C" {
    pub fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

fn throw(env: &mut Env, err: &JNIStr) {
    if let Err(e) = env.throw(err) {
        warn!(
            "Failed to throw Java exception: `{}`. Exception was: `{}`",
            e, err
        );
    }
}

fn new_string_as_jvalue<'local>(
    env: &mut Env<'local>,
    input_string: &str,
) -> Result<JValueOwned<'local>, &'static str> {
    let jstring = match env.new_string(input_string) {
        Ok(jstring) => jstring,
        Err(_) => {
            throw(env, jni_str!("Couldn't create Java string"));
            return Err("Couldn't create Java string");
        },
    };
    Ok(JValueOwned::from(jstring))
}

fn jni_coordinate_to_rust_viewport_rect<'local>(
    env: &mut Env<'local>,
    size: &JObject<'local>,
) -> Result<Rect<i32, DevicePixel>, Error> {
    let width = env
        .call_method(size, jni_str!("getWidth"), jni_sig!("()I"), &[])?
        .i()?;
    let height = env
        .call_method(size, jni_str!("getHeight"), jni_sig!("()I"), &[])?
        .i()?;

    Ok(Rect::new(Point2D::origin(), Size2D::new(width, height)))
}

fn configure_dns_helper<'local>(
    env: &mut Env<'local>,
    context: &JObject<'local>,
) -> Result<(), Error> {
    let app = env
        .call_method(
            context,
            jni_str!("getApplicationInfo"),
            jni_sig!("()Landroid/content/pm/ApplicationInfo;"),
            &[],
        )?
        .l()?;
    let dir = env
        .get_field(
            &app,
            jni_str!("nativeLibraryDir"),
            jni_sig!("Ljava/lang/String;"),
        )?
        .l()?;
    let dir = JString::cast_local(env, dir)?.try_to_string(env)?;
    match servo::system_resolver::enable_for_android(std::path::Path::new(&dir)) {
        Ok(true) => Ok(()),
        Ok(false) => {
            debug!("Installed DNS worker or Android network-binding API unavailable");
            Ok(())
        },
        Err(_) => Err(initialization_error(
            env,
            jni_str!("Invalid installed DNS worker"),
        )),
    }
}

fn set_default_config_dir<'local>(
    env: &mut Env<'local>,
    context: &JObject<'local>,
) -> Result<(), Error> {
    let files_dir = env
        .call_method(
            context,
            jni_str!("getFilesDir"),
            jni_sig!("()Ljava/io/File;"),
            &[],
        )?
        .l()?;
    let path = env
        .call_method(
            &files_dir,
            jni_str!("getAbsolutePath"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let path = JString::cast_local(env, path)?.try_to_string(env)?;

    let config_dir = PathBuf::from(path).join("servo");
    let application_dir = &crate::prefs::APPLICATION_FILES_DIRECTORY;
    if let Some(current) = application_dir.get() {
        return if current == &config_dir {
            Ok(())
        } else {
            Err(initialization_error(
                env,
                jni_str!("Android profile changed within a process"),
            ))
        };
    }
    if !config_dir.is_absolute() || std::fs::create_dir_all(&config_dir).is_err() {
        return Err(initialization_error(
            env,
            jni_str!("Cannot open the Android profile directory"),
        ));
    }
    application_dir
        .set(config_dir)
        .map_err(|_| initialization_error(env, jni_str!("Android profile already initialized")))?;
    Ok(())
}

struct NativeWindow(NonNull<c_void>);

impl NativeWindow {
    fn from_surface(env: &mut Env<'_>, surface: &JObject<'_>) -> Option<Self> {
        // Android returns one owned reference for each successful call.
        NonNull::new(unsafe { ANativeWindow_fromSurface(env.get_raw(), surface.as_raw()) })
            .map(Self)
    }

    fn handle(&self) -> WindowHandle<'_> {
        let raw = RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(self.0));
        unsafe { WindowHandle::borrow_raw(raw) }
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        unsafe { ANativeWindow_release(self.0.as_ptr()) };
    }
}
