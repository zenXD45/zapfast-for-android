<p align="center">
  <img src="docs/assets/images/logo.svg" alt="ZapFast for Android logo" width="88" height="88">
</p>

<h1 align="center">ZapFast for Android</h1>

<p align="center"><strong>A fast, lightweight native WhatsApp client for Android.</strong><br>Built in Rust with egui and whatsapp-rust — no browser engine, no telemetry, no hosted backend.</p>

<p align="center">
  <a href="https://github.com/zenXD45/zapfast-for-android/releases/latest"><strong>Download APK</strong></a> ·
  <a href="#features">Features</a> ·
  <a href="#on-device-voice-transcription">Transcription Models</a> ·
  <a href="#build-from-source">Build</a> ·
  <a href="#link-your-phone">Link Your Phone</a>
</p>

<p align="center">
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Built_with-Rust-00a884" alt="Built with Rust"></a>
  <img src="https://img.shields.io/badge/Android-8.0%2B_(arm64--v8a)-24292f" alt="Android 8.0+ arm64-v8a">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-00a884" alt="MIT license"></a>
</p>

<p align="center">
  <img src="docs/screenshot-android.png" alt="ZapFast for Android showing a sample conversation with a document, voice messages, reactions, and a link preview" width="300">
</p>

<p align="center"><sub>Sample chats from the built-in demo, not real contacts.</sub></p>

---

## Features

| Feature | What you get |
|---|---|
| **Native Android Text Input** | Real transparent `PopupWindow` `EditText` overlay (`ZapFastEditText`) placed cleanly above the GL surface with visible cursor, selection handles, Copy/Paste toolbar, `Ctrl+A`/`C`/`V`/`X`/`Z`/`Y` shortcuts (including FUTO Keyboard) with local undo/redo, live keyboard inset lifting, vertical centering, and smooth auto-grow up to 6 lines / 28% screen height. |
| **Floating Liquid Glass UI** | Real OpenGL ES 3.00 GPU backdrop blur, rim refraction, chromatic edge sheen, and Fresnel highlights on the floating bottom navigation capsule (`Chats`, `Groups`, combined `Updates` / `Communities`, `Calls`, centered `Profile`) and floating chat composer bar. Turning **Liquid Glass** off switches both cleanly back to solid capsules. |
| **Smooth Transitions** | Cubic ease-out horizontal slide transitions when opening chats, entering/leaving Archived chats, switching bottom tabs, opening Settings, drilling into Settings subpages, and opening Theme Studio. |
| **Fast Gestures & Multi-Select** | Swipe right on a message to reply with a sliding animation. Long-press (`280 ms`) any message — including deleted messages — to open WhatsApp-style actions, or keep holding and drag vertically to Telegram-style sweep multi-select with smooth edge auto-scroll. |
| **Tree-Structured Settings** | Clean mobile category menu (`Account`, `Appearance`, `Chats`, `Notifications`, `Privacy`, `Transcription`, `Files`, `System`, `About`) that drills into dedicated subpages. Search flattens and filters across every category instantly. |
| **Theme Studio** | Light, dark, system, Liquid Glass, and custom Telegram-style themes with presets, rounded-bubble and outgoing-gradient toggles (working on both rounded and standard bubbles), corner radius slider, HSL/swatch/hex editors, and JSON import/export. |
| **Encrypted Local History** | Chats and messages are stored in a SQLCipher-encrypted database keyed through Android Keystore. Link multiple WhatsApp numbers in one app and switch seamlessly from the `Profile` tab. |
| **Phone-First Controls** | Top `Archived` row above chats, viewport-clamped Emoji/GIF/Sticker & reaction pickers, Android Photo Picker, native message notifications, and desktop-only settings hidden on Android. |

## On-Device Voice Transcription

Voice messages can be transcribed **100% offline** — audio never leaves your device, and transcripts stay strictly in memory (never written unencrypted to disk). Choose and manage your model in **Settings → Transcription**:

| Model | Engine | Approx. download | Recommended device RAM |
|---|---|---|---|
| **Whisper Tiny (Q5_1)** | `whisper.cpp` (GGML) | ~31 MB | **4 GB RAM** (default, fastest) |
| **Qwen3-ASR 0.6B (int8)** | `qwen-asr` (pure Rust, NEON int8) | ~1.88 GB | **6–8 GB RAM** |
| **Qwen3-ASR 1.7B (int8)** | `qwen-asr` (pure Rust, NEON int8) | ~4.7 GB | **12+ GB RAM** |

> No models are bundled or downloaded automatically. You opt in once inside Settings or on a voice message, and can delete downloaded files anytime. *(Requires an arm64-v8a Android device with ARMv8.2-A `dotprod` support for the Qwen3-ASR NEON int8 kernels.)*

## Install

1. Download the latest `arm64-v8a` APK from [Releases](https://github.com/zenXD45/zapfast-for-android/releases/latest) (Android 8.0 or newer).
2. Allow installs from your browser or file manager when prompted.
3. Open ZapFast and link it to your WhatsApp account.

## Link Your Phone

1. Open ZapFast — it displays a QR code.
2. On your phone's WhatsApp, go to **Settings → Linked devices → Link a device** and scan the code, or tap **Link with phone number** and enter the 8-character pairing code.
3. Recent chats sync immediately, and older history loads as you scroll up.

## Build From Source

Prerequisites:
- Rust toolchain with `aarch64-linux-android` target
- `cargo-apk`
- Android SDK & NDK (`ANDROID_HOME`, `ANDROID_NDK_HOME`)
- JDK 17+ (`JAVA_HOME`)

Set the NDK LLVM toolchain environment variables (`CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER`, `CC_aarch64_linux_android`, `CXX_aarch64_linux_android`, `AR_aarch64_linux_android`, `NM_aarch64_linux_android`, `RANLIB_aarch64_linux_android`, `BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android`), then run:

```bash
# Fast incremental debug APK -> target/debug/apk/zapfast-android.apk
./android/build.sh --dev

# Release APK -> target/release/apk/zapfast-android.apk
./android/build.sh
```

Without a release keystore (`~/.android/zapfast-release.keystore`), builds sign automatically with `~/.android/debug.keystore`.

Install directly over ADB:

```bash
adb install -r target/debug/apk/zapfast-android.apk
adb shell am start -n rocks.zapfast/.MainActivity
```

## License

MIT License — see [LICENSE](LICENSE). Built on the open-source ZapFast Rust/egui client architecture and [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust).
