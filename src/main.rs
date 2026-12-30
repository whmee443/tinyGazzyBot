mod asr;
mod bot;
#[cfg(target_os = "linux")]
mod install;
mod media;
mod route;
mod telegram;
mod weights;

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use asr::Asr;

const USAGE: &str = "tinyGazzyBot
  tiny-gazzy-bot                  Run with BOT_TOKEN
  tiny-gazzy-bot download         Download and verify TinyASR INT4
  tiny-gazzy-bot transcribe FILE  Transcribe a recording offline
  tiny-gazzy-bot install          Set up a Debian or Ubuntu VPS (Linux)
  tiny-gazzy-bot install --preview  Try the setup wizard without making changes (Linux)";

fn number(name: &str, default: u64, max: u64) -> Result<u64> {
    let n = match env::var(name) {
        Ok(value) => value
            .parse()
            .with_context(|| format!("Некорректное значение {name}"))?,
        Err(env::VarError::NotPresent) => default,
        Err(err) => return Err(err.into()),
    };
    ensure!((1..=max).contains(&n), "{name} должно быть от 1 до {max}");
    Ok(n)
}

struct Engine {
    asr: Asr,
    max_secs: u64,
    timeout: Duration,
}

impl Engine {
    fn open(dir: &Path) -> Result<Self> {
        let threads = number("ASR_THREADS", 1, 16)? as usize;
        let max_secs = number("MAX_SECONDS", 600, 7200)?;
        let timeout = Duration::from_secs(number("JOB_TIMEOUT", 180, 7200)?);
        let status = Command::new("ffmpeg")
            .arg("-version")
            .env_remove("BOT_TOKEN")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("Установите FFmpeg и добавьте его в PATH")?;
        ensure!(status.success(), "ffmpeg -version завершился с ошибкой");
        let model = weights::prepare(dir)?;
        let asr = Asr::load(&model, threads)?;
        Ok(Self {
            asr,
            max_secs,
            timeout,
        })
    }

    fn transcribe(&mut self, file: &Path) -> Result<String> {
        media::decode(file, self.max_secs, self.timeout, |pcm| {
            self.asr.transcribe(pcm)
        })
    }
}

fn bot_token() -> Result<String> {
    match env::var("BOT_TOKEN") {
        Ok(token) => Ok(token),
        #[cfg(windows)]
        Err(env::VarError::NotPresent) => {
            let path = env::current_exe()?.with_file_name("bot.token");
            let text = std::fs::read_to_string(&path).with_context(|| {
                format!("Задайте BOT_TOKEN или сохраните токен в {}", path.display())
            })?;
            Ok(text.trim_start_matches('\u{feff}').to_owned())
        }
        Err(err) => Err(err).context("Задайте BOT_TOKEN в окружении"),
    }
}

fn main() -> Result<()> {
    // The small ring backend supports conventional TLS 1.2/1.3, without hybrid PQ groups.
    #[allow(deprecated)]
    rustls::crypto::ring::default_provider()
        .install_default()
        .map_err(|_| anyhow::anyhow!("TLS unavailable"))?;
    let dir = env::var_os("MODEL_DIR").map_or_else(|| PathBuf::from("models"), PathBuf::from);
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        #[cfg(target_os = "linux")]
        [key] if key == "install" => install::run(false)?,
        #[cfg(target_os = "linux")]
        [key, option] if key == "install" && option == "--preview" => install::run(true)?,
        [key] if key == "--version" || key == "-V" => {
            println!("tinyGazzyBot {}", env!("CARGO_PKG_VERSION"))
        }
        [] => {
            let token = bot_token()?;
            let api = telegram::Api::new(token.trim())?;
            let allowed = match env::var("ALLOWED_USER_IDS") {
                Ok(value) => Some(value),
                Err(env::VarError::NotPresent) => None,
                Err(err) => return Err(err.into()),
            };
            let users = bot::allowlist(allowed.as_deref())?;
            bot::run(api, Engine::open(&dir)?, users)?;
        }
        [key] if key == "download" => {
            let path = weights::prepare(&dir)?;
            println!("TinyASR INT4 и Silero VAD проверены ({})", path.display());
        }
        [key, file] if key == "transcribe" => {
            let path = Path::new(file);
            ensure!(path.is_file(), "Файл не найден");
            let text = Engine::open(&dir)?.transcribe(path)?;
            println!("{}", text.trim());
        }
        [key] if key == "--help" || key == "-h" => println!("{USAGE}"),
        _ => bail!("{USAGE}"),
    }
    Ok(())
}
