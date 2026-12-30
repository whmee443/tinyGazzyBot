use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::telegram::MAX_TEXT;

const TTL: Duration = Duration::from_secs(300);
const CAPACITY: usize = 32;
const MAX_BYTES: usize = 64 * 1024;

struct Entry {
    user: i64,
    text: String,
    saved: Instant,
}

/// Only successful private transcripts. Never look up a recording by chat type or query text.
#[derive(Default)]
pub(super) struct Recent(Vec<Entry>);

impl Recent {
    pub(super) fn remove(&mut self, user: i64) {
        self.0.retain(|entry| entry.user != user);
    }

    pub(super) fn expire(&mut self, now: Instant) {
        self.0
            .retain(|entry| now.saturating_duration_since(entry.saved) < TTL);
    }

    pub(super) fn insert(&mut self, user: i64, text: String, saved: Instant) {
        self.remove(user);
        if text.len() > MAX_BYTES || text.trim().is_empty() {
            return;
        }
        if self.0.len() == CAPACITY {
            self.0.remove(0);
        }
        self.0.push(Entry { user, text, saved });
    }

    pub(super) fn answer(&self, query: &Value, username: &str, allowed: &[i64]) -> Option<Value> {
        let id = query["id"].as_str()?;
        let user = query["from"]["id"].as_i64()?;
        let input = query["query"].as_str()?.trim();
        let mut response = json!({
            "inline_query_id": id, "cache_time": 0, "is_personal": true, "results": []
        });
        if (!allowed.is_empty() && !allowed.contains(&user))
            || !query["offset"].as_str().unwrap_or("").is_empty()
            || !"descript".starts_with(&input.to_ascii_lowercase())
        {
            return Some(response);
        }
        let mut results = Vec::new();
        // Telegram supplies no reply or chat ID here. The selected article sends
        // a real command; the bot can read the reply only as a group member.
        if matches!(query["chat_type"].as_str(), Some("group" | "supergroup")) {
            results.push(json!({
                "type": "article", "id": "reply", "title": "Расшифровать запись",
                "description": "Ответьте на голосовое или видео в группе, где уже есть бот",
                "input_message_content": {"message_text": format!("/asr@{username}")}
            }));
        }
        if let Some(entry) = self
            .0
            .iter()
            .find(|e| e.user == user && e.saved.elapsed() < TTL)
        {
            let text = &entry.text;
            let content = if text.encode_utf16().count() <= MAX_TEXT {
                json!({"message_text": text, "link_preview_options": {"is_disabled": true}})
            } else {
                json!({"rich_message":{"blocks":[{"type":"paragraph", "text":text}]}})
            };
            results.push(json!({
                "type":"article", "id":format!("last-{id}"),
                "title":"Отправить последнюю расшифровку",
                "description": text.chars().take(120).collect::<String>(),
                "input_message_content":content
            }));
        }
        if results.is_empty() {
            response["button"] = json!({
                "text":"Сначала перешлите запись боту", "start_parameter":"descript"
            });
        }
        response["results"] = Value::Array(results);
        Some(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(id: i64, kind: &str) -> Value {
        json!({"id":"42","from":{"id":id},"query":"descript","offset":"","chat_type":kind})
    }

    #[test]
    fn private_transcripts_are_personal_expire_and_require_selection() {
        let now = Instant::now();
        let mut recent = Recent::default();
        recent.insert(7, "первый".into(), now);
        recent.insert(7, "второй".into(), now);
        let q = query(7, "private");
        let body = recent.answer(&q, "TestBot", &[]).unwrap();
        assert_eq!(body["is_personal"], true);
        assert_eq!(body["cache_time"], 0);
        assert_eq!(body["results"].as_array().unwrap().len(), 1);
        assert_eq!(
            body["results"][0]["input_message_content"]["message_text"],
            "второй"
        );
        assert!(!body.to_string().contains("первый"));
        let other = recent.answer(&query(8, "private"), "TestBot", &[]).unwrap();
        assert_eq!(other["results"], json!([]));
        assert_eq!(other["button"]["start_parameter"], "descript");
        assert_eq!(
            recent.answer(&q, "TestBot", &[8]).unwrap()["results"],
            json!([])
        );
        recent.expire(now + TTL);
        assert_eq!(
            recent.answer(&q, "TestBot", &[]).unwrap()["results"],
            json!([])
        );
    }

    #[test]
    fn inline_group_action_sends_addressed_command_only_in_groups() {
        let recent = Recent::default();
        for kind in ["group", "supergroup"] {
            let body = recent.answer(&query(3, kind), "TestBot", &[]).unwrap();
            assert_eq!(
                body["results"][0]["input_message_content"]["message_text"],
                "/asr@TestBot"
            );
        }
        for kind in ["sender", "private", "channel", ""] {
            assert_eq!(
                recent.answer(&query(3, kind), "TestBot", &[]).unwrap()["results"],
                json!([])
            );
        }
    }

    #[test]
    fn memory_is_bounded_and_long_results_use_rich_text() {
        let mut recent = Recent::default();
        for id in 0..=CAPACITY {
            recent.insert(id as i64, "я".repeat(5000), Instant::now());
        }
        assert_eq!(recent.0.len(), CAPACITY);
        assert_eq!(
            recent.answer(&query(0, "private"), "TestBot", &[]).unwrap()["results"],
            json!([])
        );
        let body = recent.answer(&query(1, "private"), "TestBot", &[]).unwrap();
        assert_eq!(
            body["results"][0]["input_message_content"]["rich_message"]["blocks"][0]["text"],
            "я".repeat(5000)
        );
    }
}
