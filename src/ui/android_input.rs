//! Native Android `EditText` overlay bridge for ZapFast's search bars and chat
//! composer.
//!
//! When a field is tapped on Android, `MainActivity.showNativeInput` places a
//! real transparent `android.widget.EditText` directly over that field's exact
//! screen rect. This gives 100% native IME behavior (FUTO Keyboard Ctrl+A/C/V/
//! X/Z and Ctrl+A+Backspace, swipe typing, autocorrect, voice input, selection
//! handles, magnifier, and Cut/Copy/Paste toolbar) without any `winit` or
//! `AInputQueue` race conditions. When idle, egui paints the field normally so
//! scrolling lists and popups never clip or fight a floating view.

#[cfg(target_os = "android")]
mod inner {
    use egui::{Color32, Context, Id, Rect};

    use crate::android::{NativeInputEvent, NativeInputSpec};

    #[derive(Clone, Debug, Default)]
    struct State {
        active_id: Option<String>,
        rev: u32,
        last_sent_text: String,
        /// Which field was seen drawn during the current frame.
        seen_this_frame: bool,
    }

    fn state_id() -> Id {
        Id::unique("android-native-input-state")
    }

    fn height_id(field_id: &str) -> Id {
        Id::unique(("android-native-input-height", field_id))
    }

    /// Returns the last native measured height in egui points for `field_id`,
    /// if the native `EditText` has reported one.
    pub fn cached_height_pts(ctx: &Context, field_id: &str) -> Option<f32> {
        let px = ctx.data(|d| d.get_temp::<f32>(height_id(field_id)))?;
        let ppp = ctx.pixels_per_point().max(0.5);
        Some((px / ppp).max(1.0))
    }

    /// Converts an egui `Color32` to packed Android ARGB (`0xAARRGGBB`).
    fn argb(c: Color32) -> i32 {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        ((u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)) as i32
    }

    /// Outcome of syncing one text field for the current frame.
    #[derive(Default)]
    pub struct FieldSync {
        /// Whether this field currently owns the live native `EditText`.
        pub active: bool,
        /// Whether the native `EditText` changed `text` this frame.
        pub changed: bool,
        /// Whether the user pressed Send/Search/Enter on the keyboard.
        pub submitted: bool,
    }

    /// Drains queued native events once per frame and routes them by `active_id`.
    /// Stored in `ctx` temp data so every field widget sees only its own events.
    pub fn begin_frame(ctx: &Context) {
        let events = crate::android::take_native_input_events();
        if !events.is_empty() {
            ctx.data_mut(|d| {
                let mut q: Vec<NativeInputEvent> = d
                    .get_temp(Id::unique("android-native-input-events"))
                    .unwrap_or_default();
                q.extend(events);
                d.insert_temp(Id::unique("android-native-input-events"), q);
            });
        }
        ctx.data_mut(|d| {
            let mut st: State = d.get_temp(state_id()).unwrap_or_default();
            st.seen_this_frame = false;
            d.insert_temp(state_id(), st);
        });
    }

    /// Hides the native overlay if the active field was not drawn this frame
    /// (for example when closing a chat, opening a dialog, or changing pages).
    pub fn end_frame(ctx: &Context) {
        let should_hide = ctx.data_mut(|d| {
            let mut st: State = d.get_temp(state_id()).unwrap_or_default();
            if st.active_id.is_some() && !st.seen_this_frame {
                let old = st.active_id.take();
                d.insert_temp(state_id(), st);
                old
            } else {
                None
            }
        });
        if let Some(id) = should_hide {
            crate::android::hide_native_input(Some(&id));
        }
        // Drop any stale events left unconsumed this frame.
        ctx.data_mut(|d| {
            d.remove::<Vec<NativeInputEvent>>(Id::unique("android-native-input-events"))
        });
    }

    /// Activates the native `EditText` for `field_id` immediately.
    pub fn activate(ctx: &Context, field_id: &str, text: &str) {
        ctx.data_mut(|d| {
            let mut st: State = d.get_temp(state_id()).unwrap_or_default();
            st.active_id = Some(field_id.to_owned());
            st.rev = st.rev.wrapping_add(1);
            st.last_sent_text = text.to_owned();
            st.seen_this_frame = true;
            d.insert_temp(state_id(), st);
        });
    }

    /// Deactivates `field_id` if it is currently the active native input.
    pub fn deactivate(ctx: &Context, field_id: &str) {
        let did_clear = ctx.data_mut(|d| {
            let mut st: State = d.get_temp(state_id()).unwrap_or_default();
            if st.active_id.as_deref() == Some(field_id) {
                st.active_id = None;
                d.insert_temp(state_id(), st);
                true
            } else {
                false
            }
        });
        if did_clear {
            crate::android::hide_native_input(Some(field_id));
        }
    }

    /// Returns whether `field_id` currently owns the native `EditText`.
    pub fn is_active(ctx: &Context, field_id: &str) -> bool {
        ctx.data(|d| {
            d.get_temp::<State>(state_id())
                .is_some_and(|st| st.active_id.as_deref() == Some(field_id))
        })
    }

    /// Syncs one text field with the native Android `EditText` when active.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_field(
        ctx: &Context,
        field_id: &str,
        rect_pts: Rect,
        text: &mut String,
        hint: &str,
        multiline: bool,
        enter_sends: bool,
        text_color: Color32,
        hint_color: Color32,
        text_size_pts: f32,
        tapped: bool,
    ) -> FieldSync {
        let mut sync = FieldSync::default();
        let mut request_focus = false;

        if tapped {
            activate(ctx, field_id, text);
            request_focus = true;
        }

        let Some(mut st) = ctx.data(|d| d.get_temp::<State>(state_id())) else {
            return sync;
        };
        if st.active_id.as_deref() != Some(field_id) {
            return sync;
        }

        st.seen_this_frame = true;
        sync.active = true;

        // Pull any queued events for this exact (id, rev).
        let pending: Vec<NativeInputEvent> = ctx
            .data_mut(|d| {
                let q =
                    d.get_temp::<Vec<NativeInputEvent>>(Id::unique("android-native-input-events"));
                d.remove::<Vec<NativeInputEvent>>(Id::unique("android-native-input-events"));
                q
            })
            .unwrap_or_default();
        let mut kept = Vec::new();
        let mut blurred = false;
        for ev in pending {
            match ev {
                NativeInputEvent::Text {
                    id,
                    rev,
                    text: next,
                } if id == field_id && rev == st.rev => {
                    if *text != next {
                        *text = next.clone();
                        sync.changed = true;
                    }
                    if next.is_empty() {
                        ctx.data_mut(|d| d.remove::<f32>(height_id(field_id)));
                    }
                    st.last_sent_text = next;
                }
                NativeInputEvent::Height { id, rev, height_px }
                    if id == field_id && rev == st.rev && height_px > 0 =>
                {
                    ctx.data_mut(|d| d.insert_temp(height_id(field_id), height_px as f32));
                    ctx.request_repaint();
                }
                NativeInputEvent::Submit { id, rev } if id == field_id && rev == st.rev => {
                    sync.submitted = true;
                }
                NativeInputEvent::Blur { id, rev } if id == field_id && rev == st.rev => {
                    blurred = true;
                }
                other => kept.push(other),
            }
        }
        if !kept.is_empty() {
            ctx.data_mut(|d| d.insert_temp(Id::unique("android-native-input-events"), kept));
        }

        // If Rust programmatically modified `text` (e.g. Send, Clear, emoji pick),
        // bump rev and push the new value to Java so cursor & text stay in sync.
        if !sync.changed && *text != st.last_sent_text {
            st.rev = st.rev.wrapping_add(1);
            if text.is_empty() {
                ctx.data_mut(|d| d.remove::<f32>(height_id(field_id)));
            }
            st.last_sent_text = text.clone();
            request_focus = false;
        }

        if blurred {
            st.active_id = None;
            sync.active = false;
            ctx.data_mut(|d| d.insert_temp(state_id(), st));
            crate::android::hide_native_input(Some(field_id));
            return sync;
        }

        let rev = st.rev;
        ctx.data_mut(|d| d.insert_temp(state_id(), st));

        let ppp = ctx.pixels_per_point();
        crate::android::show_native_input(NativeInputSpec {
            id: field_id,
            rev,
            rect_px: [
                rect_pts.left() * ppp,
                rect_pts.top() * ppp,
                rect_pts.width().max(1.0) * ppp,
                rect_pts.height().max(1.0) * ppp,
            ],
            text,
            hint,
            multiline,
            enter_sends,
            text_argb: argb(text_color),
            hint_argb: argb(hint_color),
            text_size_px: text_size_pts * ppp,
            request_focus,
        });

        sync
    }
}

#[cfg(target_os = "android")]
pub use inner::{
    FieldSync, activate, begin_frame, cached_height_pts, deactivate, end_frame, is_active,
    sync_field,
};
