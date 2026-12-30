[← tinyGazzyBot](../README.ru.md) · [English](manual.md) · **Русский**

# Ручная установка на VPS

Это руководство поможет запустить tinyGazzyBot как службу systemd в Debian или Ubuntu. Понадобятся статический исполняемый файл для Linux x86-64 из [релиза v0.2.0](https://github.com/whmee443/tinyGazzyBot/releases/tag/v0.2.0) и системный FFmpeg.

[Установка](#1-подготовьте-сервер) · [Настройка](#3-установите-службу) · [Обновление](#обновление-и-откат) · [Удаление](#удаление-службы) · [Решение проблем](#решение-проблем)

## 1. Подготовьте сервер

Создайте бота командой `/newbot` в [@BotFather](https://t.me/BotFather). Сохраните токен до шага 3. С одним токеном запускайте только один экземпляр бота. Бот сам запрашивает обновления у Telegram, поэтому открывать входящий порт не нужно. Разрешите исходящие HTTPS-соединения с Telegram и на время загрузки моделей с GitHub.

Подключитесь по SSH под пользователем с правами `sudo`. Выполняйте команды в одном сеансе.

```sh
sudo apt-get update
sudo apt-get install -y --no-install-recommends ca-certificates curl ffmpeg
uname -m
```

Если команда вывела `x86_64`, переходите к следующему шагу. Для другой архитектуры выберите [сборку из исходников](#сборка-из-исходников).

## 2. Скачайте и проверьте файлы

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

**Дождитесь трёх строк с `OK`** для исполняемого файла, `tiny-gazzy-bot.service` и `env.example`. Команда [sha256sum](https://manpages.debian.org/bookworm/coreutils/sha256sum.1.en.html) сверяет контрольные суммы с файлом из релиза. Флаг `--ignore-missing` пропускает файлы, которые вы не скачивали. Если проверка завершилась ошибкой или одной из трёх строк нет, остановите установку.

> Для установки через интерактивное меню выполните `chmod +x tiny-gazzy-bot-linux-x86_64`, затем `sudo ./tiny-gazzy-bot-linux-x86_64 install`. Дальнейшие шаги установки нужны только при ручной настройке.

## 3. Установите службу

Команды сохранят существующие настройки. Если файла настроек ещё нет, его создадут с правами на чтение и запись только для root.

```sh
sudo install -m 0755 "$binary" /usr/local/bin/tiny-gazzy-bot
sudo install -m 0644 tiny-gazzy-bot.service /etc/systemd/system/
sudo test -e /etc/tiny-gazzy-bot.env || sudo install -m 0600 env.example /etc/tiny-gazzy-bot.env
sudoedit /etc/tiny-gazzy-bot.env
```

В открывшемся редакторе вставьте токен после `BOT_TOKEN=`. Не указывайте токен в командах, не публикуйте его на скриншотах и не добавляйте в репозиторий.

> **По умолчанию бот доступен всем.** Чтобы ограничить доступ, раскомментируйте `ALLOWED_USER_IDS` и замените пример на числовые Telegram ID пользователей через запятую. Чтобы снова открыть доступ, закомментируйте строку. С пустым значением бот не запустится.

| Параметр | По умолчанию | Назначение |
| --- | ---: | --- |
| `ASR_THREADS` | 1 | Число потоков TinyASR, от 1 до 16. Служба ограничена мощностью одного ядра. |
| `MAX_SECONDS` | 600 | Максимальная длительность записи в секундах, от 1 до 7200. |
| `JOB_TIMEOUT` | 180 | Время работы FFmpeg в секундах с учётом ожидания распознавания, от 1 до 7200. |
| `MODEL_DIR` | `models` | Путь к весам относительно рабочей папки. Для записи из службы используйте каталог внутри `/var/lib/tiny-gazzy-bot`. |

## 4. Запустите и проверьте бота

Первый запуск может занять несколько минут. Служба скачает около 34 МиБ весов TinyASR INT4 и Silero VAD и проверит соединение с Telegram. Команда `systemctl` дождётся сигнала готовности от бота.

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now tiny-gazzy-bot
sudo journalctl -u tiny-gazzy-bot -n 40 -f
```

Дождитесь имени бота в журнале. Нажмите `Ctrl+C`, чтобы закрыть просмотр журнала. Отправьте боту в личку `/start`, а затем короткое голосовое на русском языке. В ответ должна прийти расшифровка.

systemd запускает бота от временного пользователя. Файлы моделей остаются в `/var/lib/tiny-gazzy-bot/models` между перезапусками. При каждом запуске бот проверяет их контрольные суммы SHA-256.

## Изменение настроек

Перед перезапуском или обновлением дождитесь завершения заданий. При перезапуске очищаются очередь и недавние расшифровки для inline-режима.

```sh
sudoedit /etc/tiny-gazzy-bot.env
sudo systemctl restart tiny-gazzy-bot
sudo systemctl status tiny-gazzy-bot --no-pager
```

## Обновление и откат

Повторите шаг 2 в новой папке с тегом нужного релиза. Сравните `env.example` со своими настройками и при необходимости добавьте новые параметры через `sudoedit`. Сохраните свой файл `/etc/tiny-gazzy-bot.env`. Перед заменой сделайте копии программы и файла службы.

```sh
sudo cp -p /usr/local/bin/tiny-gazzy-bot /usr/local/bin/tiny-gazzy-bot.previous &&
sudo cp -p /etc/systemd/system/tiny-gazzy-bot.service /etc/systemd/system/tiny-gazzy-bot.service.previous &&
sudo systemctl stop tiny-gazzy-bot &&
sudo install -m 0755 "$binary" /usr/local/bin/tiny-gazzy-bot &&
sudo install -m 0644 tiny-gazzy-bot.service /etc/systemd/system/ &&
sudo systemctl daemon-reload &&
sudo systemctl start tiny-gazzy-bot
```

Снова отправьте голосовое. Если новая версия не работает, верните предыдущие файлы и отмените несовместимые изменения настроек.

```sh
sudo systemctl stop tiny-gazzy-bot &&
sudo cp -p /usr/local/bin/tiny-gazzy-bot.previous /usr/local/bin/tiny-gazzy-bot &&
sudo cp -p /etc/systemd/system/tiny-gazzy-bot.service.previous /etc/systemd/system/tiny-gazzy-bot.service &&
sudo systemctl daemon-reload &&
sudo systemctl start tiny-gazzy-bot
```

## Удаление службы

Команды сохранят настройки, модели и резервные копии для отката. Токен останется на сервере. Если закрываете бота навсегда, отзовите токен в @BotFather.

```sh
sudo systemctl disable --now tiny-gazzy-bot &&
sudo rm /etc/systemd/system/tiny-gazzy-bot.service /usr/local/bin/tiny-gazzy-bot &&
sudo systemctl daemon-reload
```

## Сборка из исходников

Вместо шага 2 установите актуальную [стабильную версию Rust](https://rustup.rs/) и соберите программу на машине с той же архитектурой, что у сервера. Запускайте Cargo от обычного пользователя.

```sh
sudo apt-get install -y --no-install-recommends build-essential git
git clone --depth 1 --branch v0.2.0 https://github.com/whmee443/tinyGazzyBot.git
cd tinyGazzyBot
cargo build --release --locked
binary="$PWD/target/release/tiny-gazzy-bot"
cd deploy
```

Перейдите к [шагу 3](#3-установите-службу). В каталоге `deploy/` уже есть файл службы и шаблон настроек.

## Решение проблем

Сначала посмотрите журнал командой `sudo journalctl -u tiny-gazzy-bot -n 60 --no-pager`.

| Проблема | Что проверить |
| --- | --- |
| Telegram 401 | Проверьте `BOT_TOKEN` в файле настроек и перезапустите службу. |
| Telegram 409 | Остановите другие экземпляры с тем же токеном. Если раньше использовали webhook, отключите его перед запуском. |
| Ошибка загрузки или проверки модели | Проверьте доступ по HTTPS к `raw.githubusercontent.com`. Если не совпала контрольная сумма, остановите службу, перенесите из каталога моделей только повреждённый файл и снова запустите службу. |
| Бот не отвечает | Проверьте свой числовой ID в `ALLOWED_USER_IDS`. Отправьте `/start` в личку бота. |
| Бот отклоняет запись | Проверьте [лимит скачивания в 20 МБ](https://core.telegram.org/bots/api#getfile), `MAX_SECONDS` и наличие звуковой дорожки. Попробуйте отправить короткий фрагмент без видео. |
| Нет inline-подсказок | Включите inline-режим командой `/setinline` в @BotFather. |
