<p align="center">
  <img src="docs/assets/images/logo.svg" alt="ZapFast logo" width="88" height="88">
</p>

<h1 align="center">ZapFast</h1>

<p align="center"><strong>WhatsApp, native and fast.</strong><br>A lightweight WhatsApp app for Linux, macOS, Windows, and Android.</p>

<p align="center">
  <a href="https://zapfast.rocks/download/"><strong>Desktop downloads</strong></a> ·
  <a href="https://github.com/zenXD45/zapfast-for-android/releases/latest"><strong>Android APK</strong></a> ·
  <a href="https://zapfast.rocks/getting-started/">Getting started</a> ·
  <a href="https://zapfast.rocks/using-zapfast/">User guide</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/Built_with-Rust-00a884" alt="Built with Rust"></a>
  <a href="https://zapfast.rocks/download/"><img src="https://img.shields.io/badge/Linux_%C2%B7_macOS_%C2%B7_Windows_%C2%B7_Android-24292f" alt="Linux, macOS, Windows, and Android"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-00a884" alt="MIT license"></a>
</p>

ZapFast is a WhatsApp client written in Rust with
[egui](https://www.egui.rs) and [fastframe](https://fastframe.dev), the
framework behind a family of native apps. It links to your phone as a
companion device through
[whatsapp-rust](https://github.com/oxidezap/whatsapp-rust) and has no browser
engine. It runs on Linux, macOS, Windows, and Android. In our Linux test it
opens in under a second and uses about 200 MB of
idle RAM, against 1.13 GB for WhatsApp Web.
[See the measurements](https://zapfast.rocks/benchmarks/).

The interface is available in English, Chinese (Simplified and Traditional),
Dutch, French, German, Indonesian, Italian, Javanese, Polish, Portuguese
(Brazil and Portugal), Russian, Spanish, Sundanese, and Turkish.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshot-light.png">
  <img src="docs/screenshot.png" alt="ZapFast showing a conversation with an attachment, voice messages, reactions, a quoted reply, and a link preview">
</picture>

<details>
<summary><strong>Watch ZapFast in action</strong></summary>

https://github.com/user-attachments/assets/2bf86b54-45fc-4add-8de7-c426c3cdad9b

</details>

[Features](#your-chats-on-every-device) · [Android](#zapfast-on-android) · [Install](#install) · [Link your phone](#link-your-phone) · [Help](#guides-and-help)

## ZapFast on Android

<p align="center">
  <img src="docs/screenshot-android.png" alt="ZapFast on Android showing a sample conversation with a document, voice messages, reactions, and a link preview" width="300">
</p>

<p align="center"><sub>Sample chats from the built-in demo, not real contacts.</sub></p>

The Android app uses the same interface, protocol client, and
SQLCipher-encrypted archive as the desktop app. The APK is release-signed for
arm64 phones running Android 8.0 or newer.
[Download the latest APK](https://github.com/zenXD45/zapfast-for-android/releases/latest),
allow installs from this source, open it, then link it as a WhatsApp linked
device.

## Your chats, on every device

| Feature | What you can do |
|---|---|
| **Messages** | Send formatted text, replies, edits, reactions, forwards, pictures, files, stickers, GIFs, polls, and voice messages. |
| **Media in the chat** | Play voice messages, videos, round video messages, GIFs, and animated stickers in place. |
| **Your history** | Keep your chats in an encrypted archive on this device, fetch older messages from your phone as you scroll, and export locally saved chat history as text or a ZIP with downloaded attachments. |
| **Several numbers** | Link more than one WhatsApp number and switch between them in one window. |
| **Desktop controls** | Use keyboard shortcuts, select and copy text across messages, and stay linked in the tray with notifications. |
| **Android controls** | Floating liquid-glass bottom bar (`Chats`, `Groups`, combined `Updates` / `Communities`, `Calls`, centered `Profile`), floating transparent liquid-glass chat bar, real native Android `EditText` overlay (visible blinking cursor, selection handles, Copy/Paste toolbar, FUTO Keyboard `Ctrl+A`/`C`/`V`/`X`/`Z`, `Ctrl+A`+Backspace, dynamic auto-grow height up to 6 lines), tree-structured Settings with category subpages, `Archived` row above chats, fast 280 ms long-press menus on messages and chats, swipe-to-reply animation, viewport-clamped Emoji/GIF/Sticker picker, Android Photo Picker, and native message notifications. |
| **On-device transcription** | Transcribe voice messages 100% offline (audio never leaves the device, transcripts stay in memory only). Choose between **Whisper Tiny (Q5_1)** (`~31 MB`, `whisper.cpp`, 4 GB RAM phones), **Qwen3-ASR 0.6B** (`~1.88 GB`, pure-Rust `qwen-asr` NEON int8 engine, 6–8 GB RAM phones), and **Qwen3-ASR 1.7B** (`~4.7 GB`, pure-Rust `qwen-asr` NEON int8 engine, 12+ GB RAM phones / desktop) in **Settings → Transcription**. |
| **Themes & liquid glass** | Light, dark, system, liquid glass shader themes (GPU backdrop blur, rim refraction, chromatic edge, specular sheen), and a Telegram-style Theme Studio with presets, HSL/swatch/hex editors, and JSON import/export. |
| **Privacy** | Hide locked chats behind a code, or the whole window behind an app lock. Android hides desktop-only settings (window chrome, tray/login/updater, folder pickers, zoom, keyboard shortcuts, and desktop device pickers). Nothing goes to a server of ours. |

## Install

On Linux and macOS, run:

```sh
curl -fsSL https://zapfast.rocks/install | sh
```

On Linux it adds Plenty's signed package repository and installs ZapFast,
so it updates with your system; on a Mac it uses Homebrew.

| Platform | Installation |
|---|---|
| **Android** | [Download the arm64 APK](https://github.com/zenXD45/zapfast-for-android/releases/latest) for Android 8.0 or newer. Allow installs from this source, open the APK, then link it as a linked device. |
| **Windows** | Run the installer from the [Download page](https://zapfast.rocks/download/#windows). |
| **Other Linux / macOS** | See [every other way to install](https://zapfast.rocks/download/#if-the-installer-doesnt-work) on the Download page. |
| **From source** | Follow [Getting started](https://zapfast.rocks/getting-started/) for dependencies and commands. |

The Android APK is built from `android/` with
[`android/build.sh`](android/build.sh). Set `ANDROID_HOME`, `ANDROID_NDK_HOME`,
`JAVA_HOME`, and the NDK LLVM toolchain variables (see
[`.github/workflows/upstream.yml`](.github/workflows/upstream.yml)), then run
`./android/build.sh` for a release APK or `./android/build.sh --dev` for a
fast incremental debug APK; without a release keystore it signs with the debug
keystore.

## Link your phone

1. Open ZapFast. It shows a QR code.
2. On your phone, open WhatsApp, then **Settings**, **Linked devices**,
   **Link a device**, and scan the code. Or click **Link with phone number**
   and enter the eight-character code on your phone.
3. Your recent chats arrive from the phone. Older messages follow as you
   scroll up.

The link survives restarts, and your phone does not need to stay online to
read what ZapFast has already stored. See
[Getting started](https://zapfast.rocks/getting-started/) for the full
walkthrough and [How it links](https://zapfast.rocks/how-it-links/) for the
details.

## Guides and help

The complete guide lives at **[zapfast.rocks](https://zapfast.rocks/)**.

| You want to… | Read |
|---|---|
| Know what ZapFast does and does not do yet | [What is ZapFast?](https://zapfast.rocks/what-is-zapfast/) |
| Link your phone or build from source | [Getting started](https://zapfast.rocks/getting-started/) |
| Learn messages, stickers, polls, and shortcuts | [Using ZapFast](https://zapfast.rocks/using-zapfast/) |
| Find settings, stored files, encryption, the app lock, and updates | [Settings and files](https://zapfast.rocks/settings-and-files/) |
| Make your own theme | [Making a theme](https://zapfast.rocks/themes/) |
| Understand what stays on this computer | [How it links](https://zapfast.rocks/how-it-links/) |
| Understand account risk | [Account safety](https://zapfast.rocks/what-is-zapfast/#account-safety) |
| Report a bug or propose a feature | Read [Contributing](CONTRIBUTING.md), then use the [issue forms](https://github.com/crmne/zapfast/issues/new/choose). |

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening an issue or pull
request. To look at the interface without a WhatsApp account, run:

```sh
cargo run --features demo -- --demo
```

[AGENTS.md](AGENTS.md) describes the architecture, [DEMO.md](DEMO.md) the
demo pages, screenshots, and recorded tours, and
[PACKAGING.md](PACKAGING.md) releases and packages.

Native notifications use Fastframe on Linux, macOS and Windows. ZapFast keeps
its account/chat routing, privacy settings, notification limits and sound
previews. Clicks open the announced message; reading a chat withdraws its
tracked notifications. OS permissions and notification presentation still apply.


## More native apps

**Want Spotify just as fast and native?** [Spotifast](https://spotifast.rocks)
is ZapFast's sibling. Both are built on
[fastframe](https://fastframe.dev).

## Acknowledgements

ZapFast uses [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust),
[egui](https://www.egui.rs), [fastframe](https://fastframe.dev), the
[Inter](https://rsms.me/inter/) typeface and Noto Color Emoji (OFL), and
[Lucide](https://lucide.dev) icons (ISC), also used for the chat wallpaper
doodles. The notification sounds are [Pidgin](https://pidgin.im)'s, under the
GPL-2.0 (see `assets/sounds/`).

ZapFast is an unofficial client and is not affiliated with WhatsApp or Meta.
Using an unofficial client may be against WhatsApp's terms of service and
could get an account suspended. Use it at your own risk. WhatsApp is a
trademark of WhatsApp LLC.

Licensed under the [MIT License](LICENSE).

## Star history

<a href="https://www.star-history.com/?repos=crmne%2Fzapfast&amp;type=date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=crmne/zapfast&amp;type=date&amp;theme=dark">
    <img alt="ZapFast GitHub stars over time" src="https://api.star-history.com/chart?repos=crmne/zapfast&amp;type=date">
  </picture>
</a>
