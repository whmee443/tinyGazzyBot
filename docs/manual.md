[← tinyGazzyBot](../README.md) · **English** · [Русский](manual.ru.md)

# Manual installation on a VPS

Run tinyGazzyBot as a systemd service on Debian or Ubuntu. This guide uses the static Linux x86-64 binary from [v0.2.0](https://github.com/whmee443/tinyGazzyBot/releases/tag/v0.2.0). FFmpeg runs separately on the same server.

[Install](#1-prepare-the-server) · [Configure](#3-install-the-service) · [Update](#update-and-roll-back) · [Remove](#remove-the-service) · [Troubleshoot](#troubleshooting)

## 1. Prepare the server

Create a bot with `/newbot` in [@BotFather](https://t.me/BotFather). Keep its token for step 3. Use one running instance per token. The bot uses long polling, so it only needs outbound HTTPS access to Telegram and, for the initial model download, GitHub.

Connect over SSH as a user with `sudo` access. Run the steps in the same shell.

```sh
sudo apt-get update
sudo apt-get install -y --no-install-recommends ca-certificates curl ffmpeg
uname -m
```

If the result is `x86_64`, continue below. For other architectures, see [Build from source](#build-from-source).

## 2. Download and verify the release

```sh
release=https://github.com/whmee443/tinyGazzyBot/releases/download/v0.2.0
binary=tiny-gazzy-bot-linux-x86_64
cd "$(mktemp -d)" &&
curl -fsSLO "$release/$binary" &&
curl -fsSLO "$release/tiny-gazzy-bot.service" &&
curl -fsSLO "$release/env.example" &&
curl -fsSLO "$release/SHA256SUMS" &&
LC_ALL=C sha256sum --check --ignore-missing SHA256SUMS
```

**Check for three `OK` lines** covering the binary, `tiny-gazzy-bot.service` and `env.example`. The [checksum command](https://manpages.debian.org/bookworm/coreutils/sha256sum.1.en.html) compares local files with the release manifest. `--ignore-missing` skips entries for files you did not download. Stop if a check fails or any of the three results is missing.

> Prefer the interactive installer? Run `chmod +x tiny-gazzy-bot-linux-x86_64` and then `sudo ./tiny-gazzy-bot-linux-x86_64 install`. The remaining installation steps are for manual setup.

## 3. Install the service

The following commands keep any existing configuration. A new configuration file is readable and writable only by root.

```sh
sudo install -m 0755 "$binary" /usr/local/bin/tiny-gazzy-bot
sudo install -m 0644 tiny-gazzy-bot.service /etc/systemd/system/
sudo test -e /etc/tiny-gazzy-bot.env || sudo install -m 0600 env.example /etc/tiny-gazzy-bot.env
sudoedit /etc/tiny-gazzy-bot.env
```

Paste the token after `BOT_TOKEN=` in the editor. Keep it out of shell commands, screenshots and commits.

> **Access is public by default.** To restrict requests, uncomment `ALLOWED_USER_IDS` and replace the sample values with the numeric Telegram user IDs you allow, separated by commas. To reopen access, comment out the line. An empty value causes a startup error.

| Setting | Default | Meaning |
| --- | ---: | --- |
| `ASR_THREADS` | 1 | CPU threads for TinyASR, 1–16. The unit limits CPU time to one core. |
| `MAX_SECONDS` | 600 | Maximum recording length in seconds, 1–7200. |
| `JOB_TIMEOUT` | 180 | Seconds allowed for the FFmpeg pipeline, including time spent waiting for recognition, 1–7200. |
| `MODEL_DIR` | `models` | Directory relative to the working directory. With this service, keep it under `/var/lib/tiny-gazzy-bot` so the bot can write to it. |

## 4. Start and test

The first start can take a few minutes. The service downloads about 34 MiB of TinyASR INT4 and Silero VAD weights, then checks the Telegram connection. `systemctl` waits for the bot to report that it is ready.

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now tiny-gazzy-bot
sudo journalctl -u tiny-gazzy-bot -n 40 -f
```

Wait for the bot username to appear in the journal. Press `Ctrl+C` to leave the log viewer. Send `/start` and a short Russian voice message directly to the bot. It should reply with the transcript.

systemd runs the bot under a temporary user and keeps the models in `/var/lib/tiny-gazzy-bot/models` across restarts. The bot verifies their SHA-256 checksums on every start.

## Change settings

Wait for active jobs to finish before restarting or updating. A restart clears the in-memory queue and recent inline results.

```sh
sudoedit /etc/tiny-gazzy-bot.env
sudo systemctl restart tiny-gazzy-bot
sudo systemctl status tiny-gazzy-bot --no-pager
```

## Update and roll back

Repeat step 2 in a fresh directory with the desired release tag. Compare `env.example` with your settings and apply any new options using `sudoedit`. Keep your local `/etc/tiny-gazzy-bot.env`. Back up the current binary and unit before switching versions.

```sh
sudo cp -p /usr/local/bin/tiny-gazzy-bot /usr/local/bin/tiny-gazzy-bot.previous &&
sudo cp -p /etc/systemd/system/tiny-gazzy-bot.service /etc/systemd/system/tiny-gazzy-bot.service.previous &&
sudo systemctl stop tiny-gazzy-bot &&
sudo install -m 0755 "$binary" /usr/local/bin/tiny-gazzy-bot &&
sudo install -m 0644 tiny-gazzy-bot.service /etc/systemd/system/ &&
sudo systemctl daemon-reload &&
sudo systemctl start tiny-gazzy-bot
```

Repeat the voice test. If the new version fails, restore the previous pair and undo any incompatible configuration edits.

```sh
sudo systemctl stop tiny-gazzy-bot &&
sudo cp -p /usr/local/bin/tiny-gazzy-bot.previous /usr/local/bin/tiny-gazzy-bot &&
sudo cp -p /etc/systemd/system/tiny-gazzy-bot.service.previous /etc/systemd/system/tiny-gazzy-bot.service &&
sudo systemctl daemon-reload &&
sudo systemctl start tiny-gazzy-bot
```

## Remove the service

These commands preserve the configuration, model files and any rollback copies. The token remains on the server. Revoke it in @BotFather if you are retiring the bot.

```sh
sudo systemctl disable --now tiny-gazzy-bot &&
sudo rm /etc/systemd/system/tiny-gazzy-bot.service /usr/local/bin/tiny-gazzy-bot &&
sudo systemctl daemon-reload
```

## Build from source

To replace step 2, use a current [stable Rust toolchain](https://rustup.rs/) and build on the target architecture. Run Cargo as your regular user.

```sh
sudo apt-get install -y --no-install-recommends build-essential git
git clone --depth 1 --branch v0.2.0 https://github.com/whmee443/tinyGazzyBot.git
cd tinyGazzyBot
cargo build --release --locked
binary="$PWD/target/release/tiny-gazzy-bot"
cd deploy
```

Continue at [step 3](#3-install-the-service). The service unit and configuration template are in `deploy/`.

## Troubleshooting

Start with `sudo journalctl -u tiny-gazzy-bot -n 60 --no-pager`.

| Symptom | What to check |
| --- | --- |
| Telegram 401 | Recheck `BOT_TOKEN` in the environment file and restart the service. |
| Telegram 409 | Stop any other instance using the token. If you previously used a webhook, disconnect it before polling. |
| Model download or verification fails | Check HTTPS access to `raw.githubusercontent.com`. For a checksum mismatch, stop the service, move only the affected file out of the model directory and start again. |
| No reply | Check your numeric user ID against `ALLOWED_USER_IDS`. Test `/start` in a private chat. |
| Recording rejected | Check the [20 MB download limit](https://core.telegram.org/bots/api#getfile), `MAX_SECONDS` and the audio track. Try sending a shorter audio-only file. |
| Inline suggestions missing | Enable inline mode with `/setinline` in @BotFather. |
