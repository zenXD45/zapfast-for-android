package rocks.zapfast;

import android.Manifest;
import android.app.NativeActivity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentValues;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Color;
import android.graphics.Rect;
import android.graphics.drawable.ColorDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.text.Editable;
import android.text.InputType;
import android.text.Layout;
import android.text.StaticLayout;
import android.text.TextWatcher;
import android.text.method.ScrollingMovementMethod;
import android.util.Log;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.PopupWindow;
import android.widget.Toast;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayDeque;
import java.util.ArrayList;

/**
 * ZapFast's activity. It is the same NativeActivity the native library runs
 * in, with one addition: the system's document picker and camera answer here,
 * and what they return is copied into the app's cache for the Rust side.
 */
public class MainActivity extends NativeActivity {
    static {
        // NativeActivity opens the library for itself, unregistered with this
        // class, so ART would never bind the native methods declared below.
        // Loading it here as well puts the same library in the class's list.
        System.loadLibrary("zapfast_android");
    }

    /** The request code the Rust side launches the document picker with. */
    public static final int PICK_CODE = 4381;

    /** The request code the camera answers with. */
    private static final int TAKE_CODE = 4382;

    /** The request code the microphone and notification permissions answer with. */
    private static final int RECORD_CODE = 4383;

    private static final String MESSAGE_CHANNEL = "messages";
    private static final String QUIET_CHANNEL = "messages-quiet";
    private static final String NOTIFICATION = "rocks.zapfast.NOTIFICATION";
    private static final String NOTIFICATION_ID = "rocks.zapfast.NOTIFICATION_ID";
    private static final String NOTIFICATION_ACCOUNT = "rocks.zapfast.ACCOUNT";
    private static final String NOTIFICATION_CHAT = "rocks.zapfast.CHAT";
    private static final String NOTIFICATION_MESSAGE = "rocks.zapfast.MESSAGE";

    /** Where the camera app writes the photo it is taking, if it can. */
    private static Uri captureTarget;

    /** Whether an in-app picker, the camera or a permission prompt is in front. */
    private static volatile boolean busy;

    /**
     * Real native Android EditText hosted in a transparent, non-touch-modal
     * PopupWindow strictly above NativeActivity's EGLSurface. Gives visible
     * native text, blinking cursor, selection handles, Copy/Paste toolbar, and
     * full native IME support (FUTO Keyboard Ctrl+A/C/V/X/Z, Ctrl+A+Backspace,
     * autocorrect, swipe typing, voice input).
     */
    private PopupWindow nativePopup;
    private ZapFastEditText nativeInput;
    private String nativeInputId = "";
    private int nativeInputRev = 0;
    private boolean nativeInputEnterSends = false;
    private boolean nativeInputMultiline = false;
    private boolean updatingNativeInput = false;
    private int lastInputX = -1;
    private int lastInputY = -1;
    private int lastInputW = -1;
    private int lastInputH = -1;
    private int lastReportedHeightPx = -1;
    private int lastMaxInputHeightPx = -1;
    private int lastMinInputHeightPx = -1;
    private int currentLineCount = 1;
    private int lastImeBottomPx = -1;
    private boolean imeListenerInstalled = false;
    private boolean pendingKeyboardShow = false;
    private boolean canGoBack = false;
    private boolean backCallbackRegistered = false;
    private Object backInvokedCallback = null;
    private final ArrayDeque<String> undoStack = new ArrayDeque<>();
    private final ArrayDeque<String> redoStack = new ArrayDeque<>();
    private String lastTrackedText = "";
    private boolean applyingUndoRedo = false;

    /**
     * EditText subclass that handles Ctrl+A/C/V/X/Z/Y reliably across all
     * Android IME delivery paths (including FUTO Keyboard) and keeps a local
     * undo/redo stack so Ctrl+Z/Y work even on OEM ROMs.
     */
    private class ZapFastEditText extends EditText {
        ZapFastEditText() {
            super(MainActivity.this);
        }

        private boolean handleCtrlKey(int keyCode, KeyEvent event) {
            if (event == null || event.getAction() != KeyEvent.ACTION_DOWN || !event.isCtrlPressed()) {
                return false;
            }
            Log.i("ZapFastIME", "ctrl key=" + keyCode + " shift=" + event.isShiftPressed());
            switch (keyCode) {
                case KeyEvent.KEYCODE_A:
                    selectAll();
                    return true;
                case KeyEvent.KEYCODE_C:
                    onTextContextMenuItem(android.R.id.copy);
                    return true;
                case KeyEvent.KEYCODE_X:
                    onTextContextMenuItem(android.R.id.cut);
                    return true;
                case KeyEvent.KEYCODE_V:
                    onTextContextMenuItem(android.R.id.paste);
                    return true;
                case KeyEvent.KEYCODE_Z:
                    if (event.isShiftPressed()) {
                        performLocalRedo();
                    } else {
                        performLocalUndo();
                    }
                    return true;
                case KeyEvent.KEYCODE_Y:
                    performLocalRedo();
                    return true;
                default:
                    return false;
            }
        }

        @Override
        public boolean onKeyPreIme(int keyCode, KeyEvent event) {
            if (handleCtrlKey(keyCode, event)) {
                return true;
            }
            return super.onKeyPreIme(keyCode, event);
        }

        @Override
        public boolean onKeyDown(int keyCode, KeyEvent event) {
            if (handleCtrlKey(keyCode, event)) {
                return true;
            }
            if (keyCode == KeyEvent.KEYCODE_BACK
                    && event != null
                    && event.getAction() == KeyEvent.ACTION_DOWN
                    && lastImeBottomPx <= 0
                    && canGoBack) {
                hideNativeInput(null);
                onBackRequested();
                return true;
            }
            return super.onKeyDown(keyCode, event);
        }

        @Override
        public boolean onKeyShortcut(int keyCode, KeyEvent event) {
            if (handleCtrlKey(keyCode, event)) {
                return true;
            }
            return super.onKeyShortcut(keyCode, event);
        }

        @Override
        public boolean onTouchEvent(MotionEvent event) {
            boolean handled = super.onTouchEvent(event);
            if (event != null && event.getAction() == MotionEvent.ACTION_UP) {
                // Re-open the keyboard reliably when tapping an already-focused
                // EditText whose soft keyboard was dismissed with Back.
                showSoftInputWithRetry(0);
            }
            return handled;
        }

        @Override
        public void onWindowFocusChanged(boolean hasWindowFocus) {
            super.onWindowFocusChanged(hasWindowFocus);
            if (hasWindowFocus && pendingKeyboardShow) {
                showSoftInputWithRetry(0);
            }
        }

        @Override
        public boolean onTextContextMenuItem(int id) {
            if (id == android.R.id.undo) {
                performLocalUndo();
                return true;
            }
            if (id == android.R.id.redo) {
                performLocalRedo();
                return true;
            }
            return super.onTextContextMenuItem(id);
        }
    }

    private void showSoftInputWithRetry(int attempt) {
        if (nativeInput == null || nativePopup == null || !nativePopup.isShowing() || nativeInputId.isEmpty()) {
            pendingKeyboardShow = false;
            return;
        }
        pendingKeyboardShow = true;
        nativeInput.requestFocus();
        InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
        if (imm == null) {
            return;
        }
        boolean shown = imm.showSoftInput(nativeInput, InputMethodManager.SHOW_IMPLICIT);
        if (shown && nativeInput.hasWindowFocus() && imm.isActive(nativeInput)) {
            pendingKeyboardShow = false;
            return;
        }
        if (attempt < 3) {
            long delayMs = attempt == 0 ? 45L : (attempt == 1 ? 110L : 200L);
            nativeInput.postDelayed(() -> {
                if (pendingKeyboardShow) {
                    showSoftInputWithRetry(attempt + 1);
                }
            }, delayMs);
        }
    }

    private void recordUndoState(String next) {
        if (applyingUndoRedo || updatingNativeInput || next.equals(lastTrackedText)) {
            return;
        }
        undoStack.push(lastTrackedText);
        while (undoStack.size() > 64) {
            undoStack.removeLast();
        }
        redoStack.clear();
        lastTrackedText = next;
    }

    private void performLocalUndo() {
        if (undoStack.isEmpty() || nativeInput == null) {
            return;
        }
        redoStack.push(nativeInput.getText().toString());
        String prev = undoStack.pop();
        applyingUndoRedo = true;
        nativeInput.setText(prev);
        nativeInput.setSelection(prev.length());
        lastTrackedText = prev;
        applyingUndoRedo = false;
    }

    private void performLocalRedo() {
        if (redoStack.isEmpty() || nativeInput == null) {
            return;
        }
        undoStack.push(nativeInput.getText().toString());
        String next = redoStack.pop();
        applyingUndoRedo = true;
        nativeInput.setText(next);
        nativeInput.setSelection(next.length());
        lastTrackedText = next;
        applyingUndoRedo = false;
    }

    private void installImeListener() {
        if (imeListenerInstalled || getWindow() == null) {
            return;
        }
        View decor = getWindow().getDecorView();
        if (decor == null) {
            return;
        }
        imeListenerInstalled = true;
        if (Build.VERSION.SDK_INT >= 30) {
            decor.setOnApplyWindowInsetsListener((v, insets) -> {
                int imeBottom = insets.getInsets(WindowInsets.Type.ime()).bottom;
                if (imeBottom != lastImeBottomPx) {
                    lastImeBottomPx = imeBottom;
                    onImeInsetChanged(imeBottom);
                }
                return v.onApplyWindowInsets(insets);
            });
            decor.setWindowInsetsAnimationCallback(
                new WindowInsetsAnimation.Callback(
                    WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                    @Override
                    public WindowInsets onProgress(
                        WindowInsets insets,
                        java.util.List<WindowInsetsAnimation> runningAnimations
                    ) {
                        int imeBottom = insets.getInsets(WindowInsets.Type.ime()).bottom;
                        if (imeBottom != lastImeBottomPx) {
                            lastImeBottomPx = imeBottom;
                            onImeInsetChanged(imeBottom);
                        }
                        return insets;
                    }

                    @Override
                    public void onEnd(WindowInsetsAnimation animation) {
                        WindowInsets wi = decor.getRootWindowInsets();
                        if (wi != null) {
                            int imeBottom = wi.getInsets(WindowInsets.Type.ime()).bottom;
                            if (imeBottom != lastImeBottomPx) {
                                lastImeBottomPx = imeBottom;
                                onImeInsetChanged(imeBottom);
                            }
                        }
                    }
                }
            );
        }
        decor.getViewTreeObserver().addOnGlobalLayoutListener(() -> {
            Rect visible = new Rect();
            decor.getWindowVisibleDisplayFrame(visible);
            int keypadHeight = Math.max(0, decor.getHeight() - visible.bottom);
            int imeBottom = keypadHeight > decor.getHeight() * 0.15 ? keypadHeight : 0;
            if (Build.VERSION.SDK_INT < 30 && imeBottom != lastImeBottomPx) {
                lastImeBottomPx = imeBottom;
                onImeInsetChanged(imeBottom);
            } else if (Build.VERSION.SDK_INT >= 30) {
                WindowInsets wi = decor.getRootWindowInsets();
                if (wi != null) {
                    int live = wi.getInsets(WindowInsets.Type.ime()).bottom;
                    if (live != lastImeBottomPx) {
                        lastImeBottomPx = live;
                        onImeInsetChanged(live);
                    }
                }
            }
        });
    }

    private int computeDesiredHeightPx(int widthPx, int minH, int maxH) {
        if (nativeInput == null || !nativeInputMultiline || widthPx <= 4) {
            currentLineCount = 1;
            return minH;
        }
        CharSequence content = nativeInput.getText();
        if (content == null || content.length() == 0) {
            currentLineCount = 1;
            return minH;
        }
        StaticLayout layout = StaticLayout.Builder
            .obtain(content, 0, content.length(), nativeInput.getPaint(), widthPx)
            .setAlignment(Layout.Alignment.ALIGN_NORMAL)
            .setIncludePad(false)
            .setLineSpacing(nativeInput.getLineSpacingExtra(), nativeInput.getLineSpacingMultiplier())
            .build();
        currentLineCount = Math.max(1, layout.getLineCount());
        int verticalPad = nativeInput.getPaddingTop() + nativeInput.getPaddingBottom();
        int desired = Math.max(minH, layout.getHeight() + verticalPad + Math.round(nativeInput.getTextSize() * 0.45f));
        return Math.min(desired, maxH);
    }

    private void syncGravityForLines() {
        if (nativeInput == null) {
            return;
        }
        if (!nativeInputMultiline || currentLineCount <= 1) {
            nativeInput.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        } else {
            nativeInput.setGravity(Gravity.TOP | Gravity.START);
        }
    }

    private void reportHeightIfChanged(int desiredH) {
        if (!nativeInputMultiline || nativeInputId.isEmpty()) {
            return;
        }
        if (Math.abs(desiredH - lastReportedHeightPx) > 1) {
            lastReportedHeightPx = desiredH;
            onNativeInputHeight(nativeInputId, nativeInputRev, desiredH);
        }
    }

    private void ensureNativeInput() {
        if (nativeInput != null && nativePopup != null) {
            return;
        }
        nativeInput = new ZapFastEditText();
        nativeInput.setBackground(null);
        nativeInput.setPadding(0, 0, 0, 0);
        nativeInput.setIncludeFontPadding(false);
        nativeInput.setMinWidth(0);
        nativeInput.setMinHeight(0);
        nativeInput.setCursorVisible(true);
        nativeInput.setSaveEnabled(false);
        nativeInput.setVerticalScrollBarEnabled(true);
        nativeInput.setHighlightColor(Color.argb(96, 86, 178, 255));
        nativeInput.addTextChangedListener(new TextWatcher() {
            @Override
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

            @Override
            public void onTextChanged(CharSequence s, int start, int before, int count) {}

            @Override
            public void afterTextChanged(Editable s) {
                if (!updatingNativeInput && !nativeInputId.isEmpty()) {
                    String current = s.toString();
                    recordUndoState(current);
                    onNativeInputText(nativeInputId, nativeInputRev, current);
                    if (nativeInputMultiline && lastInputW > 4 && lastMaxInputHeightPx > 0) {
                        int desired = computeDesiredHeightPx(lastInputW, lastMinInputHeightPx, lastMaxInputHeightPx);
                        syncGravityForLines();
                        reportHeightIfChanged(desired);
                    }
                }
            }
        });
        nativeInput.setOnEditorActionListener((v, actionId, event) -> {
            if (nativeInputId.isEmpty()) {
                return false;
            }
            boolean submitAction =
                actionId == EditorInfo.IME_ACTION_SEND
                    || actionId == EditorInfo.IME_ACTION_SEARCH
                    || actionId == EditorInfo.IME_ACTION_DONE
                    || actionId == EditorInfo.IME_ACTION_GO;
            boolean enterKey =
                event != null
                    && event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                    && event.getAction() == KeyEvent.ACTION_DOWN
                    && !event.isShiftPressed()
                    && (nativeInputEnterSends || !nativeInputMultiline);
            if (submitAction || enterKey) {
                onNativeInputSubmit(nativeInputId, nativeInputRev);
                return true;
            }
            return false;
        });
        nativeInput.setOnKeyListener((v, keyCode, event) -> {
            if (!nativeInputId.isEmpty() && event != null && event.getAction() == KeyEvent.ACTION_DOWN) {
                if (event.isCtrlPressed()) {
                    return nativeInput.handleCtrlKey(keyCode, event);
                }
                if (keyCode == KeyEvent.KEYCODE_ENTER
                        && !event.isShiftPressed()
                        && (nativeInputEnterSends || !nativeInputMultiline)) {
                    onNativeInputSubmit(nativeInputId, nativeInputRev);
                    return true;
                }
            }
            return false;
        });
        nativeInput.setOnFocusChangeListener((v, hasFocus) -> {
            if (!hasFocus && !updatingNativeInput && nativePopup != null
                    && nativePopup.isShowing() && !nativeInputId.isEmpty()) {
                onNativeInputBlur(nativeInputId, nativeInputRev);
            }
        });
        nativePopup = new PopupWindow(nativeInput, 1, 1, true);
        nativePopup.setBackgroundDrawable(new ColorDrawable(Color.TRANSPARENT));
        nativePopup.setTouchable(true);
        nativePopup.setOutsideTouchable(false);
        nativePopup.setClippingEnabled(false);
        nativePopup.setAnimationStyle(0);
        nativePopup.setInputMethodMode(PopupWindow.INPUT_METHOD_NEEDED);
        nativePopup.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING);
        if (Build.VERSION.SDK_INT >= 29) {
            nativePopup.setTouchModal(false);
            nativePopup.setIsClippedToScreen(false);
        }
    }

    /** Shows or repositions the native EditText popup over an egui text field. */
    public void showNativeInput(
        String id,
        int rev,
        float x,
        float y,
        float w,
        float h,
        String text,
        String hint,
        boolean multiline,
        boolean enterSends,
        int textColor,
        int hintColor,
        float textSizePx,
        boolean requestFocus
    ) {
        runOnUiThread(() -> {
            View decor = getWindow() != null ? getWindow().getDecorView() : null;
            if (decor == null || decor.getWindowToken() == null || isFinishing()) {
                return;
            }
            ensureNativeInput();
            installImeListener();
            boolean changedField = !id.equals(nativeInputId) || rev != nativeInputRev;
            if (changedField) {
                nativeInputId = id;
                nativeInputRev = rev;
                nativeInputMultiline = multiline;
                nativeInputEnterSends = enterSends;
                updatingNativeInput = true;
                int inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES;
                if (multiline) {
                    inputType |= InputType.TYPE_TEXT_FLAG_MULTI_LINE;
                }
                nativeInput.setInputType(inputType);
                nativeInput.setSingleLine(!multiline);
                if (multiline) {
                    nativeInput.setMaxLines(6);
                    nativeInput.setHorizontallyScrolling(false);
                    nativeInput.setMovementMethod(ScrollingMovementMethod.getInstance());
                    nativeInput.setPadding(0, 6, 0, 6);
                } else {
                    nativeInput.setMaxLines(1);
                    nativeInput.setHorizontallyScrolling(true);
                    nativeInput.setPadding(0, 0, 0, 0);
                }
                int imeAction = enterSends
                    ? EditorInfo.IME_ACTION_SEND
                    : (multiline ? EditorInfo.IME_ACTION_NONE : EditorInfo.IME_ACTION_SEARCH);
                nativeInput.setImeOptions(imeAction | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
                nativeInput.setTextColor(textColor | 0xFF000000);
                nativeInput.setHintTextColor(hintColor);
                nativeInput.setTextSize(TypedValue.COMPLEX_UNIT_PX, Math.max(12f, textSizePx));
                nativeInput.setHint(hint);
                nativeInput.setText(text);
                nativeInput.setSelection(nativeInput.getText().length());
                if (!id.equals(nativeInputId)) {
                    undoStack.clear();
                    redoStack.clear();
                }
                lastTrackedText = text;
                lastReportedHeightPx = -1;
                updatingNativeInput = false;
            }
            int iw = Math.max(1, Math.round(w));
            int rawH = Math.max(1, Math.round(h));
            int minH = Math.max(rawH, Math.round(textSizePx * 1.45f));
            int screenH = getResources().getDisplayMetrics().heightPixels;
            int maxH = Math.max(minH, Math.min(Math.round(textSizePx * 1.35f * 6f), Math.round(screenH * 0.28f)));
            lastMinInputHeightPx = minH;
            lastMaxInputHeightPx = maxH;
            int ih;
            if (multiline) {
                int measured = computeDesiredHeightPx(iw, minH, maxH);
                syncGravityForLines();
                reportHeightIfChanged(measured);
                ih = Math.max(rawH, Math.min(measured, maxH));
            } else {
                currentLineCount = 1;
                syncGravityForLines();
                ih = minH;
            }
            int ix = Math.round(x);
            int iy = multiline ? Math.round(y + (h - ih) * 0.5f) : Math.round(y + (h - ih) * 0.5f);
            boolean showing = nativePopup.isShowing();
            if (!showing) {
                lastInputX = ix;
                lastInputY = iy;
                lastInputW = iw;
                lastInputH = ih;
                nativePopup.setWidth(iw);
                nativePopup.setHeight(ih);
                nativePopup.showAtLocation(decor, Gravity.TOP | Gravity.START, ix, iy);
            } else if (ix != lastInputX || iy != lastInputY || iw != lastInputW || ih != lastInputH) {
                lastInputX = ix;
                lastInputY = iy;
                lastInputW = iw;
                lastInputH = ih;
                nativePopup.update(ix, iy, iw, ih);
            }
            if (requestFocus || changedField || !showing) {
                pendingKeyboardShow = true;
                nativeInput.post(() -> showSoftInputWithRetry(0));
            }
        });
    }

    /** Hides the native EditText popup and soft keyboard when leaving or clearing focus. */
    public void hideNativeInput(String expectedId) {
        runOnUiThread(() -> {
            if (nativeInput == null || nativePopup == null) {
                return;
            }
            if (expectedId != null && !expectedId.isEmpty() && !expectedId.equals(nativeInputId)) {
                return;
            }
            updatingNativeInput = true;
            pendingKeyboardShow = false;
            nativeInputId = "";
            InputMethodManager imm =
                (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
            if (imm != null) {
                imm.hideSoftInputFromWindow(nativeInput.getWindowToken(), 0);
            }
            nativeInput.clearFocus();
            if (nativePopup.isShowing()) {
                try {
                    nativePopup.dismiss();
                } catch (IllegalArgumentException ignored) {
                    // Window already detached during teardown.
                }
            }
            updatingNativeInput = false;
            lastInputX = -1;
            lastInputY = -1;
            lastInputW = -1;
            lastInputH = -1;
        });
    }

    /** Called once the chosen files are copied, on a worker thread. */
    public static native void onPicked(String[] paths);

    /** Whether the app should keep the link alive in the background. */
    static native boolean background();

    /** The Activity is in front again. */
    static native void foreground();

    /** The Activity is going away for good. */
    static native void destroyed();

    /** The Rust side calls this around its own pickers and the camera. */
    public void setBusy(boolean value) {
        busy = value;
    }

    /** The Rust side calls this when delivery is no longer wanted. */
    public void stopLinkService() {
        LinkService.stop(this);
    }

    /** Called when a message notification opens this activity. */
    public static native void onNotificationOpened(
        int id, String account, String chat, String message);

    /** Called when text changes inside the native Android EditText overlay. */
    public static native void onNativeInputText(String id, int rev, String text);

    /** Called when the native EditText's measured multiline height changes. */
    public static native void onNativeInputHeight(String id, int rev, int heightPx);

    /** Called live as the Android soft keyboard opens, animates, or closes. */
    public static native void onImeInsetChanged(int bottomPx);

    /** Called when Android Back gesture or button should step back one level inside ZapFast. */
    public static native void onBackRequested();

    /** Registers or unregisters the API 33+ predictive back callback based on in-app depth. */
    public void setCanGoBack(boolean enabled) {
        canGoBack = enabled;
        if (Build.VERSION.SDK_INT >= 33) {
            runOnUiThread(this::syncBackCallback);
        }
    }

    private void syncBackCallback() {
        if (Build.VERSION.SDK_INT < 33 || isFinishing() || isDestroyed()) {
            return;
        }
        OnBackInvokedDispatcher dispatcher = getOnBackInvokedDispatcher();
        if (canGoBack) {
            if (backInvokedCallback == null) {
                backInvokedCallback = (OnBackInvokedCallback) () -> {
                    if (lastImeBottomPx <= 0) {
                        hideNativeInput(null);
                    }
                    onBackRequested();
                };
            }
            if (!backCallbackRegistered) {
                dispatcher.registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                    (OnBackInvokedCallback) backInvokedCallback
                );
                backCallbackRegistered = true;
            }
        } else if (backCallbackRegistered && backInvokedCallback != null) {
            dispatcher.unregisterOnBackInvokedCallback((OnBackInvokedCallback) backInvokedCallback);
            backCallbackRegistered = false;
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (canGoBack) {
            if (lastImeBottomPx <= 0) {
                hideNativeInput(null);
            }
            onBackRequested();
            return;
        }
        moveTaskToBack(true);
    }

    /** Called when the user presses Send / Search / Enter in the native EditText. */
    public static native void onNativeInputSubmit(String id, int rev);

    /** Called when the native EditText loses focus. */
    public static native void onNativeInputBlur(String id, int rev);

    /** Puts text on the system clipboard, so another app can paste it. */
    public void copyText(String text) {
        ClipboardManager clipboard = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
        if (clipboard != null) {
            clipboard.setPrimaryClip(ClipData.newPlainText("ZapFast", text));
        }
    }

    /** Reads the clipboard's text, if it holds any. */
    public String clipboardText() {
        ClipboardManager clipboard = (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
        if (clipboard == null || !clipboard.hasPrimaryClip()) return null;
        ClipData clip = clipboard.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) return null;
        CharSequence text = clip.getItemAt(0).coerceToText(this);
        return text == null ? null : text.toString();
    }

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        installImeListener();
        if (Build.VERSION.SDK_INT >= 33) {
            syncBackCallback();
        }
        createNotificationChannels();
        ArrayList<String> permissions = new ArrayList<>();
        // Only ask for notifications on first launch; microphone permission is
        // requested lazily when the user actually records a voice note or starts a call.
        if (Build.VERSION.SDK_INT >= 33
                && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                    != PackageManager.PERMISSION_GRANTED) {
            permissions.add(Manifest.permission.POST_NOTIFICATIONS);
        }
        if (!permissions.isEmpty()) {
            busy = true;
            requestPermissions(permissions.toArray(new String[0]), RECORD_CODE);
        }
        openNotification(getIntent());
    }

    /**
     * Checks or requests RECORD_AUDIO lazily when the user starts recording a
     * voice message or places a call (never on first app open).
     * Returns true if already granted, false if the system prompt was launched.
     */
    public boolean requestRecordAudio() {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO)
                == PackageManager.PERMISSION_GRANTED) {
            return true;
        }
        runOnUiThread(() -> {
            busy = true;
            requestPermissions(new String[]{Manifest.permission.RECORD_AUDIO}, RECORD_CODE);
        });
        return false;
    }

    @Override
    protected void onResume() {
        foreground();
        LinkService.stop(this);
        super.onResume();
    }

    @Override
    protected void onPause() {
        hideNativeInput(null);
        if (!busy && background()) {
            try {
                LinkService.start(this);
            } catch (Exception error) {
                // Android 12+ can refuse a foreground service start; the app
                // still runs while visible.
            }
        }
        super.onPause();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
    }

    @Override
    protected void onDestroy() {
        if (nativePopup != null && nativePopup.isShowing()) {
            try {
                nativePopup.dismiss();
            } catch (IllegalArgumentException ignored) {}
        }
        if (isChangingConfigurations()) {
            super.onDestroy();
            return;
        }
        // Signal Rust & stop LinkService BEFORE super.onDestroy() so
        // android_activity::on_destroy never deadlocks the main thread waiting
        // on a still-running background loop or causes a 20 s LinkService ANR.
        LinkService.stop(this);
        new Thread(() -> {
            try {
                Thread.sleep(3000);
            } catch (InterruptedException ignored) {}
            android.os.Process.killProcess(android.os.Process.myPid());
        }, "zapfast-destroy-watchdog").start();
        new Thread(MainActivity::destroyed, "zapfast-destroy").start();
        super.onDestroy();
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] results) {
        super.onRequestPermissionsResult(requestCode, permissions, results);
        busy = false;
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        openNotification(intent);
    }

    /** Opens the chat and message a notification names, once per launch intent. */
    private void openNotification(Intent intent) {
        if (intent == null || !intent.getBooleanExtra(NOTIFICATION, false)) return;
        int id = intent.getIntExtra(NOTIFICATION_ID, 0);
        String account = intent.getStringExtra(NOTIFICATION_ACCOUNT);
        String chat = intent.getStringExtra(NOTIFICATION_CHAT);
        String message = intent.getStringExtra(NOTIFICATION_MESSAGE);
        intent.removeExtra(NOTIFICATION);
        if (account != null && chat != null) {
            onNotificationOpened(id, account, chat, message == null ? "" : message);
        }
    }

    /** Creates the audible and app-sound notification channels. */
    private void createNotificationChannels() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        NotificationChannel messages = new NotificationChannel(
            MESSAGE_CHANNEL, "Messages", NotificationManager.IMPORTANCE_DEFAULT);
        messages.setDescription("New WhatsApp messages");
        messages.setLockscreenVisibility(Notification.VISIBILITY_PRIVATE);
        NotificationChannel quiet = new NotificationChannel(
            QUIET_CHANNEL, "Messages, app sounds", NotificationManager.IMPORTANCE_DEFAULT);
        quiet.setDescription("New WhatsApp messages with sounds chosen in ZapFast");
        quiet.setSound(null, null);
        quiet.enableVibration(false);
        quiet.setLockscreenVisibility(Notification.VISIBILITY_PRIVATE);
        manager.createNotificationChannel(messages);
        manager.createNotificationChannel(quiet);
    }

    /** Shows a native message notification whose click opens its own chat. */
    public boolean showNotification(
        int id,
        String title,
        String body,
        String picture,
        String account,
        String chat,
        String message,
        boolean systemSound
    ) {
        try {
            NotificationManager manager = getSystemService(NotificationManager.class);
            if (!manager.areNotificationsEnabled()) return false;
            Intent intent = new Intent(this, MainActivity.class)
                .setAction(Intent.ACTION_VIEW)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra(NOTIFICATION, true)
                .putExtra(NOTIFICATION_ID, id)
                .putExtra(NOTIFICATION_ACCOUNT, account)
                .putExtra(NOTIFICATION_CHAT, chat)
                .putExtra(NOTIFICATION_MESSAGE, message);
            PendingIntent opened = PendingIntent.getActivity(
                this, id, intent, PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            Notification.Builder notification = new Notification.Builder(
                this, systemSound ? MESSAGE_CHANNEL : QUIET_CHANNEL)
                .setSmallIcon(getResources().getIdentifier(
                    "ic_launcher", "mipmap", getPackageName()))
                .setContentTitle(title)
                .setContentText(body)
                .setStyle(new Notification.BigTextStyle().bigText(body))
                .setContentIntent(opened)
                .setAutoCancel(true)
                .setCategory(Notification.CATEGORY_MESSAGE)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setShowWhen(true);
            if (picture != null) {
                Bitmap image = BitmapFactory.decodeFile(picture);
                if (image != null) notification.setLargeIcon(image);
            }
            manager.notify(id, notification.build());
            return true;
        } catch (Exception error) {
            return false;
        }
    }

    /** Withdraws a notification when its chat is read or the app is locked. */
    public void cancelNotification(int id) {
        getSystemService(NotificationManager.class).cancel(id);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == PICK_CODE) {
            deliver(picked(resultCode, data));
        } else if (requestCode == TAKE_CODE) {
            deliver(taken(resultCode, data));
        }
    }

    /** Opens Android's gallery-style Photo Picker for images and videos. */
    public void pickMedia() {
        Intent intent;
        if (Build.VERSION.SDK_INT >= 33) {
            intent = new Intent(MediaStore.ACTION_PICK_IMAGES);
            intent.putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, 100);
        } else {
            intent = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType("*/*")
                .putExtra(Intent.EXTRA_MIME_TYPES, new String[]{"image/*", "video/*"})
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
        }
        try {
            startActivityForResult(intent, PICK_CODE);
        } catch (Exception error) {
            // An OEM without the Photo Picker can still offer its documents UI.
            try {
                Intent fallback = new Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE)
                    .setType("*/*")
                    .putExtra(Intent.EXTRA_MIME_TYPES, new String[]{"image/*", "video/*"})
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
                startActivityForResult(fallback, PICK_CODE);
            } catch (Exception unavailable) {
                deliver(new ArrayList<>());
            }
        }
    }

    /** Opens the system camera, asking it to write a full-size photo. */
    public void takePhoto() {
        Intent intent = new Intent(MediaStore.ACTION_IMAGE_CAPTURE);
        captureTarget = null;
        try {
            ContentValues values = new ContentValues();
            values.put(
                MediaStore.Images.Media.DISPLAY_NAME,
                "zapfast-" + System.currentTimeMillis() + ".jpg"
            );
            values.put(MediaStore.Images.Media.MIME_TYPE, "image/jpeg");
            captureTarget = getContentResolver().insert(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                values
            );
        } catch (Exception error) {
            captureTarget = null;
        }
        if (captureTarget != null) {
            intent.putExtra(MediaStore.EXTRA_OUTPUT, captureTarget);
            intent.addFlags(
                Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                    | Intent.FLAG_GRANT_READ_URI_PERMISSION
            );
        }
        try {
            startActivityForResult(intent, TAKE_CODE);
        } catch (Exception error) {
            if (captureTarget != null) {
                try {
                    // A camera that never opened leaves no empty gallery entry.
                    //noinspection ResultOfMethodCallIgnored
                    getContentResolver().delete(captureTarget, null, null);
                } catch (Exception ignored) {
                    // The wait must be answered either way.
                }
                captureTarget = null;
            }
            deliver(new ArrayList<>());
        }
    }

    /** Opens a file the app has already downloaded, in the app for its type. */
    public void openFile(String path) {
        final File file = new File(path);
        if (!file.isFile()) {
            runOnUiThread(() -> Toast.makeText(
                this, "The file is no longer here", Toast.LENGTH_LONG).show());
            return;
        }
        final Uri uri = ZapFastFiles.uriFor(file);
        runOnUiThread(() -> {
            try {
                String type = getContentResolver().getType(uri);
                Intent intent = new Intent(Intent.ACTION_VIEW)
                    .setDataAndType(
                        uri,
                        type != null ? type : "application/octet-stream"
                    )
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                startActivity(intent);
            } catch (Exception error) {
                // Not every file type has an app on the phone.
                Toast.makeText(
                    this, "No app can open this file", Toast.LENGTH_LONG).show();
            }
        });
    }

    /** The documents a picker answer names. */
    private ArrayList<Uri> picked(int resultCode, Intent data) {
        ArrayList<Uri> uris = new ArrayList<>();
        if (resultCode != RESULT_OK || data == null) return uris;
        ClipData clip = data.getClipData();
        if (clip != null) {
            for (int i = 0; i < clip.getItemCount(); i++) {
                Uri uri = clip.getItemAt(i).getUri();
                if (uri != null) uris.add(uri);
            }
        } else if (data.getData() != null) {
            uris.add(data.getData());
        }
        return uris;
    }

    /** The photo the camera wrote, copied out of MediaStore before it is dropped. */
    private ArrayList<Uri> taken(int resultCode, Intent data) {
        ArrayList<Uri> uris = new ArrayList<>();
        Uri target = captureTarget;
        if (resultCode != RESULT_OK) {
            if (target != null) {
                try {
                    //noinspection ResultOfMethodCallIgnored
                    getContentResolver().delete(target, null, null);
                } catch (Exception error) {
                    // The wait must be answered either way.
                }
                captureTarget = null;
            }
            return uris;
        }
        if (target != null) {
            uris.add(target);
        } else if (data != null && data.getExtras() != null) {
            // A camera that ignored EXTRA_OUTPUT hands back a small preview.
            Bitmap preview = (Bitmap) data.getExtras().get("data");
            if (preview != null) {
                uris.add(save(preview));
            }
        }
        return uris;
    }

    /**
     * Copies the answers into the cache and hands their paths to Rust, off
     * the main thread, since a large file must not block the window.
     */
    private void deliver(ArrayList<Uri> uris) {
        new Thread(() -> {
            String[] paths = new String[uris.size()];
            int written = 0;
            try {
                for (Uri uri : uris) {
                    String path = copy(uri);
                    if (path != null) {
                        paths[written++] = path;
                        if (captureTarget != null && captureTarget.equals(uri)) {
                            // The camera's copy is in the cache now; the
                            // gallery entry would only be a second, identical
                            // photo nobody took here. A failed copy keeps it:
                            // that one is the only copy of the photo there is.
                            try {
                                //noinspection ResultOfMethodCallIgnored
                                getContentResolver().delete(uri, null, null);
                            } catch (Exception error) {
                                // A kept gallery entry is better than a lost photo.
                            }
                            captureTarget = null;
                        }
                    }
                }
            } finally {
                if (written != paths.length) {
                    String[] kept = new String[written];
                    System.arraycopy(paths, 0, kept, 0, written);
                    paths = kept;
                }
                onPicked(paths);
            }
        }).start();
    }

    /** Copies one answered document into the cache and returns its path. */
    private String copy(Uri uri) {
        try {
            boolean file = "file".equals(uri.getScheme());
            String name = "picked";
            if (file) {
                name = new File(uri.getPath()).getName();
            } else {
                Cursor cursor = null;
                try {
                    cursor = getContentResolver().query(uri, null, null, null, null);
                    if (cursor != null && cursor.moveToFirst()) {
                        int index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                        if (index >= 0) {
                            String shown = cursor.getString(index);
                            if (shown != null && !shown.isEmpty()) name = shown;
                        }
                    }
                } catch (Exception error) {
                    // Some providers refuse a query; the stream can still open.
                } finally {
                    if (cursor != null) cursor.close();
                }
            }
            InputStream in = file
                ? new FileInputStream(uri.getPath())
                : getContentResolver().openInputStream(uri);
            if (in == null) return null;
            File target = cacheFile(name);
            try (InputStream source = in; OutputStream out = new FileOutputStream(target)) {
                byte[] buffer = new byte[64 * 1024];
                int read;
                while ((read = source.read(buffer)) > 0) {
                    out.write(buffer, 0, read);
                }
            }
            return target.getAbsolutePath();
        } catch (Exception error) {
            return null;
        }
    }

    /** Writes a camera preview into the cache and returns its path. */
    private Uri save(Bitmap bitmap) {
        try {
            File target = cacheFile("zapfast-" + System.nanoTime() + ".jpg");
            try (OutputStream out = new FileOutputStream(target)) {
                bitmap.compress(Bitmap.CompressFormat.JPEG, 95, out);
            }
            return Uri.fromFile(target);
        } catch (Exception error) {
            return null;
        }
    }

    /** A fresh file in the cache, keeping the document's name and extension. */
    private File cacheFile(String name) {
        File dir = new File(getCacheDir(), "picked");
        //noinspection ResultOfMethodCallIgnored
        dir.mkdirs();
        return new File(dir, System.nanoTime() + "-" + name.replace('/', '_'));
    }
}
