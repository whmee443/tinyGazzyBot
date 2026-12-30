mod ui;

use std::{
    fs::{self, File, Permissions},
    io::{self, Read, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};
use tempfile::NamedTempFile;

use crate::{bot, telegram::Api};
use ui::Setup;

const BIN: &str = "/usr/local/bin/tiny-gazzy-bot";
const CONFIG: &str = "/etc/tiny-gazzy-bot.env";
const UNIT: &str = "/etc/systemd/system/tiny-gazzy-bot.service";
const SERVICE: &str = "tiny-gazzy-bot.service";
const APT: &str = "/usr/bin/apt-get";
const SYSTEMCTL: &str = "/usr/bin/systemctl";
const UNIT_TEXT: &str = include_str!("../deploy/tiny-gazzy-bot.service");

fn check_host() -> Result<()> {
    ensure!(
        rustix::process::geteuid().is_root(),
        "Use sudo for installation or try install --preview / Для установки нужен sudo. Демо доступно через install --preview"
    );
    ensure!(
        Path::new("/etc/debian_version").is_file()
            && Path::new("/run/systemd/system").is_dir()
            && Path::new(APT).is_file()
            && Path::new(SYSTEMCTL).is_file(),
        "Requires Debian or Ubuntu with systemd / Нужна Debian или Ubuntu с systemd"
    );
    for path in [BIN, CONFIG, UNIT] {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e).context(path),
            Ok(_) => anyhow::bail!(
                "{path} already exists. Follow the manual update guide. / Файл уже есть. См. инструкцию по обновлению."
            ),
        }
    }
    Ok(())
}

fn config(setup: &Setup) -> Result<(Api, String)> {
    let api = Api::new(&setup.token)?;
    let users = bot::allowlist((!setup.users.is_empty()).then_some(&setup.users))?;
    ensure!(
        (1..=16).contains(&setup.threads) && (1..=7200).contains(&setup.seconds),
        "Invalid limits"
    );
    let mut env = format!(
        "BOT_TOKEN={}\nASR_THREADS={}\nMAX_SECONDS={}\nJOB_TIMEOUT=180\n",
        setup.token, setup.threads, setup.seconds
    );
    if !users.is_empty() {
        let ids = users
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        env.push_str(&format!("ALLOWED_USER_IDS={ids}\n"));
    }
    Ok((api, env))
}

// Write in the destination directory. Never follow or replace an existing entry.
fn create(path: &Path, mut source: impl Read, mode: u32) -> Result<()> {
    let mut tmp = NamedTempFile::new_in(path.parent().context("Missing parent")?)?;
    io::copy(&mut source, &mut tmp)?;
    tmp.as_file()
        .set_permissions(Permissions::from_mode(mode))?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

fn write_files([bin, config, unit]: [&Path; 3], exe: impl Read, env: &str) -> Result<()> {
    create(bin, exe, 0o755).with_context(|| bin.display().to_string())?;
    if let Err(e) = create(config, env.as_bytes(), 0o600) {
        let _ = fs::remove_file(bin);
        return Err(e).with_context(|| config.display().to_string());
    }
    if let Err(e) = create(unit, UNIT_TEXT.replace('\r', "").as_bytes(), 0o644) {
        let _ = fs::remove_file(config);
        let _ = fs::remove_file(bin);
        return Err(e).with_context(|| unit.display().to_string());
    }
    Ok(())
}

fn run_command(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env_remove("BOT_TOKEN")
        .env("DEBIAN_FRONTEND", "noninteractive")
        .args(args)
        .stdin(Stdio::null())
        .status()
        .with_context(|| program.to_owned())?;
    ensure!(status.success(), "{program} {} ({status})", args.join(" "));
    Ok(())
}

fn dependencies() -> Result<()> {
    if !Path::new("/usr/bin/ffmpeg").is_file()
        || !Path::new("/etc/ssl/certs/ca-certificates.crt").is_file()
    {
        run_command(APT, &["-q", "update"])?;
        run_command(
            APT,
            &[
                "-q",
                "install",
                "-y",
                "--no-install-recommends",
                "ffmpeg",
                "ca-certificates",
            ],
        )?;
    }
    Ok(())
}

fn start() -> Result<()> {
    run_command(SYSTEMCTL, &["daemon-reload"])?;
    run_command(SYSTEMCTL, &["enable", "--now", SERVICE])?;
    run_command(SYSTEMCTL, &["is-active", "--quiet", SERVICE])
}

pub fn run(preview: bool) -> Result<()> {
    if !preview {
        check_host()?;
    }
    let Some(setup) = ui::wizard(preview)? else {
        println!("Cancelled / Установка отменена");
        return Ok(());
    };
    let tr = |en, ru| setup.lang.pick(en, ru);
    if preview {
        println!(
            "{}",
            tr(
                "Preview complete. No changes were made.",
                "Демо завершено. Ничего не изменилось."
            )
        );
        return Ok(());
    }

    let step = |n: u8, message: &str| {
        println!("\n\x1b[38;5;80m  {n}/4  ◆\x1b[0m  {message}");
        let _ = io::stdout().flush();
    };
    step(
        1,
        tr(
            "Checking Telegram token and webhook",
            "Проверяем токен Telegram и webhook",
        ),
    );
    let (api, env) = config(&setup)?;
    let name = api.check_install().context(tr(
        "Telegram check failed. No changes made.",
        "Проверка Telegram не прошла. Изменений нет.",
    ))?;

    step(
        2,
        tr(
            "Checking FFmpeg and certificates",
            "Проверяем FFmpeg и сертификаты",
        ),
    );
    dependencies()?;
    step(
        3,
        tr(
            "Installing the bot, settings and service",
            "Устанавливаем бота, конфигурацию и службу",
        ),
    );
    fs::create_dir_all("/usr/local/bin")?;
    write_files(
        [Path::new(BIN), Path::new(CONFIG), Path::new(UNIT)],
        File::open("/proc/self/exe")?,
        &env,
    )?;

    step(
        4,
        tr(
            "Starting systemd service · 34 MiB of models on first run",
            "Запускаем службу systemd · при первом старте загрузится 34 МиБ весов",
        ),
    );
    start().context(tr(
        "Files installed. Check sudo journalctl -u tiny-gazzy-bot -n 40 and follow the manual startup guide.",
        "Файлы установлены. Проверьте sudo journalctl -u tiny-gazzy-bot -n 40 и шаг запуска в руководстве.",
    ))?;
    println!(
        "\n\x1b[38;5;80m  ✓  {}\x1b[0m  https://t.me/{name}\n     {}\n",
        tr("Ready", "Готово"),
        tr(
            "Send a Russian voice message to test.",
            "Отправьте боту голосовое на русском для проверки."
        )
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn settings_do_not_inject_environment_variables() -> Result<()> {
        let mut setup = Setup {
            lang: ui::Language::English,
            token: "1:dummy".into(),
            users: "123, 456".into(),
            seconds: 600,
            threads: 1,
        };
        let (_, text) = config(&setup)?;
        assert_eq!(
            text,
            "BOT_TOKEN=1:dummy\nASR_THREADS=1\nMAX_SECONDS=600\nJOB_TIMEOUT=180\nALLOWED_USER_IDS=123,456\n"
        );
        setup.users.clear();
        assert!(!config(&setup)?.1.contains("ALLOWED_USER_IDS"));
        setup.users = "123\nMAX_SECONDS=1".into();
        assert!(config(&setup).is_err());
        setup.users.clear();
        setup.token.push_str("\nOTHER=value");
        assert!(config(&setup).is_err());
        Ok(())
    }

    #[test]
    fn existing_files_and_symlinks_are_preserved_on_failure() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bin = dir.path().join("bin");
        let env = dir.path().join("env");
        let service = dir.path().join("service");
        let paths = [bin.as_path(), env.as_path(), service.as_path()];
        let dummy = b"dummy".as_slice();
        fs::write(&service, "keep")?;
        assert!(write_files(paths, dummy, "settings").is_err());
        assert_eq!(fs::read_to_string(&service)?, "keep");
        assert!(!bin.exists() && !env.exists());
        symlink(&service, &env)?;
        assert!(write_files(paths, dummy, "settings").is_err());
        assert!(env.is_symlink() && !bin.exists());
        assert_eq!(fs::read_to_string(&service)?, "keep");
        fs::remove_file(&env)?;
        fs::remove_file(&service)?;
        write_files(paths, dummy, "settings")?;
        assert_eq!(fs::read(&bin)?, dummy);
        assert_eq!(fs::read_to_string(&env)?, "settings");
        assert!(fs::read_to_string(&service)?.contains("Type=notify\n"));
        for (path, mode) in paths.into_iter().zip([0o755, 0o600, 0o644]) {
            assert_eq!(path.metadata()?.permissions().mode() & 0o777, mode);
        }
        assert!(write_files(paths, dummy, "replaced").is_err());
        assert_eq!(fs::read_to_string(env)?, "settings");
        Ok(())
    }
}
