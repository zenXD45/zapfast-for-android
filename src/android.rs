//! What the Android build needs from the platform itself.
//!
//! The entry runs inside an activity rather than a desktop session, so the
//! folders come from Android. The entry hands that folder over before anything
//! opens a database or reads settings.

use std::path::PathBuf;
use std::sync::OnceLock;

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Remembers where Android keeps this app's private files, once, at startup.
pub fn set_data_dir(path: PathBuf) {
    let _ = DATA_DIR.set(path);
}

/// That folder, once the entry has given it.
pub fn data_dir() -> Option<PathBuf> {
    DATA_DIR.get().cloned()
}

/// Event emitted by the native Android `EditText` overlay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeInputEvent {
    Text {
        id: String,
        rev: u32,
        text: String,
    },
    Height {
        id: String,
        rev: u32,
        height_px: i32,
    },
    Submit {
        id: String,
        rev: u32,
    },
    Blur {
        id: String,
        rev: u32,
    },
}

/// Parameters for showing or repositioning the native Android `EditText` overlay.
#[derive(Clone, Debug)]
pub struct NativeInputSpec<'a> {
    pub id: &'a str,
    pub rev: u32,
    pub rect_px: [f32; 4],
    pub text: &'a str,
    pub hint: &'a str,
    pub multiline: bool,
    pub enter_sends: bool,
    pub text_argb: i32,
    pub hint_argb: i32,
    pub text_size_px: f32,
    pub request_focus: bool,
}

/// The system pickers and native text overlay. The desktop build has rfd and
/// egui TextEdit; Android answers through its activity.
#[cfg(target_os = "android")]
mod activity {
    use std::os::raw::c_void;
    use std::path::PathBuf;
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    use std::time::Duration;

    use super::{NativeInputEvent, NativeInputSpec};

    /// Where the activity lives, given by the entry: the VM and the Activity.
    static APP: OnceLock<(usize, usize)> = OnceLock::new();

    /// The files the Java side has copied, once a picker answers.
    static PICKED: Mutex<Option<Vec<PathBuf>>> = Mutex::new(None);
    static PICKED_READY: Condvar = Condvar::new();
    /// Events queued by the native Android EditText overlay.
    static NATIVE_INPUT_EVENTS: Mutex<Vec<NativeInputEvent>> = Mutex::new(Vec::new());
    /// Live Android soft-keyboard bottom inset in physical pixels.
    static IME_BOTTOM_PX: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
    static BACK_REQUESTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    static LAST_CAN_GO_BACK: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    /// Wakes the native event loop when native EditText events arrive from Java.
    static CTRL_WAKER: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

    /// Live native notifications, keyed by the id in their PendingIntent.
    struct Delivery {
        target: crate::notify::NotificationTarget,
        opened: Arc<Mutex<Vec<crate::notify::Click>>>,
        wake: Box<dyn Fn() + Send>,
        clicked: tokio::sync::mpsc::UnboundedSender<()>,
    }

    static DELIVERIES: OnceLock<Mutex<std::collections::HashMap<i32, Delivery>>> = OnceLock::new();
    static NEXT_NOTIFICATION: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);
    /// A cold process has no delivery map yet; its first frame drains this.
    static PENDING_NOTIFICATION_OPENS: Mutex<Vec<crate::notify::NotificationTarget>> =
        Mutex::new(Vec::new());

    fn deliveries() -> &'static Mutex<std::collections::HashMap<i32, Delivery>> {
        DELIVERIES.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
    }

    /// The request code the document picker answers with, as Java knows it.
    const PICK_CODE: jni::sys::jint = 4381;

    /// Remembers the activity, so either picker opens from any thread.
    pub fn set_app(vm: *mut c_void, activity: *mut c_void) {
        let _ = APP.set((vm as usize, activity as usize));
    }

    /// Drops a Java exception a failed JNI call left pending. The next call
    /// on the thread would abort the process otherwise.
    fn clear_pending(env: &mut jni::JNIEnv) {
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
    }

    /// Tells Java that an in-app flow is in front, so pausing for it does not
    /// start the background service. Attaches on its own: the pickers run on
    /// worker threads.
    fn set_busy(vm: usize, busy: bool) {
        use jni::objects::JObject;

        let Some((_, activity)) = APP.get().copied() else {
            return;
        };
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) })
        else {
            return;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return;
        };
        // The activity's own class, not FindClass by name: a thread that is
        // not a Java thread cannot see the app's classes, and the failed
        // lookup would abort the process.
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        if let Err(error) = env.call_method(
            &activity,
            "setBusy",
            "(Z)V",
            &[jni::objects::JValue::Bool(busy.into())],
        ) {
            clear_pending(&mut env);
            log::debug!("could not tell the activity an in-app flow is in front: {error}");
        }
    }

    /// Opens Android's document picker and waits for what was picked.
    ///
    /// The chosen documents are copied into the app's cache by the Java side,
    /// so every caller that expects a file path from a dialog keeps working.
    /// It waits on a worker thread: the answer arrives on the main thread,
    /// which the caller must never be holding.
    pub fn pick_documents(mime: &str, multiple: bool) -> Vec<PathBuf> {
        let Some((vm, activity)) = APP.get().copied() else {
            return Vec::new();
        };
        *PICKED.lock().unwrap_or_else(|poison| poison.into_inner()) = None;
        set_busy(vm, true);
        let path = match launch_picker(vm, activity, mime, multiple) {
            Ok(()) => wait(),
            Err(error) => {
                log::error!("could not open the document picker: {error}");
                Vec::new()
            }
        };
        set_busy(vm, false);
        path
    }

    /// Opens Android's Photo Picker and waits for the selected media.
    pub fn pick_media() -> Vec<PathBuf> {
        let Some((vm, activity)) = APP.get().copied() else {
            return Vec::new();
        };
        *PICKED.lock().unwrap_or_else(|poison| poison.into_inner()) = None;
        set_busy(vm, true);
        let result = (|| -> Result<(), String> {
            use jni::objects::JObject;
            let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }
                .map_err(|error| error.to_string())?;
            let mut env = vm
                .attach_current_thread()
                .map_err(|error| error.to_string())?;
            // SAFETY: the pointer came from the live activity given to the entry.
            let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
            env.call_method(&activity, "pickMedia", "()V", &[])
                .map_err(|error| error.to_string())?;
            Ok(())
        })();
        let picked = match result {
            Ok(()) => wait(),
            Err(error) => {
                log::error!("could not open the photo picker: {error}");
                Vec::new()
            }
        };
        set_busy(vm, false);
        picked
    }

    /// Opens the system camera and waits for the photo it took.
    pub fn take_photo() -> Option<PathBuf> {
        let (vm, activity) = APP.get().copied()?;
        *PICKED.lock().unwrap_or_else(|poison| poison.into_inner()) = None;
        set_busy(vm, true);
        let result = (|| -> Result<(), String> {
            use jni::objects::JObject;
            let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }
                .map_err(|error| error.to_string())?;
            let mut env = vm
                .attach_current_thread()
                .map_err(|error| error.to_string())?;
            // SAFETY: the pointer came from the live activity given to the entry.
            let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
            env.call_method(&activity, "takePhoto", "()V", &[])
                .map_err(|error| error.to_string())?;
            Ok(())
        })();
        let taken = match result {
            Ok(()) => wait().into_iter().next(),
            Err(error) => {
                log::error!("could not open the camera: {error}");
                None
            }
        };
        set_busy(vm, false);
        taken
    }

    /// Requests `RECORD_AUDIO` lazily when recording or calling (never on launch).
    /// Returns `true` if already granted, `false` if the prompt was shown.
    pub fn ensure_record_audio() -> bool {
        use jni::objects::JObject;

        let Some((vm, activity)) = APP.get().copied() else {
            return true;
        };
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) })
        else {
            return true;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return true;
        };
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        match env.call_method(&activity, "requestRecordAudio", "()Z", &[]) {
            Ok(value) => value.z().unwrap_or(true),
            Err(error) => {
                clear_pending(&mut env);
                log::debug!("could not check microphone permission: {error}");
                true
            }
        }
    }

    /// Stops the foreground service Android runs for background delivery.
    pub fn stop_link_service() {
        let result = (|| -> Result<(), String> {
            use jni::objects::JObject;
            let (vm, activity) = APP.get().copied().ok_or("the activity is not running")?;
            let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }
                .map_err(|error| error.to_string())?;
            let mut env = vm
                .attach_current_thread()
                .map_err(|error| error.to_string())?;
            // SAFETY: the pointer came from the live activity given to the entry.
            let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
            if let Err(error) = env.call_method(&activity, "stopLinkService", "()V", &[]) {
                clear_pending(&mut env);
                return Err(error.to_string());
            }
            Ok(())
        })();
        if let Err(error) = result {
            log::debug!("could not stop the background service: {error}");
        }
    }

    /// Opens a downloaded file in the app that handles its type.
    pub fn open_file(path: &std::path::Path) -> Result<(), String> {
        use jni::objects::{JObject, JValue};

        let (vm, activity) = APP.get().copied().ok_or("the activity is not running")?;
        let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }
            .map_err(|error| error.to_string())?;
        // The caller may be the window's own thread, which never detaches.
        let mut env = vm
            .attach_current_thread_permanently()
            .map_err(|error| error.to_string())?;
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        let path = env
            .new_string(path.to_string_lossy())
            .map_err(|error| error.to_string())?;
        env.call_method(
            &activity,
            "openFile",
            "(Ljava/lang/String;)V",
            &[JValue::Object(path.as_ref())],
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Puts text on the system clipboard.
    pub fn copy_text(text: &str) -> Result<(), String> {
        use jni::objects::{JObject, JValue};

        let (vm, activity) = APP.get().copied().ok_or("the activity is not running")?;
        let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }
            .map_err(|error| error.to_string())?;
        // The caller may be the window's own thread, which never detaches.
        let mut env = vm
            .attach_current_thread_permanently()
            .map_err(|error| error.to_string())?;
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        let value = env.new_string(text).map_err(|error| error.to_string())?;
        env.call_method(
            &activity,
            "copyText",
            "(Ljava/lang/String;)V",
            &[JValue::Object(value.as_ref())],
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Reads the system clipboard's text, if it holds any.
    pub fn clipboard_text() -> Option<String> {
        use jni::objects::JObject;

        let (vm, activity) = APP.get().copied()?;
        let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }.ok()?;
        let mut env = vm.attach_current_thread().ok()?;
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        let value = env
            .call_method(&activity, "clipboardText", "()Ljava/lang/String;", &[])
            .ok()?
            .l()
            .ok()?;
        if value.is_null() {
            return None;
        }
        let string = jni::objects::JString::from(value);
        let text = env.get_string(&string).ok()?;
        Some(std::borrow::Cow::from(&*text).into_owned())
    }

    /// Registers a callback that wakes the window loop when native input events arrive.
    pub fn set_ctrl_waker(wake: impl Fn() + Send + Sync + 'static) {
        let _ = CTRL_WAKER.set(Box::new(wake));
    }

    /// Shows or repositions the real native Android `EditText` overlay.
    pub fn show_native_input(spec: NativeInputSpec<'_>) {
        use jni::objects::{JObject, JValue};

        let Some((vm, activity)) = APP.get().copied() else {
            return;
        };
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) })
        else {
            return;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return;
        };
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        let (Ok(id), Ok(text), Ok(hint)) = (
            env.new_string(spec.id),
            env.new_string(spec.text),
            env.new_string(spec.hint),
        ) else {
            return;
        };
        if let Err(error) = env.call_method(
            &activity,
            "showNativeInput",
            "(Ljava/lang/String;IFFFFLjava/lang/String;Ljava/lang/String;ZZIIFZ)V",
            &[
                JValue::Object(id.as_ref()),
                JValue::Int(spec.rev as i32),
                JValue::Float(spec.rect_px[0]),
                JValue::Float(spec.rect_px[1]),
                JValue::Float(spec.rect_px[2]),
                JValue::Float(spec.rect_px[3]),
                JValue::Object(text.as_ref()),
                JValue::Object(hint.as_ref()),
                JValue::Bool(u8::from(spec.multiline)),
                JValue::Bool(u8::from(spec.enter_sends)),
                JValue::Int(spec.text_argb),
                JValue::Int(spec.hint_argb),
                JValue::Float(spec.text_size_px),
                JValue::Bool(u8::from(spec.request_focus)),
            ],
        ) {
            clear_pending(&mut env);
            log::debug!("could not show native input: {error}");
        }
    }

    /// Hides the native Android `EditText` overlay and soft keyboard.
    pub fn hide_native_input(expected_id: Option<&str>) {
        use jni::objects::{JObject, JValue};

        let Some((vm, activity)) = APP.get().copied() else {
            return;
        };
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) })
        else {
            return;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return;
        };
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        let expected = match expected_id {
            Some(id) => match env.new_string(id) {
                Ok(s) => s.into(),
                Err(_) => return,
            },
            None => JObject::null(),
        };
        if let Err(error) = env.call_method(
            &activity,
            "hideNativeInput",
            "(Ljava/lang/String;)V",
            &[JValue::Object(expected.as_ref())],
        ) {
            clear_pending(&mut env);
            log::debug!("could not hide native input: {error}");
        }
    }

    /// Drains queued events from the native Android `EditText` overlay.
    pub fn take_native_input_events() -> Vec<NativeInputEvent> {
        std::mem::take(
            &mut *NATIVE_INPUT_EVENTS
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        )
    }

    fn push_native_event(event: NativeInputEvent) {
        NATIVE_INPUT_EVENTS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(event);
        if let Some(wake) = CTRL_WAKER.get() {
            wake();
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_rocks_zapfast_MainActivity_onNativeInputText(
        mut env: jni::JNIEnv,
        _class: jni::objects::JClass,
        id: jni::objects::JString,
        rev: jni::sys::jint,
        text: jni::objects::JString,
    ) {
        let (Ok(id), Ok(text)) = (env.get_string(&id), env.get_string(&text)) else {
            return;
        };
        let id = std::borrow::Cow::from(&*id).into_owned();
        let text = std::borrow::Cow::from(&*text).into_owned();
        push_native_event(NativeInputEvent::Text {
            id,
            rev: rev as u32,
            text,
        });
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_rocks_zapfast_MainActivity_onNativeInputHeight(
        mut env: jni::JNIEnv,
        _class: jni::objects::JClass,
        id: jni::objects::JString,
        rev: jni::sys::jint,
        height_px: jni::sys::jint,
    ) {
        let Ok(id) = env.get_string(&id) else {
            return;
        };
        let id = std::borrow::Cow::from(&*id).into_owned();
        push_native_event(NativeInputEvent::Height {
            id,
            rev: rev as u32,
            height_px,
        });
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_rocks_zapfast_MainActivity_onNativeInputSubmit(
        mut env: jni::JNIEnv,
        _class: jni::objects::JClass,
        id: jni::objects::JString,
        rev: jni::sys::jint,
    ) {
        let Ok(id) = env.get_string(&id) else {
            return;
        };
        let id = std::borrow::Cow::from(&*id).into_owned();
        push_native_event(NativeInputEvent::Submit {
            id,
            rev: rev as u32,
        });
    }

    /// Pops one queued Android Back press, returning whether any more remain.
    pub fn take_back_request() -> (bool, bool) {
        let mut prev = 0u32;
        let _ = BACK_REQUESTED.fetch_update(
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
            |n| {
                prev = n;
                n.checked_sub(1)
            },
        );
        (prev > 0, prev > 1)
    }

    /// Tells `MainActivity` whether ZapFast has an in-app screen/menu/overlay
    /// to step back through. Only calls JNI when the value actually changes.
    pub fn set_can_go_back(can_go_back: bool) {
        use jni::objects::{JObject, JValue};

        if LAST_CAN_GO_BACK.swap(can_go_back, std::sync::atomic::Ordering::AcqRel) == can_go_back {
            return;
        }
        let Some((vm, activity)) = APP.get().copied() else {
            return;
        };
        let Ok(vm) = (unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) })
        else {
            return;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return;
        };
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        if let Err(error) = env.call_method(
            &activity,
            "setCanGoBack",
            "(Z)V",
            &[JValue::Bool(u8::from(can_go_back))],
        ) {
            clear_pending(&mut env);
            log::debug!("could not update back callback state: {error}");
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_rocks_zapfast_MainActivity_onBackRequested(
        _env: jni::JNIEnv,
        _class: jni::objects::JClass,
    ) {
        BACK_REQUESTED.fetch_add(1, std::sync::atomic::Ordering::Release);
        if let Some(wake) = CTRL_WAKER.get() {
            wake();
        }
    }

    /// Returns the latest live Android soft-keyboard bottom inset in pixels.
    pub fn ime_bottom_px() -> i32 {
        IME_BOTTOM_PX.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_rocks_zapfast_MainActivity_onImeInsetChanged(
        _env: jni::JNIEnv,
        _class: jni::objects::JClass,
        bottom_px: jni::sys::jint,
    ) {
        IME_BOTTOM_PX.store(bottom_px.max(0), std::sync::atomic::Ordering::Relaxed);
        if let Some(wake) = CTRL_WAKER.get() {
            wake();
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_rocks_zapfast_MainActivity_onNativeInputBlur(
        mut env: jni::JNIEnv,
        _class: jni::objects::JClass,
        id: jni::objects::JString,
        rev: jni::sys::jint,
    ) {
        let Ok(id) = env.get_string(&id) else {
            return;
        };
        let id = std::borrow::Cow::from(&*id).into_owned();
        push_native_event(NativeInputEvent::Blur {
            id,
            rev: rev as u32,
        });
    }

    /// Registers a native notification before Android can deliver its click.
    pub fn register_notification(
        target: &crate::notify::NotificationTarget,
        opened: Arc<Mutex<Vec<crate::notify::Click>>>,
        wake: impl Fn() + Send + 'static,
    ) -> (i32, tokio::sync::mpsc::UnboundedReceiver<()>) {
        // Include the clock so a process restart does not reuse an old
        // notification's PendingIntent request code and replace its target.
        let sequence = NEXT_NOTIFICATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as u32;
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u32;
        let id = (epoch.wrapping_add(sequence) & 0x7fff_ffff).max(1) as i32;
        let (clicked, receiver) = tokio::sync::mpsc::unbounded_channel();
        deliveries()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(
                id,
                Delivery {
                    target: target.clone(),
                    opened,
                    wake: Box::new(wake),
                    clicked,
                },
            );
        (id, receiver)
    }

    /// Shows a registered notification through Android's NotificationManager.
    pub fn show_notification(
        id: i32,
        target: &crate::notify::NotificationTarget,
        title: &str,
        body: &str,
        picture: Option<&std::path::Path>,
        system_sound: bool,
    ) -> Result<bool, String> {
        use jni::objects::{JObject, JValue};

        let (vm, activity) = APP.get().copied().ok_or("the activity is not running")?;
        let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }
            .map_err(|error| error.to_string())?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
        let title = env.new_string(title).map_err(|error| error.to_string())?;
        let body = env.new_string(body).map_err(|error| error.to_string())?;
        let picture = match picture {
            Some(path) => env
                .new_string(path.to_string_lossy())
                .map_err(|error| error.to_string())?
                .into(),
            None => JObject::null(),
        };
        let account = env
            .new_string(target.account.as_str())
            .map_err(|error| error.to_string())?;
        let chat = env
            .new_string(&target.chat)
            .map_err(|error| error.to_string())?;
        let message = env
            .new_string(target.message.as_deref().unwrap_or_default())
            .map_err(|error| error.to_string())?;
        env.call_method(
            &activity,
            "showNotification",
            "(ILjava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Z)Z",
            &[
                JValue::Int(id),
                JValue::Object(title.as_ref()),
                JValue::Object(body.as_ref()),
                JValue::Object(picture.as_ref()),
                JValue::Object(account.as_ref()),
                JValue::Object(chat.as_ref()),
                JValue::Object(message.as_ref()),
                JValue::Bool(system_sound.into()),
            ],
        )
        .map_err(|error| error.to_string())?
        .z()
        .map_err(|error| error.to_string())
    }

    /// Stops waiting for a click but leaves the notification on Android.
    pub fn release_notification(id: i32) {
        deliveries()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&id);
    }

    /// Withdraws a notification and stops waiting for its click.
    pub fn cancel_notification(id: i32) {
        release_notification(id);
        let result = (|| -> Result<(), String> {
            use jni::objects::{JObject, JValue};
            let (vm, activity) = APP.get().copied().ok_or("the activity is not running")?;
            let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }
                .map_err(|error| error.to_string())?;
            let mut env = vm
                .attach_current_thread()
                .map_err(|error| error.to_string())?;
            // SAFETY: the pointer came from the live activity given to the entry.
            let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };
            env.call_method(&activity, "cancelNotification", "(I)V", &[JValue::Int(id)])
                .map_err(|error| error.to_string())?;
            Ok(())
        })();
        if let Err(error) = result {
            log::debug!("could not withdraw an Android notification: {error}");
        }
    }

    /// Notification targets clicked before the app created its first window.
    pub fn take_notification_opens() -> Vec<crate::notify::NotificationTarget> {
        std::mem::take(
            &mut *PENDING_NOTIFICATION_OPENS
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        )
    }

    /// Waits for the Java side to hand over the copied files.
    fn wait() -> Vec<PathBuf> {
        let slot = PICKED.lock().unwrap_or_else(|poison| poison.into_inner());
        let (slot, _) = PICKED_READY
            .wait_timeout_while(slot, Duration::from_secs(600), |picked| picked.is_none())
            .unwrap_or_else(|poison| poison.into_inner());
        slot.clone().unwrap_or_default()
    }

    /// Opens `Intent.ACTION_OPEN_DOCUMENT` on the activity.
    fn launch_picker(vm: usize, activity: usize, mime: &str, multiple: bool) -> Result<(), String> {
        use jni::objects::{JObject, JValue};

        let vm = unsafe { jni::JavaVM::from_raw((vm as *mut jni::sys::JavaVM).cast()) }
            .map_err(|error| error.to_string())?;
        let mut env = vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        // SAFETY: the pointer came from the live activity given to the entry.
        let activity = unsafe { JObject::from_raw(activity as jni::sys::jobject) };

        let action = env
            .new_string("android.intent.action.OPEN_DOCUMENT")
            .map_err(|error| error.to_string())?;
        let intent = env
            .new_object(
                "android/content/Intent",
                "(Ljava/lang/String;)V",
                &[JValue::Object(action.as_ref())],
            )
            .map_err(|error| error.to_string())?;
        let category = env
            .new_string("android.intent.category.OPENABLE")
            .map_err(|error| error.to_string())?;
        env.call_method(
            &intent,
            "addCategory",
            "(Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(category.as_ref())],
        )
        .map_err(|error| error.to_string())?;
        let mime = env.new_string(mime).map_err(|error| error.to_string())?;
        env.call_method(
            &intent,
            "setType",
            "(Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(mime.as_ref())],
        )
        .map_err(|error| error.to_string())?;
        let extra = env
            .new_string("android.intent.extra.ALLOW_MULTIPLE")
            .map_err(|error| error.to_string())?;
        env.call_method(
            &intent,
            "putExtra",
            "(Ljava/lang/String;Z)Landroid/content/Intent;",
            &[
                JValue::Object(extra.as_ref()),
                JValue::Bool(multiple.into()),
            ],
        )
        .map_err(|error| error.to_string())?;
        env.call_method(
            &activity,
            "startActivityForResult",
            "(Landroid/content/Intent;I)V",
            &[JValue::Object(intent.as_ref()), JValue::Int(PICK_CODE)],
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Android delivers a notification click here. A warm process already has
    /// the account-scoped delivery; a cold one queues the target for frame one.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_rocks_zapfast_MainActivity_onNotificationOpened(
        mut env: jni::JNIEnv,
        _class: jni::objects::JClass,
        id: jni::sys::jint,
        account: jni::objects::JString,
        chat: jni::objects::JString,
        message: jni::objects::JString,
    ) {
        let delivery = deliveries()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&id);
        if let Some(delivery) = delivery {
            delivery
                .opened
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .push(delivery.target.into());
            (delivery.wake)();
            let _ = delivery.clicked.send(());
            return;
        }
        let (Ok(account), Ok(chat), Ok(message)) = (
            env.get_string(&account),
            env.get_string(&chat),
            env.get_string(&message),
        ) else {
            return;
        };
        let account: std::borrow::Cow<str> = std::borrow::Cow::from(&*account);
        let chat: std::borrow::Cow<str> = std::borrow::Cow::from(&*chat);
        let message: std::borrow::Cow<str> = std::borrow::Cow::from(&*message);
        let Some(account) = crate::model::AccountId::parse(account.as_ref()) else {
            return;
        };
        let target = crate::notify::NotificationTarget {
            account,
            chat: chat.into_owned(),
            message: (!message.is_empty()).then(|| message.into_owned()),
        };
        PENDING_NOTIFICATION_OPENS
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(target);
    }

    /// The Java activity calls this once the chosen files are copied.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_rocks_zapfast_MainActivity_onPicked(
        mut env: jni::JNIEnv,
        _class: jni::objects::JClass,
        paths: jni::objects::JObjectArray,
    ) {
        let mut picked = Vec::new();
        if let Ok(count) = env.get_array_length(&paths) {
            for index in 0..count {
                let Ok(item) = env.get_object_array_element(&paths, index) else {
                    continue;
                };
                let string = jni::objects::JString::from(item);
                let Ok(text) = env.get_string(&string) else {
                    continue;
                };
                let text: std::borrow::Cow<str> = std::borrow::Cow::from(&*text);
                picked.push(PathBuf::from(text.as_ref()));
            }
        }
        *PICKED.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(picked);
        PICKED_READY.notify_all();
    }
}

#[cfg(target_os = "android")]
pub use activity::{
    cancel_notification, clipboard_text, copy_text, ensure_record_audio, hide_native_input,
    ime_bottom_px, open_file, pick_documents, pick_media, register_notification,
    release_notification, set_app, set_can_go_back, set_ctrl_waker, show_native_input,
    show_notification, stop_link_service, take_back_request, take_native_input_events,
    take_notification_opens, take_photo,
};
