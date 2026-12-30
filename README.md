<div align="center">

# ▂▅█▃▆▂ &nbsp; tinyGazzyBot

**Turn Russian voice messages and videos into Telegram replies on your own VPS.**

Rust &nbsp; · &nbsp; Telegram TinyASR INT4 &nbsp; · &nbsp; CPU only &nbsp; · &nbsp; FFmpeg

**English** · [Русский](README.ru.md) &nbsp; / &nbsp; [Download v0.2.0](https://github.com/whmee443/tinyGazzyBot/releases/tag/v0.2.0) · [Manual setup](docs/manual.md) · [Roadmap](ROADMAP.md)

</div>

Send the bot a voice note, round video, audio file or video with sound. FFmpeg extracts the first audio track, and TinyASR transcribes it locally in Russian. The bot sends the text back in Telegram. It needs one CPU thread by default and connects over outbound HTTPS.

## Install on a VPS

Use a fresh **Debian or Ubuntu x86-64** server with systemd, `curl`, CA certificates and `sudo`. Create a bot with `/newbot` in [@BotFather](https://t.me/BotFather). Stop any copy running on Windows or another server before moving the same token.

Run this in an interactive SSH terminal. It downloads the [Linux binary](https://github.com/whmee443/tinyGazzyBot/releases/download/v0.2.0/tiny-gazzy-bot-linux-x86_64) and verifies its SHA-256 checksum before starting the wizard.

```sh
release=https://github.com/whmee443/tinyGazzyBot/releases/download/v0.2.0
binary=tiny-gazzy-bot-linux-x86_64
cd "$(mktemp -d)" &&
curl -fsSLO "$release/$binary" &&
curl -fsSLO "$release/SHA256SUMS" &&
sha256sum --check --ignore-missing SHA256SUMS &&
chmod +x "$binary" &&
sudo "./$binary" install
```

**Just looking?** Replace the final line with `"./$binary" install --preview`. The demo needs no token, root access or network connection once downloaded.

<p align="center"><img src="docs/setup.png" width="740" alt="Terminal wizard with a demo token, an allowed Telegram user ID, a ten-minute limit and one thread"></p>

1. Choose **English** or **Русский**. Use `Enter` to advance and `Esc` to cancel.
2. Paste the token into the masked field. Enter your numeric Telegram user ID to keep the bot private. **An empty access list lets anyone use the bot.** Separate multiple IDs with commas.
3. Keep 600 seconds and one thread for a small VPS. Review the settings, then press `→` and `Enter` to install.
4. Open the link printed when the service is ready. Send `/start` and a short Russian voice note. Expect a text reply.

After confirmation, the installer checks the token and looks for an existing webhook. It installs missing FFmpeg and certificates via apt, saves the token in `/etc/tiny-gazzy-bot.env` with mode `0600` and enables the systemd service. First startup downloads and verifies about 34 MiB of model weights. The wizard waits for the first successful Telegram update request.

**Existing installation?** The wizard leaves existing files intact. See [settings](docs/manual.md#change-settings), [updates and rollback](docs/manual.md#update-and-roll-back) or [troubleshooting](docs/manual.md#troubleshooting). For another CPU architecture, [build from source](docs/manual.md#build-from-source).

## Use in Telegram

Replace `tinyGazzyBot` with your bot's username.

| Chat | Action |
| --- | --- |
| With the bot | Send or forward a recording. Audio and video documents work too. |
| Group with the bot | Reply to the recording with `/asr@tinyGazzyBot`. Alternatively, type `@tinyGazzyBot descript` in the reply and choose **Расшифровать запись**. Everyone in the group can read the reply. |
| Private conversation with another person | Forward the recording to the bot first. Return to the conversation, type `@tinyGazzyBot descript` and choose **Отправить последнюю расшифровку** to share the result. |

An [inline query](https://core.telegram.org/bots/api#inlinequery) carries no recording from your private reply. Only you can select your last successful private transcript for up to five minutes. Telegram sends it to the conversation when you choose the result. The bot tries to enable inline mode on startup. If suggestions are unavailable, use `/setinline` in @BotFather.

## On a small server

| Resource | Default |
| --- | --- |
| Input | Up to [20 MB](https://core.telegram.org/bots/api#getfile) per download and 10 minutes per recording |
| Recognition | One worker, one INT4 model in memory, one CPU thread |
| Service limits | 320 MiB of RAM and one CPU core of time, including FFmpeg |
| Queue | Four requests including the active one, up to two per sender |
| Storage | Verified models under `/var/lib/tiny-gazzy-bot/models`. No database. |

FFmpeg streams 16 kHz mono audio to the recognizer. A temporary copy of the input lets FFmpeg seek through video containers. The bot removes it after processing and keeps transcript text out of logs. Telegram retains messages. The private inline cache holds up to 32 results of at most 64 KiB each in RAM. Restarting clears the cache and queue.

<details>
<summary>Model, measurements and test commands</summary>

The [pinned model files](https://github.com/dkaraush/tinyasr/tree/c2e03f26442ab2e4b9e14c3919a85eede2f86d84/models) are `en-ru-uk.tzf` and `silero_vad.onnx`. Recognition is fixed to `ru`. See the [vendored engine and license](vendor/README.md).

A local test on a Ryzen 5 7500F under WSL2, pinned to one logical CPU, took 1.98 seconds for 60 seconds of speech and 17.79 seconds for 599 seconds. The longer run peaked at about 106.5 MiB combined RSS, sampled every 100 ms. The test used the Linux musl build, FFmpeg 8.1.4 and a looped [Russian sample](https://huggingface.co/rhasspy/piper-voices/tree/main/ru/ru_RU/irina/medium/samples) in Ogg Opus. Times include CLI startup and local model verification. VPS results will vary. Power consumption was not measured.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked --release -- download
cargo test --release --locked -- --include-ignored
```

The final suite uses a mock Telegram API, real FFmpeg and local weights. It defaults to silence. Set `TEST_AUDIO` to a recording path and `TEST_PHRASE` to an expected substring to test speech. No bot token is required.

</details>

## Run locally

Install stable Rust, a C toolchain and FFmpeg. Run from the repository root. The first command builds the bot, the next downloads the weights and the last transcribes a local file without contacting Telegram.

```sh
cargo build --release --locked
./target/release/tiny-gazzy-bot download
./target/release/tiny-gazzy-bot transcribe example.ogg
```

On Windows, put `ffmpeg.exe` on `PATH` or next to the executable. If `BOT_TOKEN` is unset, the bot reads `bot.token` next to the executable. Keep this one-line plaintext file private. Run `.\target\release\tiny-gazzy-bot.exe` in PowerShell and stop it with `Ctrl+C`. The installer targets Linux.
