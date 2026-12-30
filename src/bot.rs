mod inline;

use inline::Recent;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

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

struct Job {
    user: i64,
    media: Media,
    target: Target,
}

struct Finished {
    user: i64,
    private_text: Option<String>,
    at: Instant,
}

impl Job {
    fn execute(self, api: &Api, engine: &mut Engine) -> Finished {
        let result = process(api, engine, self.media);
        let text = match &result {
            Ok(text) | Err(text) => text,
        };
        let sent = api.reply(&self.target, text);
        let private_text = if let Err(error) = sent {
            eprintln!("Не удалось отправить ответ. {error}");
            None
        } else if self.target.chat_id == self.user {
            result.ok()
        } else {
            None
        };
        Finished {
            user: self.user,
            private_text,
            at: Instant::now(),
        }
    }
}

fn duration_error(max_secs: u64) -> String {
    format!("Запись длиннее {max_secs} с. Пришлите её по частям.")
}

fn process(api: &Api, engine: &mut Engine, media: Media) -> Result<String, String> {
    let file = match api.download(&media.file_id) {
        Ok(file) => file,
        Err(err) => {
            eprintln!("Не удалось скачать запись. {err}");
            return Err(
                "Не удалось получить запись из Telegram. Пришлите файл до 20 МБ в личку.".into(),
            );
        }
    };
    match engine.transcribe(file.path()) {
        Ok(text) if text.trim().is_empty() => Err("Не удалось разобрать речь.".into()),
        Ok(text) => Ok(text),
        Err(err) if err.is::<media::TooLong>() => Err(duration_error(engine.max_secs)),
        Err(err) => {
            eprintln!("Ошибка обработки. {err}");
            Err("Не удалось обработать запись. Проверьте, есть ли звуковая дорожка, или пришлите короткий фрагмент.".into())
        }
    }
}

struct Queue {
    pending: Vec<i64>,
    send: mpsc::SyncSender<Job>,
    done: mpsc::Receiver<Finished>,
    recent: Recent,
    max_secs: u64,
}

impl Queue {
    fn collect(&mut self) {
        for job in self.done.try_iter() {
            if let Some(i) = self.pending.iter().position(|&id| id == job.user) {
                self.pending.swap_remove(i);
            }
            if let Some(text) = job.private_text {
                self.recent.insert(job.user, text, job.at);
            }
        }
        self.recent.expire(Instant::now());
    }

    fn dispatch(
        &mut self,
        api: &Api,
        update: &serde_json::Value,
        username: &str,
        allowed: &[i64],
    ) -> Result<()> {
        self.collect();
        if let Some(query) = update.get("inline_query") {
            if let Some(body) = self.recent.answer(query, username, allowed) {
                api.answer_inline(body)?;
            }
        } else if let Some(request) = route::route(update, username)
            && (allowed.is_empty() || allowed.contains(&request.user_id))
        {
            self.schedule(api, request)?;
        }
        Ok(())
    }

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
        if self.pending.len() >= MAX_PENDING
            || self.pending.iter().filter(|&&id| id == user_id).count() >= MAX_PER_USER
        {
            return api.reply(&target, BUSY);
        }

        if target.chat_id == user_id {
            self.recent.remove(user_id);
        }
        self.send
            .send(Job {
                user: user_id,
                media,
                target,
            })
            .map_err(|_| anyhow::anyhow!("Обработчик остановлен"))?;
        self.pending.push(user_id);
        Ok(())
    }
}

fn poll(api: Api, username: String, allowed: Vec<i64>, mut queue: Queue) {
    let mut offset = 0;
    let mut starting = true;
    let mut delay = 1;
    loop {
        queue.collect();
        let updates = match api.updates(offset, starting) {
            Ok(items) => items,
            Err(error) => {
                eprintln!("{error}");
                thread::sleep(Duration::from_secs(delay));
                delay = (delay * 2).min(60);
                continue;
            }
        };
        if starting {
            #[cfg(target_os = "linux")]
            if let Err(error) = sd_notify::notify(&[sd_notify::NotifyState::Ready]) {
                eprintln!("systemd notification failed: {error}");
            }
            starting = false;
        }
        delay = 1;
        for update in updates {
            let Some(id) = update["update_id"].as_i64() else {
                continue;
            };
            offset = id + 1;
            if let Err(error) = queue.dispatch(&api, &update, &username, &allowed) {
                eprintln!("Ошибка обработки обновления. {error}");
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
        recent: Recent::default(),
        max_secs: engine.max_secs,
    };
    let listener = api.clone();
    thread::Builder::new()
        .name("telegram".into())
        .spawn(move || {
            poll(listener, username, allowed, queue);
        })?;
    for job in jobs {
        finished.send(job.execute(&api, &mut engine))?;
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
