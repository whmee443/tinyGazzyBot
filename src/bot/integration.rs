use super::*;
use serde_json::{Value, json};
use tiny_http::{Response, Server};

fn server() -> (Api, Server) {
    let mock = Server::http("127.0.0.1:0").unwrap();
    (Api::mock(&mock), mock)
}

fn post(server: &Server, method: &str, result: Value) -> Value {
    let mut request = server
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
        .unwrap();
    assert_eq!(request.url(), format!("/bot1:dummy/{method}"));
    let body = serde_json::from_reader(request.as_reader()).unwrap();
    request
        .respond(Response::from_string(
            json!({"ok":true, "result":result}).to_string(),
        ))
        .unwrap();
    body
}

fn queue() -> (Queue, mpsc::Receiver<Job>, mpsc::Sender<Finished>) {
    let (send, jobs) = mpsc::sync_channel(MAX_PENDING);
    let (finished, done) = mpsc::channel();
    (
        Queue {
            pending: vec![],
            send,
            done,
            recent: Recent::default(),
            max_secs: 600,
        },
        jobs,
        finished,
    )
}

#[test]
fn rejects_large_and_excess_jobs_without_a_download_and_recovers_capacity() -> Result<()> {
    let (api, mock) = server();
    let responses = thread::spawn(move || {
        for reason in ["20 МБ", "600", "очередь"] {
            let body = post(&mock, "sendMessage", json!({}));
            assert_eq!(body["chat_id"], 7);
            assert_eq!(body["reply_parameters"]["message_id"], 9);
            assert!(body["text"].as_str().unwrap().contains(reason));
        }
    });
    let (mut queue, jobs, done) = queue();
    let enqueue = |queue: &mut Queue, size, duration| {
        queue.schedule(
            &api,
            Request {
                target: Target {
                    chat_id: 7,
                    message_id: 9,
                    thread_id: None,
                },
                user_id: 7,
                action: Action::Transcribe(Media {
                    file_id: "file".into(),
                    size: Some(size),
                    duration: Some(duration),
                }),
            },
        )
    };
    enqueue(&mut queue, MAX_BYTES + 1, 1)?;
    enqueue(&mut queue, 500, 601)?;
    assert!(jobs.try_recv().is_err());
    for _ in 0..=MAX_PER_USER {
        enqueue(&mut queue, 500, 3)?;
    }
    responses.join().unwrap();
    assert_eq!(queue.pending.len(), MAX_PER_USER);
    done.send(Finished {
        user: jobs.recv()?.user,
        private_text: None,
        at: Instant::now(),
    })?;
    queue.collect();
    enqueue(&mut queue, 500, 3)?;
    assert_eq!(jobs.try_iter().count(), MAX_PER_USER);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn installer_only_reads_bot_identity_and_webhook() -> Result<()> {
    let (api, mock) = server();
    let responses = thread::spawn(move || {
        for url in ["", "https://example.org/hook"] {
            post(&mock, "getMe", json!({"username": "demo_bot"}));
            post(&mock, "getWebhookInfo", json!({"url": url}));
        }
    });
    assert_eq!(api.check_install()?, "demo_bot");
    assert!(api.check_install().is_err());
    responses.join().unwrap();
    Ok(())
}

#[test]
fn inline_selection_reaches_only_its_requester() -> Result<()> {
    let (api, mock) = server();
    let responses = thread::spawn(move || {
        for user in [7, 8, 9] {
            let body = post(&mock, "answerInlineQuery", json!(true));
            assert_eq!(body["is_personal"], true);
            assert_eq!(body["cache_time"], 0);
            if user == 7 {
                assert_eq!(
                    body["results"][0]["input_message_content"]["message_text"],
                    "Проверка"
                );
            } else {
                assert_eq!(body["results"], json!([]));
                assert!(!body.to_string().contains("Проверка"));
            }
        }
    });
    let (mut queue, jobs, done) = queue();
    done.send(Finished {
        user: 7,
        private_text: Some("Проверка".into()),
        at: Instant::now(),
    })?;
    for user in [7, 8, 9] {
        let update = json!({"inline_query":{"id":"a","from":{"id":user},"query":"descript","chat_type":"private"}});
        queue.dispatch(&api, &update, "tinyGazzyBot", &[7, 8])?;
    }
    assert!(jobs.try_recv().is_err());
    responses.join().unwrap();
    Ok(())
}

#[test]
#[ignore = "requires downloaded weights and FFmpeg"]
fn telegram_to_ffmpeg_to_tinyasr_and_back() -> Result<()> {
    use std::{env, fs, path::PathBuf, process::Command};

    let dir = env::var_os("MODEL_DIR").map_or_else(|| PathBuf::from("models"), PathBuf::from);
    ensure!(
        dir.join("en-ru-uk.tzf").is_file() && dir.join("silero_vad.onnx").is_file(),
        "run tiny-gazzy-bot download first"
    );
    let mut engine = Engine::open(&dir)?;
    let (bytes, expected) = if let Some(sample) = env::var_os("TEST_AUDIO") {
        (fs::read(sample)?, env::var("TEST_PHRASE")?)
    } else {
        let silence = Command::new("ffmpeg")
            .env_remove("BOT_TOKEN")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=16000:cl=mono",
                "-t",
                "1",
                "-f",
                "flac",
                "pipe:1",
            ])
            .output()?;
        ensure!(silence.status.success());
        (silence.stdout, "Не удалось разобрать речь.".into())
    };
    let (api, mock) = server();
    let server = thread::spawn(move || {
        post(
            &mock,
            "getMe",
            json!({"username":"tinyGazzyBot","supports_inline_queries":false}),
        );
        let setup = post(&mock, "setMySettings", json!(true));
        assert_eq!(setup["supports_inline_queries"], true);
        assert!(setup.get("supports_guest_queries").is_none());
        let body = post(
            &mock,
            "getUpdates",
            json!([
                {"update_id":4,"inline_query":{"id":"query","query":"descript","from":{"id":8},"offset":"","chat_type":"group"}}
            ]),
        );
        assert_eq!(body["offset"], 4);
        assert_eq!(body["timeout"], 0);
        assert_eq!(body["allowed_updates"], json!(["message", "inline_query"]));
        let answer = post(&mock, "answerInlineQuery", json!(true));
        assert_eq!(answer["inline_query_id"], "query");
        let text = &answer["results"][0]["input_message_content"]["message_text"];
        assert_eq!(text, "/asr@tinyGazzyBot");
        let body = post(
            &mock,
            "getUpdates",
            json!([
                {"update_id":5,"message":{"message_id":34, "text":text, "via_bot":{"username":"tinyGazzyBot"},
                 "from":{"id":8},"chat":{"id":-31,"type":"group"},
                 "reply_to_message":{"video_note":{"file_id":"clip"}}}},
                {"update_id":6,"message":{"message_id":35,"from":{"id":9},"chat":{"id":9,"type":"private"},
                 "voice":{"file_id":"note"}}}
            ]),
        );
        assert_eq!(body["offset"], 5);
        assert_eq!(body["timeout"], 40);
        for (id, chat, reply) in [("clip", -31, 34), ("note", 9, 35)] {
            let file = post(
                &mock,
                "getFile",
                json!({"file_path":"voice/file_9.oga","file_size":bytes.len()}),
            );
            assert_eq!(file["file_id"], id);
            let request = mock.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
            assert_eq!(request.url(), "/file/bot1:dummy/voice/file_9.oga");
            request.respond(Response::from_data(bytes.clone())).unwrap();
            let body = post(&mock, "sendMessage", json!(true));
            assert!(body["text"].as_str().unwrap().contains(&expected));
            assert_eq!(body["chat_id"], chat);
            assert_eq!(body["reply_parameters"]["message_id"], reply);
        }
    });
    let (mut queue, jobs, done) = queue();
    let username = api.identify()?;
    for update in api.updates(4, true)? {
        queue.dispatch(&api, &update, &username, &[])?;
    }
    assert!(jobs.try_recv().is_err());
    for update in api.updates(5, false)? {
        queue.dispatch(&api, &update, &username, &[])?;
        let finished = jobs
            .recv_timeout(Duration::from_secs(1))?
            .execute(&api, &mut engine);
        if finished.user == 8 {
            assert!(finished.private_text.is_none());
        }
        done.send(finished)?;
    }
    server.join().unwrap();
    Ok(())
}
