use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub chat_id: i64,
    pub message_id: i64,
    pub thread_id: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Media {
    pub file_id: String,
    pub size: Option<u64>,
    pub duration: Option<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Transcribe(Media),
    Text(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub target: Target,
    pub user_id: i64,
    pub action: Action,
}

pub fn route(update: &Value, username: &str) -> Option<Request> {
    let message = update.get("message")?;
    if message["from"]["is_bot"] == true
        || message.get("sender_chat").is_some()
        || message.get("guest_query_id").is_some()
    {
        return None;
    }
    let user_id = message["from"]["id"].as_i64()?;
    let text = message["text"].as_str().unwrap_or_default();
    let command = text.split_whitespace().next().unwrap_or_default();
    let addressed_help = ["/start", "/help"]
        .iter()
        .any(|verb| command.eq_ignore_ascii_case(&format!("{verb}@{username}")));
    let reply = message
        .get("reply_to_message")
        .or_else(|| message.get("external_reply"));
    let addressed_asr = reply.is_some()
        && text
            .trim()
            .strip_prefix("/asr@")
            .is_some_and(|name| name.eq_ignore_ascii_case(username));

    let group = match message["chat"]["type"].as_str()? {
        "private" => false,
        "group" | "supergroup" => true,
        _ => return None,
    };
    // An inline transcript may itself contain a mention. Only handle our action in a group reply.
    if let Some(bot) = message.get("via_bot") {
        if !group || !addressed_asr || !bot["username"].as_str()?.eq_ignore_ascii_case(username) {
            return None;
        }
    } else if group && !(addressed_help || addressed_asr || mentioned(message, username)) {
        return None;
    }
    let target = Target {
        chat_id: message["chat"]["id"].as_i64()?,
        message_id: message["message_id"].as_i64()?,
        thread_id: message["message_thread_id"].as_i64(),
    };

    let action = if addressed_help || matches!(command, "/start" | "/help") {
        help(username)
    } else if let Some(media) = media(message).or_else(|| reply.and_then(media)) {
        Action::Transcribe(media)
    } else if reply.is_some() || message.get("document").is_some() {
        Action::Text("Не вижу доступной записи. Пришлите мне в личку голосовое, кружок, аудиофайл или видео со звуком.".into())
    } else {
        help(username)
    };
    Some(Request {
        target,
        user_id,
        action,
    })
}

fn help(username: &str) -> Action {
    Action::Text(format!(
        "Пришлите мне в личку голосовое, кружок, аудиофайл или видео со звуком. Я верну текст.\n\n\
         В группе, куда меня добавили, нажмите «Ответить» на записи, введите @{username} descript и выберите «Расшифровать запись». Можно также ответить командой /asr@{username}. Текст увидят все участники группы.\n\n\
         В личной переписке с другим человеком сначала перешлите запись мне. Получив текст, вернитесь в переписку, введите @{username} descript и выберите расшифровку, чтобы отправить её собеседнику. В течение 5 минут она доступна для выбора только вам."
    ))
}

fn mentioned(message: &Value, username: &str) -> bool {
    let (text, entities) = match message["text"].as_str() {
        Some(text) => (text, &message["entities"]),
        None => (
            message["caption"].as_str().unwrap_or_default(),
            &message["caption_entities"],
        ),
    };
    let tag = format!("@{username}").to_ascii_lowercase();
    let Some(entities) = entities.as_array() else {
        return text.trim().eq_ignore_ascii_case(&tag);
    };
    // Telegram offsets are UTF-16 code units, even for text containing emoji.
    let units: Vec<_> = text.to_ascii_lowercase().encode_utf16().collect();
    entities.iter().any(|entity| {
        let Some(start) = entity["offset"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
        else {
            return false;
        };
        entity["type"] == "mention"
            && entity["length"].as_u64() == Some(tag.len() as u64)
            && units
                .get(start..)
                .is_some_and(|tail| tail.iter().copied().take(tag.len()).eq(tag.encode_utf16()))
    })
}

fn media(message: &Value) -> Option<Media> {
    // Telegram also exposes silent animations as documents.
    if message.get("animation").is_some() {
        return None;
    }
    let file = ["voice", "video_note", "audio", "video", "live_photo"]
        .iter()
        .find_map(|key| message.get(key))
        .or_else(|| message.get("document").filter(|doc| media_document(doc)))?;
    Some(Media {
        file_id: file["file_id"]
            .as_str()
            .filter(|s| !s.is_empty())?
            .to_owned(),
        size: file["file_size"].as_u64(),
        duration: file["duration"].as_u64(),
    })
}

fn media_document(document: &Value) -> bool {
    let mime = document["mime_type"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if mime.starts_with("audio/") || mime.starts_with("video/") || mime == "application/ogg" {
        return true;
    }
    let Some(name) = document["file_name"].as_str() else {
        // Both metadata fields are optional. Let FFmpeg inspect untyped files.
        return mime.is_empty() || mime == "application/octet-stream";
    };
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "aac"
            | "aiff"
            | "amr"
            | "flac"
            | "m4a"
            | "mka"
            | "mp3"
            | "oga"
            | "ogg"
            | "opus"
            | "wav"
            | "wma"
            | "3gp"
            | "avi"
            | "m4v"
            | "mkv"
            | "mov"
            | "mp4"
            | "mpeg"
            | "mpg"
            | "webm"
            | "wmv"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn message() -> Value {
        json!({
            "message_id": 88, "from": {"id": 7, "is_bot": false},
            "chat": {"type": "private", "id": 7}
        })
    }

    #[test]
    fn accepts_voice_round_video_audio_and_video_in_private() {
        for kind in ["voice", "video_note", "audio", "video"] {
            let mut msg = message();
            msg[kind] = json!({"file_id": "download", "file_unique_id": "other",
                               "file_size": 5_000_000_000_u64, "duration": 12});
            let request = route(&json!({"message": msg}), "TinyBot").unwrap();
            assert_eq!(
                request.target,
                Target {
                    chat_id: 7,
                    message_id: 88,
                    thread_id: None
                }
            );
            assert_eq!(
                request.action,
                Action::Transcribe(Media {
                    file_id: "download".into(),
                    size: Some(5_000_000_000),
                    duration: Some(12)
                })
            );
        }
    }

    #[test]
    fn inline_group_reply_accepts_command_from_our_bot() {
        let mut msg = message();
        msg["chat"] = json!({"type": "group", "id": -5});
        msg["via_bot"] = json!({"username": "tinyGazzyBot"});
        msg["reply_to_message"] = json!({"from": {"id": 123}, "voice": {"file_id": "recording"}});
        for text in ["/asr@tinyGazzyBot", "/asr@tinygazzybot"] {
            msg["text"] = json!(text);
            let request = route(&json!({"message": msg}), "TinyGazzyBot").unwrap();
            assert_eq!(request.user_id, 7);
            assert!(matches!(request.action, Action::Transcribe(m) if m.file_id == "recording"));
        }
    }

    #[test]
    fn ignores_unverified_inline_actions_and_shared_transcripts() {
        let mut msg = message();
        msg["text"] = json!("/asr@TinyBot");
        msg["chat"] = json!({"type": "supergroup", "id": -5});
        msg["via_bot"] = json!({"username": "TinyBot"});
        assert!(route(&json!({"message": msg}), "TinyBot").is_none());
        msg["reply_to_message"] = json!({"voice": {"file_id": "recording"}});
        msg["via_bot"]["username"] = json!("OtherBot");
        assert!(route(&json!({"message": msg}), "TinyBot").is_none());

        msg["via_bot"] = json!({"username": "TinyBot"});
        msg["text"] = json!("@TinyBot");
        assert!(route(&json!({"message": msg}), "TinyBot").is_none());
        msg["chat"] = json!({"type": "private", "id": 7});
        msg["text"] = json!("/asr@TinyBot");
        assert!(route(&json!({"message": msg}), "TinyBot").is_none());
    }

    #[test]
    fn group_handles_explicit_mentions_with_utf16_offsets_and_keeps_topic() {
        let mut msg = message();
        msg["chat"] = json!({"id": -100123, "type": "supergroup"});
        msg["message_thread_id"] = json!(17);
        msg["reply_to_message"] = json!({"voice": {"file_id": "v"}});
        msg["text"] = json!("🎤 @tINyBoT, пожалуйста");
        msg["entities"] = json!([{"type": "mention", "offset": 3, "length": 8}]);
        let request = route(&json!({"message": msg}), "TinyBot").unwrap();
        assert_eq!(
            request.target,
            Target {
                chat_id: -100123,
                message_id: 88,
                thread_id: Some(17)
            }
        );
        assert!(matches!(request.action, Action::Transcribe(m) if m.file_id == "v"));
        msg["entities"][0]["type"] = json!("code");
        assert!(route(&json!({"message": msg}), "TinyBot").is_none());
    }

    #[test]
    fn group_transcribes_only_exact_asr_commands_addressed_to_this_bot_in_reply() {
        let mut msg = message();
        msg["chat"] = json!({"id": -5, "type": "group"});
        msg["text"] = json!("/asr@tINyBoT");
        msg["entities"] = json!([{"type": "bot_command", "offset": 0, "length": 12}]);
        assert!(route(&json!({"message": msg}), "TinyBot").is_none());
        for kind in ["voice", "video"] {
            msg["reply_to_message"] = json!({(kind): {"file_id": "recording"}});
            let request = route(&json!({"message": msg}), "TinyBot").unwrap();
            assert!(matches!(request.action, Action::Transcribe(m) if m.file_id == "recording"));
        }
        for command in [
            "/asr",
            "/asr@OtherBot",
            "/asr@TinyBot2",
            "/asr@TinyBot extra",
            "/other@TinyBot",
        ] {
            msg["text"] = json!(command);
            assert!(
                route(&json!({"message": msg}), "TinyBot").is_none(),
                "{command}"
            );
        }
    }

    #[test]
    fn ignores_unaddressed_group_media_commands_and_similar_names() {
        let mut msg = message();
        msg["chat"] = json!({"id": -5, "type": "group"});
        msg["audio"] = json!({"file_id": "a"});
        for caption in ["", "@TinyBot2", "mail@tinybot", "/help", "/start@otherBot"] {
            msg["caption"] = json!(caption);
            assert!(route(&json!({"message": msg}), "TinyBot").is_none());
        }
        msg["caption"] = json!("@TinyBot");
        msg["caption_entities"] = json!([{"type": "mention", "offset": 0, "length": 8}]);
        assert!(matches!(
            route(&json!({"message": msg}), "TinyBot").unwrap().action,
            Action::Transcribe(_)
        ));
    }

    #[test]
    fn recognizes_media_documents_but_skips_pdf_and_animation() {
        let mut msg = message();
        for (mime, name, accepted) in [
            ("audio/mpeg", "file", true),
            ("video/mp4", "file", true),
            ("application/octet-stream", "file.MKV", true),
            ("application/pdf", "file.pdf", false),
        ] {
            msg["document"] = json!({"file_id": "doc", "mime_type": mime, "file_name": name});
            let action = route(&json!({"message": msg}), "TinyBot").unwrap().action;
            assert_eq!(matches!(action, Action::Transcribe(_)), accepted);
        }
        msg["document"] = json!({"file_id": "doc", "mime_type": "video/mp4"});
        msg["animation"] = json!({"file_id": "doc"});
        assert!(matches!(
            route(&json!({"message": msg}), "TinyBot").unwrap().action,
            Action::Text(_)
        ));
    }

    #[test]
    fn help_takes_priority_over_replied_media_and_other_bots_are_ignored() {
        let mut msg = message();
        msg["reply_to_message"] = json!({"voice": {"file_id": "v"}});
        for text in ["/start referral", "/help", "/help@TinyBot"] {
            msg["text"] = json!(text);
            assert_eq!(
                route(&json!({"message": msg}), "TinyBot").unwrap().action,
                help("TinyBot")
            );
        }
        msg["from"]["is_bot"] = json!(true);
        assert!(route(&json!({"message": msg}), "TinyBot").is_none());
        assert!(route(&json!({"inline_query": {}}), "TinyBot").is_none());
    }
}
