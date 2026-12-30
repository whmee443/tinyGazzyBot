use std::{sync::mpsc, thread, time::Duration};

use crate::{
    Engine, media,
    route::{self, Action, Media, Request, Target},
    telegram::{Api, MAX_BYTES},
};
use anyhow::{Context, Result, ensure};

const MAX_PENDING: usize = 4;
const MAX_PER_USER: usize = 2;
const BUSY: &str = "Сейчас очередь занята. Попробуйте чуть позже.";

pub fn allowlist(value: Option<&str>) -> Result<Vec<i64>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    value
        .split(',')
        .map(|s| {
            let id = s.trim().parse().context("Проверьте ALLOWED_USER_IDS")?;
            ensure!(id > 0, "Telegram user ID должен быть положительным");
            Ok(id)
        })
        .collect()
}

enum Destination {
    Reply(Target),
    EditGuest(String),
}

struct Job {
    user: i64,
    media: Media,
    destination: Destination,
}

impl Job {
    fn execute(self, api: &Api, engine: &mut Engine) -> Result<()> {
        let text = process(api, engine, self.media);
        match self.destination {
            Destination::Reply(target) => api.reply(&target, &text),
            Destination::EditGuest(id) => api.finish_guest(&id, &text),
        }
    }
}

fn duration_error(max_secs: u64) -> String {
    format!("Запись длиннее {max_secs} с. Пришлите её по частям.")
}

fn process(api: &Api, engine: &mut Engine, media: Media) -> String {
    let file = match api.download(&media.file_id) {
        Ok(file) => file,
        Err(err) => {
            eprintln!("Не удалось скачать запись. {err}");
            return "Не удалось получить запись из Telegram. Пришлите файл до 20 МБ в личку."
                .into();
        }
    };
    match engine.transcribe(file.path()) {
        Ok(text) if text.trim().is_empty() => "Не удалось разобрать речь.".into(),
        Ok(text) => text,
        Err(err) if err.is::<media::TooLong>() => duration_error(engine.max_secs),
        Err(err) => {
            eprintln!("Ошибка обработки. {err}");
            "Не удалось обработать запись. Проверьте, есть ли звуковая дорожка, или пришлите короткий фрагмент.".into()
        }
    }
}

struct Queue {
    pending: Vec<i64>,
    send: mpsc::SyncSender<Job>,
    done: mpsc::Receiver<i64>,
    max_secs: u64,
}

impl Queue {
    fn schedule(&mut self, api: &Api, request: Request) -> Result<()> {
        let Request {
            target,
            user_id,
            action,
        } = request;
        let media = match action {
            Action::Text(text) => return api.reply(&target, &text),
            Action::Transcribe(media) => media,
        };
        if media.size.is_some_and(|size| size > MAX_BYTES) {
            return api.reply(
                &target,
                "Файл больше 20 МБ. Сожмите его или пришлите только звук.",
            );
        }
        if media.duration.is_some_and(|n| n > self.max_secs) {
            return api.reply(&target, &duration_error(self.max_secs));
        }

        // Keep only IDs in the queue. Download media after the worker becomes free.
        for user in self.done.try_iter() {
            if let Some(i) = self.pending.iter().position(|&id| id == user) {
                self.pending.swap_remove(i);
            }
        }
        if self.pending.len() >= MAX_PENDING
            || self.pending.iter().filter(|&&id| id == user_id).count() >= MAX_PER_USER
        {
            return api.reply(&target, BUSY);
        }

        // Guest queries allow one answer. Acknowledge now, then edit that one message.
        let destination = match target {
            Target::Guest(query) => Destination::EditGuest(api.guest(&query, "Расшифровываю…")?),
            chat => Destination::Reply(chat),
        };
        self.send
            .send(Job {
                user: user_id,
                media,
                destination,
            })
            .map_err(|_| anyhow::anyhow!("Обработчик остановлен"))?;
        self.pending.push(user_id);
        Ok(())
    }
}

fn poll(api: Api, username: String, allowed: Vec<i64>, mut queue: Queue) {
    let mut offset = 0;
    let mut delay = 1;
    loop {
        let updates = match api.updates(offset) {
            Ok(items) => items,
            Err(error) => {
                eprintln!("{error}");
                thread::sleep(Duration::from_secs(delay));
                delay = (delay * 2).min(60);
                continue;
            }
        };
        delay = 1;
        for update in updates {
            let Some(id) = update["update_id"].as_i64() else {
                continue;
            };
            offset = id + 1;
            let Some(request) = route::route(&update, &username) else {
                continue;
            };
            if !allowed.is_empty() && !allowed.contains(&request.user_id) {
                continue;
            }
            if let Err(error) = queue.schedule(&api, request) {
                eprintln!("Ошибка постановки в очередь. {error}");
            }
        }
    }
}

pub fn run(api: Api, mut engine: Engine, allowed: Vec<i64>) -> Result<()> {
    let username = api.identify()?;
    eprintln!("tinyGazzyBot запущен как @{username}. TinyASR INT4, русский язык.");
    let (send, jobs) = mpsc::sync_channel(MAX_PENDING);
    let (finished, done) = mpsc::channel();
    let queue = Queue {
        pending: Vec::new(),
        send,
        done,
        max_secs: engine.max_secs,
    };
    let listener = api.clone();
    thread::Builder::new()
        .name("telegram".into())
        .spawn(move || {
            poll(listener, username, allowed, queue);
        })?;
    for job in jobs {
        let user = job.user;
        if let Err(error) = job.execute(&api, &mut engine) {
            eprintln!("Не удалось отправить ответ. {error}");
        }
        finished.send(user)?;
    }
    anyhow::bail!("Приём сообщений остановился")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_allowlist_does_not_open_access() {
        assert!(allowlist(None).unwrap().is_empty());
        assert_eq!(allowlist(Some("1, 20000000000")).unwrap(), [1, 20000000000]);
        for bad in ["", "4,", "bot", "-1", "0"] {
            assert!(allowlist(Some(bad)).is_err());
        }
    }
}

#[cfg(test)]
mod integration;
