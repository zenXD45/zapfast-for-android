//! ZapFast on Android.
//!
//! Android starts an app through `android_main` in a native library, not a
//! `main`, so this crate only adapts the desktop entry: it tells zapfast where
//! Android keeps the app's files, then runs the same [`zapfast::app::App`]
//! that the desktop shell wraps in a window of its own.

// The ticker only exists on Android; tests exercise its scheduling on the host.
#[cfg(any(target_os = "android", test))]
mod background;

/// The long-lived app, drawn by eframe for as long as the activity lives.
#[cfg(target_os = "android")]
struct Window {
    app: std::sync::Arc<std::sync::Mutex<zapfast::app::App>>,
    /// Android's own handle, kept to ask it where the system bars are.
    display: winit::platform::android::activity::AndroidApp,
    /// The system bars and keyboard in physical pixels, as last measured.
    insets: Option<(i32, i32, i32, i32)>,
    /// Whether the window shrank in the last frame, so the keyboard's own
    /// animation pins to the newest message once, not on every frame.
    shrinking: bool,
    /// The chat on screen last frame, to put the keyboard away when it changes.
    shown_chat: Option<String>,
    /// The window's height in the last frame, to notice the keyboard opening.
    last_height: Option<f32>,
    /// Whether the soft keyboard was last requested open against `ShortcutProxyView`.
    keyboard_open: bool,
}

/// The system bars, in physical pixels, from the activity's window insets.
///
/// Android 15 draws every app edge to edge, and the native content rectangle
/// is then the whole window, so the bars have to be asked for directly.
#[cfg(target_os = "android")]
fn system_bar_insets(
    display: &winit::platform::android::activity::AndroidApp,
) -> Option<(i32, i32, i32, i32)> {
    use jni::objects::{JObject, JValue};

    fn read(env: &mut jni::JNIEnv, insets: &JObject, name: &str) -> Option<i32> {
        env.call_method(insets, name, "()I", &[]).ok()?.i().ok()
    }

    // SAFETY: both pointers come from the live handle given to android_main.
    let vm = unsafe { jni::JavaVM::from_raw(display.vm_as_ptr().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(display.activity_as_ptr().cast()) };
    let window = env
        .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])
        .ok()?
        .l()
        .ok()?;
    let decor = env
        .call_method(&window, "getDecorView", "()Landroid/view/View;", &[])
        .ok()?
        .l()
        .ok()?;
    let insets = env
        .call_method(
            &decor,
            "getRootWindowInsets",
            "()Landroid/view/WindowInsets;",
            &[],
        )
        .ok()?
        .l()
        .ok()?;
    if insets.is_null() {
        return None;
    }
    // API 30 has one call for every kind of inset, the keyboard among them:
    // with Android 15's edge-to-edge the window is no longer resized for it.
    // The mask is the system bars (7), the IME (8) and the display cutout
    // (128). Older releases report only the system window, and they do resize.
    let typed = env
        .call_method(
            &insets,
            "getInsets",
            "(I)Landroid/graphics/Insets;",
            &[JValue::Int(143)],
        )
        .ok()
        .and_then(|value| value.l().ok());
    if let Some(typed) = typed.filter(|typed| !typed.is_null()) {
        return Some((
            env.get_field(&typed, "left", "I").ok()?.i().ok()?,
            env.get_field(&typed, "top", "I").ok()?.i().ok()?,
            env.get_field(&typed, "right", "I").ok()?.i().ok()?,
            env.get_field(&typed, "bottom", "I").ok()?.i().ok()?,
        ));
    }
    Some((
        read(&mut env, &insets, "getSystemWindowInsetLeft")?,
        read(&mut env, &insets, "getSystemWindowInsetTop")?,
        read(&mut env, &insets, "getSystemWindowInsetRight")?,
        read(&mut env, &insets, "getSystemWindowInsetBottom")?,
    ))
}

/// Whether two inset sets are the same to within a few pixels, so the
/// layout is not moved for noise.
#[cfg(target_os = "android")]
fn near(one: (i32, i32, i32, i32), other: (i32, i32, i32, i32)) -> bool {
    (one.0 - other.0).abs() < 8
        && (one.1 - other.1).abs() < 8
        && (one.2 - other.2).abs() < 8
        && (one.3 - other.3).abs() < 8
}

/// The system bars as padding in points. Negative edges are treated as none.
#[cfg(any(target_os = "android", test))]
fn safe_area(edges: (i32, i32, i32, i32), pixels_per_point: f32) -> egui::SafeAreaInsets {
    if pixels_per_point <= 0.0 {
        return egui::SafeAreaInsets::default();
    }
    let (left, top, right, bottom) = edges;
    egui::SafeAreaInsets(egui::epaint::MarginF32 {
        left: left.max(0) as f32 / pixels_per_point,
        top: top.max(0) as f32 / pixels_per_point,
        right: right.max(0) as f32 / pixels_per_point,
        bottom: bottom.max(0) as f32 / pixels_per_point,
    })
}

/// Maps a shortcut or editing key queued by `MainActivity` into the
/// corresponding `egui::Event`s. winit's Android backend never emits
/// `ModifiersChanged`, and routing Backspace/Delete through the same path
/// ensures soft-keyboard deletion clears an active selection (e.g. after
/// Ctrl+A) rather than collapsing or deleting a single character.
#[cfg(any(target_os = "android", test))]
fn ctrl_shortcut_events(key: char, clipboard: impl FnOnce() -> Option<String>) -> Vec<egui::Event> {
    let cmd = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let tap = |key: egui::Key, modifiers: egui::Modifiers| {
        vec![
            egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            },
            egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: false,
                repeat: false,
                modifiers,
            },
        ]
    };
    match key {
        'a' => tap(egui::Key::A, cmd),
        'c' => vec![egui::Event::Copy],
        'x' => vec![egui::Event::Cut],
        'v' => clipboard().map(egui::Event::Paste).into_iter().collect(),
        'z' => tap(egui::Key::Z, cmd),
        'y' => tap(egui::Key::Z, egui::Modifiers { shift: true, ..cmd }),
        '\u{08}' => tap(egui::Key::Backspace, egui::Modifiers::NONE),
        '\u{7f}' => tap(egui::Key::Delete, egui::Modifiers::NONE),
        _ => Vec::new(),
    }
}

#[cfg(target_os = "android")]
impl eframe::App for Window {
    /// egui-winit reports the safe area on iOS only; on Android the app pads
    /// itself out from under the status bar and the navigation bar.
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let Some(screen) = input.screen_rect else {
            return;
        };
        // The bars move with the keyboard, which no longer resizes the
        // window, so they are asked for every frame; it is a cheap call.
        // A few pixels of drift while the keyboard animates would otherwise
        // shift the whole interface on every frame, which reads as shaking.
        let _ = screen;
        if let Some(measured) = system_bar_insets(&self.display) {
            self.insets = Some(match self.insets {
                Some(last) if near(last, measured) => last,
                _ => measured,
            });
        }
        input.safe_area_insets = Some(safe_area(
            self.insets.unwrap_or((0, 0, 0, 0)),
            ctx.pixels_per_point(),
        ));
        for key in zapfast::android::take_ctrl_shortcuts() {
            input
                .events
                .extend(ctrl_shortcut_events(key, zapfast::android::clipboard_text));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let app = self.app.lock().unwrap_or_else(|p| p.into_inner());
        zapfast::backdrop::clear_color(app.palette.window).to_normalized_gamma_f32()
    }

    /// No egui state outlives the process: the settings carry the zoom.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // The keyboard shrinks the window. A reader at the newest message
        // stays there, as on WhatsApp, instead of leaving it under the keys.
        let height = ctx.content_rect().height();
        let shrinking = self.last_height.is_some_and(|last| height + 1.0 < last);
        let mut app = self.app.lock().unwrap_or_else(|p| p.into_inner());
        background::set_wanted(background::wanted(&app));
        background::resumed(&mut app, ctx);
        if shrinking && !self.shrinking && app.at_bottom {
            app.scroll_to_bottom = true;
        }
        self.shrinking = shrinking;
        self.last_height = Some(height);
        for target in zapfast::android::take_notification_opens() {
            app.queue_notification_open(target);
        }
        app.background_frame(ctx);
        app.window_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // egui's root Ui covers the whole window, system bars included, so the
        // app is drawn in the part between them itself.
        let insets = safe_area(
            self.insets.unwrap_or((0, 0, 0, 0)),
            ui.ctx().pixels_per_point(),
        );
        let mut rect = ui.max_rect();
        rect.min.x += insets.0.left;
        rect.min.y += insets.0.top;
        rect.max.x -= insets.0.right;
        rect.max.y -= insets.0.bottom;
        let mut root = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let mut app = self.app.lock().unwrap_or_else(|p| p.into_inner());
        app.frame_ui(&mut root);
        // egui-winit on Android does not forward Copy/Cut output to Android's
        // ClipboardManager, so mirror CopyText commands there directly.
        let copied: Vec<String> = ui.ctx().output(|out| {
            out.commands
                .iter()
                .filter_map(|cmd| match cmd {
                    egui::OutputCommand::CopyText(text) => Some(text.clone()),
                    _ => None,
                })
                .collect()
        });
        if let Some(last) = copied.last() {
            let _ = zapfast::android::copy_text(last);
        }
        // A phone opens a chat with the keyboard down; it comes back when the
        // field is tapped. Dropping focus hides it, and nothing else did.
        let chat = app.open_chat.clone();
        if chat != self.shown_chat {
            self.shown_chat = chat;
            ui.ctx().memory_mut(|memory| {
                memory.surrender_focus(egui::Id::unique("composer-text"));
            });
        }
        // Drive the soft keyboard explicitly against ShortcutProxyView so both
        // opening the keyboard and intercepting FUTO Ctrl shortcuts work.
        let wants_keyboard = ui.ctx().output(|out| out.ime.is_some());
        if wants_keyboard != self.keyboard_open {
            self.keyboard_open = wants_keyboard;
            zapfast::android::set_keyboard_open(wants_keyboard);
        }
        // A window is here, so anything the backend waited to hand over can go.
        let startups: Vec<_> = app
            .accounts
            .iter_mut()
            .filter_map(|account| account.backend.take_startup())
            .collect();
        for startup in startups {
            let _ = startup.send(());
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.app
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .save_state();
    }
}

/// Says how the keyboard may cover or resize the window.
#[cfg(target_os = "android")]
fn setup_window(display: &winit::platform::android::activity::AndroidApp) {
    use jni::objects::{JObject, JValue};

    // SAFETY: both pointers come from the live handle given to android_main.
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(display.vm_as_ptr().cast()) }) else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    let activity = unsafe { JObject::from_raw(display.activity_as_ptr().cast()) };
    let window = env
        .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])
        .ok()
        .and_then(|value| value.l().ok());
    let Some(window) = window else {
        return;
    };
    // SOFT_INPUT_ADJUST_RESIZE
    if let Err(error) = env.call_method(&window, "setSoftInputMode", "(I)V", &[JValue::Int(0x10)]) {
        log::warn!("could not make the window resize under the keyboard: {error}");
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(handle: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );
    // Every database, cache and setting lives in the app's private folder.
    let Some(data) = handle.internal_data_path() else {
        log::error!("Android gave no data folder");
        return;
    };
    zapfast::android::set_data_dir(data);
    zapfast::android::set_app(handle.vm_as_ptr(), handle.activity_as_ptr());
    // The window must shrink under the keyboard, or the composer sits behind
    // it. cargo-apk sets no soft-input mode, and Android defaults to panning,
    // which never happens for a view the app does not own.
    setup_window(&handle);
    let dirs = zapfast::paths::AppDirs::discover();
    if let Err(error) = dirs.ensure() {
        log::error!("could not create ZapFast's folders: {error}");
        return;
    }
    // The archive key comes from Android Keystore, which needs the app context
    // that android-activity has just set up.
    let settings = zapfast::settings::Settings::load(&dirs.settings_file());
    let waker = zapfast::backend::Waker::default();
    let background_waker = waker.clone();
    let mut app = match zapfast::app::App::new(
        &waker,
        dirs,
        settings,
        zapfast::app::AppOptions { tray: false },
    ) {
        Ok(app) => app,
        Err(error) => {
            log::error!("could not start ZapFast: {error}");
            return;
        }
    };
    let options = eframe::NativeOptions {
        android_app: Some(handle.clone()),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let wake_ctrl = handle.create_waker();
    zapfast::android::set_ctrl_waker(move || wake_ctrl.wake());
    let result = eframe::run_native(
        "ZapFast",
        options,
        Box::new(move |cc| {
            app.attach(&cc.egui_ctx);
            let app = std::sync::Arc::new(std::sync::Mutex::new(app));
            background::install(std::sync::Arc::clone(&app), background_waker);
            Ok(Box::new(Window {
                app,
                display: handle,
                insets: None,
                shrinking: false,
                shown_chat: None,
                last_height: None,
                keyboard_open: false,
            }))
        }),
    );
    if let Err(error) = result {
        log::error!("the window stopped: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::{ctrl_shortcut_events, safe_area};

    #[test]
    fn ctrl_shortcuts_map_to_egui_editing_events() {
        let none = || None;
        let a = ctrl_shortcut_events('a', none);
        assert!(matches!(
            a.as_slice(),
            [
                egui::Event::Key {
                    key: egui::Key::A,
                    pressed: true,
                    modifiers,
                    ..
                },
                egui::Event::Key {
                    key: egui::Key::A,
                    pressed: false,
                    ..
                }
            ] if modifiers.ctrl && modifiers.command
        ));
        assert!(matches!(
            ctrl_shortcut_events('c', none).as_slice(),
            [egui::Event::Copy]
        ));
        assert!(matches!(
            ctrl_shortcut_events('x', none).as_slice(),
            [egui::Event::Cut]
        ));
        assert!(matches!(
            ctrl_shortcut_events('v', || Some("hello".into())).as_slice(),
            [egui::Event::Paste(text)] if text == "hello"
        ));
        assert!(ctrl_shortcut_events('v', none).is_empty());
        assert!(matches!(
            ctrl_shortcut_events('z', none).as_slice(),
            [
                egui::Event::Key {
                    key: egui::Key::Z,
                    pressed: true,
                    modifiers,
                    ..
                },
                egui::Event::Key {
                    key: egui::Key::Z,
                    pressed: false,
                    ..
                }
            ] if modifiers.ctrl && modifiers.command && !modifiers.shift
        ));
        assert!(matches!(
            ctrl_shortcut_events('y', none).as_slice(),
            [
                egui::Event::Key {
                    key: egui::Key::Z,
                    pressed: true,
                    modifiers,
                    ..
                },
                egui::Event::Key {
                    key: egui::Key::Z,
                    pressed: false,
                    ..
                }
            ] if modifiers.ctrl && modifiers.command && modifiers.shift
        ));
        assert!(matches!(
            ctrl_shortcut_events('\u{08}', none).as_slice(),
            [
                egui::Event::Key {
                    key: egui::Key::Backspace,
                    pressed: true,
                    ..
                },
                egui::Event::Key {
                    key: egui::Key::Backspace,
                    pressed: false,
                    ..
                }
            ]
        ));
        assert!(matches!(
            ctrl_shortcut_events('\u{7f}', none).as_slice(),
            [
                egui::Event::Key {
                    key: egui::Key::Delete,
                    pressed: true,
                    ..
                },
                egui::Event::Key {
                    key: egui::Key::Delete,
                    pressed: false,
                    ..
                }
            ]
        ));
        assert!(ctrl_shortcut_events('q', none).is_empty());
    }

    #[test]
    fn select_all_then_backspace_deletes_entire_draft() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("select-all-backspace-test");
        let mut draft = "hello world".to_owned();
        let mut run = |events: Vec<egui::Event>, request_focus: bool| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let response = ui.add(egui::TextEdit::multiline(&mut draft).id(id));
                if request_focus {
                    response.request_focus();
                }
            });
            out.textures_delta.clear();
        };
        run(vec![], true);
        run(ctrl_shortcut_events('a', || None), false);
        run(ctrl_shortcut_events('\u{08}', || None), false);
        assert_eq!(draft, "");
    }

    #[test]
    fn the_status_and_navigation_bars_are_padding_in_points() {
        // A 1080x2412 phone at density 3.
        let insets = safe_area((0, 123, 0, 90), 3.0);
        assert_eq!(insets.0.left, 0.0);
        assert_eq!(insets.0.top, 41.0);
        assert_eq!(insets.0.right, 0.0);
        assert_eq!(insets.0.bottom, 30.0);
    }

    #[test]
    fn missing_or_negative_bars_pad_nothing() {
        assert_eq!(
            safe_area((0, 0, 0, 0), 3.0),
            egui::SafeAreaInsets::default()
        );
        assert_eq!(
            safe_area((0, -1, 0, -2), 3.0),
            egui::SafeAreaInsets::default()
        );
    }
}
