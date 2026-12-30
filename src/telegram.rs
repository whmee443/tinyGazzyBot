use std::{
    io::{self, Read},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use tempfile::NamedTempFile;
use ureq::Agent;

use crate::route::Target;

pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_TEXT: usize = 4096;
const POLL_SECONDS: u64 = 40;

#[derive(Clone)]
pub struct Api {
    http: Agent,
    root: String,
    token: String,
}

impl Api {
    pub fn new(token: &str) -> Result<Self> {
        ensure!(
            token.split_once(':').is_some_and(|(id, key)| !id.is_empty()
                && id.bytes().all(|c| c.is_ascii_digit())
                && !key.is_empty()
                && key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))),
            "Неверный формат BOT_TOKEN"
        );
        Ok(Self {
            http: Agent::config_builder()
                .http_status_as_error(false)
                .max_redirects(0)
                .timeout_connect(Some(Duration::from_secs(10)))
                .build()
                .into(),
            root: "https://api.telegram.org".into(),
            token: token.to_owned(),
        })
    }

    #[cfg(test)]
    pub(crate) fn mock(server: &tiny_http::Server) -> Self {
        let mut api = Self::new("1:dummy").unwrap();
        api.root = format!("http://{}", server.server_addr());
        api.http = Agent::config_builder().proxy(None).build().into();
        api
    }

    fn call(&self, method: &str, body: Value) -> Result<Value> {
        let timeout = if method == "getUpdates" {
            POLL_SECONDS + 15
        } else {
            20
        };
        let url = format!("{}/bot{}/{method}", self.root, self.token);
        for attempt in 0..=1 {
            // HTTP errors may contain the bot token in their URL.
            let mut response = self
                .http
                .post(&url)
                .config()
                .timeout_global(Some(Duration::from_secs(timeout)))
                .build()
                .send_json(&body)
                .map_err(|_| anyhow!("{method}: ошибка подключения к Telegram"))?;
            let status = response.status().as_u16();
            let mut data: Value = response
                .body_mut()
                .with_config()
                .limit(8 * 1024 * 1024)
                .read_json()
                .map_err(|_| anyhow!("{method}: некорректный ответ HTTP {status}"))?;
            if data["ok"] == true {
                return Ok(data["result"].take());
            }
            let code = data["error_code"].as_u64().unwrap_or(status.into());
            if code == 429 && attempt == 0 && method != "answerInlineQuery" {
                let delay = data["parameters"]["retry_after"].as_u64().unwrap_or(1);
                thread::sleep(Duration::from_secs(delay.clamp(1, 120)));
                continue;
            }
            let hint = match code {
                401 => "проверьте BOT_TOKEN",
                409 => "проверьте webhook и другие запущенные экземпляры бота",
                _ => "запрос отклонён",
            };
            bail!("{method}: Telegram {code}, {hint}");
        }
        unreachable!()
    }

    #[cfg(target_os = "linux")]
    pub fn check_install(&self) -> Result<String> {
        let me = self.call("getMe", json!({}))?;
        let name = me["username"].as_str().context("Missing bot username")?;
        let info = self.call("getWebhookInfo", json!({}))?;
        ensure!(
            info["url"] == "",
            "Webhook active. Disconnect it before using long polling. / Отключите webhook перед установкой."
        );
        Ok(name.to_owned())
    }

    pub fn identify(&self) -> Result<String> {
        let me = self.call("getMe", json!({}))?;
        let name = me["username"].as_str().context("У бота нет username")?;
        if me["supports_inline_queries"] != true
            && let Err(error) = self.call(
                "setMySettings",
                json!({
                    "supports_inline_queries": true,
                    "inline_query_placeholder": "descript — расшифровать запись"
                }),
            )
        {
            eprintln!(
                "{error}. Включите /setinline в @BotFather. Для групп доступна команда /asr@{name}."
            );
        }
        Ok(name.to_owned())
    }

    pub fn updates(&self, offset: i64, starting: bool) -> Result<Vec<Value>> {
        let timeout = if starting { 0 } else { POLL_SECONDS };
        let data = self.call(
            "getUpdates",
            json!({
                "offset": offset, "limit": 16, "timeout": timeout,
                "allowed_updates": ["message", "inline_query"]
            }),
        )?;
        match data {
            Value::Array(items) => Ok(items),
            _ => bail!("getUpdates: ожидался список сообщений"),
        }
    }

    pub fn download(&self, file_id: &str) -> Result<NamedTempFile> {
        let file = self.call("getFile", json!({"file_id":file_id}))?;
        let expected = file["file_size"].as_u64();
        ensure!(expected.is_none_or(|n| n <= MAX_BYTES), "Файл больше 20 МБ");
        let path = file["file_path"].as_str().context("Нет пути к файлу")?;
        ensure!(
            path.split('/').all(|part| !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))),
            "Неверный путь Telegram"
        );
        let url = format!("{}/file/bot{}/{path}", self.root, self.token);
        let mut response = self
            .http
            .get(&url)
            .config()
            .timeout_global(Some(Duration::from_secs(90)))
            .build()
            .call()
            .map_err(|_| anyhow!("Не удалось получить файл Telegram"))?;
        ensure!(response.status() == 200, "Файл недоступен");
        let mut tmp = NamedTempFile::new()?;
        let mut reader = response.body_mut().as_reader().take(MAX_BYTES + 1);
        let count =
            io::copy(&mut reader, &mut tmp).map_err(|_| anyhow!("Ошибка скачивания файла"))?;
        ensure!(
            (1..=MAX_BYTES).contains(&count) && expected.is_none_or(|n| n == count),
            "Размер файла вне лимита или скачивание прервалось"
        );
        Ok(tmp)
    }

    pub fn answer_inline(&self, body: Value) -> Result<()> {
        self.call("answerInlineQuery", body)?;
        Ok(())
    }

    pub fn reply(&self, target: &Target, text: &str) -> Result<()> {
        let Target {
            chat_id,
            message_id,
            thread_id,
        } = target;
        let mut rest = text.trim();
        while !rest.is_empty() {
            let (part, next) = split(rest, MAX_TEXT);
            let mut body = json!({
                "chat_id":chat_id, "text":part,
                "reply_parameters":{"message_id":message_id},
                "link_preview_options":{"is_disabled":true}
            });
            if let Some(thread) = thread_id {
                body["message_thread_id"] = json!(thread);
            }
            self.call("sendMessage", body)?;
            rest = next.trim_start();
            if !rest.is_empty() {
                thread::sleep(Duration::from_secs(1));
            }
        }
        Ok(())
    }
}

fn split(text: &str, limit: usize) -> (&str, &str) {
    let mut units = 0;
    let mut space = None;
    for (i, c) in text.char_indices() {
        units += c.len_utf16();
        if units > limit {
            return text.split_at(space.unwrap_or(i));
        }
        if c.is_whitespace() && units > limit / 2 {
            space = Some(i);
        }
    }
    (text, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_a_word_and_respects_utf16() {
        assert_eq!(split("🌎🌎 мир всем", 8), ("🌎🌎", " мир всем"));
        let text = "🙂".repeat(2050);
        let (a, b) = split(&text, MAX_TEXT);
        assert_eq!(a.encode_utf16().count(), MAX_TEXT);
        assert_eq!(b, "🙂🙂");
    }

    #[test]
    fn token_errors_omit_the_supplied_value() {
        let err = Api::new("not-a-real-token").err().unwrap();
        assert!(!err.to_string().contains("not-a-real-token"));
    }
}
