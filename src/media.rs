use std::{
    ffi::OsString,
    fmt,
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};

const BYTES_PER_SECOND: u64 = 16_000 * 2;
// Keep playlist, concat, image sequence and network demuxers out. MOV's
// external track references stay disabled (FFmpeg's default).
const FORMATS: &str = "ogg,mp3,wav,flac,aac,amr,aiff,ac3,eac3,ape,wv,opus,\
    mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,asf,flv,mpeg,mpegts";

#[derive(Debug)]
pub struct TooLong;

impl fmt::Display for TooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("audio exceeds duration limit")
    }
}

impl std::error::Error for TooLong {}

fn ffmpeg() -> Command {
    let mut command = Command::new("ffmpeg");
    command.env_clear();
    for key in ["PATH", "SystemRoot"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command.args(["-nostdin", "-loglevel", "error"]);
    command
}

/// Stream 16 kHz mono s16le to a consumer that reads through EOF. The timeout
/// covers the lifetime of the pipe, including backpressure from inference.
pub fn decode(
    path: &Path,
    max_secs: u64,
    timeout: Duration,
    consume: impl FnOnce(&mut dyn Read) -> Result<String>,
) -> Result<String> {
    let limit = max_secs
        .checked_mul(BYTES_PER_SECOND)
        .context("audio limit overflow")?;
    // A real file permits seeks to MP4 metadata placed after the media data.
    let mut input = OsString::from("file:");
    input.push(path);
    let mut process = Decoder(
        ffmpeg()
            .arg("-xerror")
            .args(["-max_alloc", "67108864", "-filter_threads", "1"])
            .args(["-protocol_whitelist", "file", "-format_whitelist", FORMATS])
            .args([
                "-max_streams",
                "32",
                "-threads",
                "1",
                "-vn",
                "-sn",
                "-dn",
                "-i",
            ])
            .arg(input)
            .args(["-map", "0:a:0", "-ac", "1", "-ar", "16000"])
            .args(["-threads", "1", "-f", "s16le", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("cannot start ffmpeg")?,
    );
    let stdout = process.0.stdout.take().context("missing ffmpeg pipe")?;
    thread::scope(|scope| {
        let (done, signal) = mpsc::channel();
        let watchdog = thread::Builder::new()
            .name("ffmpeg-watchdog".into())
            .spawn_scoped(scope, move || process.supervise(signal, timeout))?;
        let text = consume_pcm(stdout, limit, consume);
        if text.is_ok() {
            let _ = done.send(());
        }
        drop(done);
        watchdog
            .join()
            .map_err(|_| anyhow!("ffmpeg watchdog failed"))??;
        text
    })
}

fn consume_pcm(
    mut source: impl Read,
    limit: u64,
    consume: impl FnOnce(&mut dyn Read) -> Result<String>,
) -> Result<String> {
    let mut pcm = (&mut source).take(limit);
    let text = consume(&mut pcm)?;
    let remaining = pcm.limit();
    // Verify EOF independently of Telegram's duration and container timestamps.
    if source.read(&mut [0])? != 0 {
        ensure!(
            remaining == 0,
            "ASR did not consume the entire audio stream"
        );
        return Err(TooLong.into());
    }
    ensure!(remaining != limit, "empty audio stream");
    Ok(text)
}

struct Decoder(Child);

impl Decoder {
    fn supervise(mut self, signal: Receiver<()>, timeout: Duration) -> Result<()> {
        let start = Instant::now();
        match signal.recv_timeout(timeout) {
            Err(RecvTimeoutError::Disconnected) => return Ok(()), // consumer failed
            Err(RecvTimeoutError::Timeout) => bail!("ffmpeg timed out"),
            Ok(()) => {}
        }
        // stdout may close just before the process exits. Only poll in this
        // short interval, never wake periodically while streaming.
        loop {
            if let Some(status) = self.0.try_wait()? {
                ensure!(status.success(), "ffmpeg failed ({status})");
                return Ok(());
            }
            ensure!(start.elapsed() < timeout, "ffmpeg timed out");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // Also runs when the consumer unwinds or blocks on a stalled decoder.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    fn count(pcm: &mut dyn Read) -> Result<String> {
        Ok(io::copy(pcm, &mut io::sink())?.to_string())
    }

    #[test]
    fn accepts_exact_limit_and_rejects_truncation() {
        assert_eq!(consume_pcm(&[0; 8][..], 8, count).unwrap(), "8");
        let err = consume_pcm(&[0; 10][..], 8, count).unwrap_err();
        assert!(err.is::<TooLong>());
        assert!(consume_pcm(&[][..], 8, count).is_err());
        assert!(consume_pcm(&[0; 8][..], 8, |_| Ok("partial".into())).is_err());
    }

    #[test]
    #[ignore = "requires ffmpeg"]
    fn video_with_trailing_metadata_is_resampled_and_limited() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("clip");
        let status = ffmpeg()
            .args(["-f", "lavfi", "-i", "testsrc2=size=128x128:rate=25"])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000"])
            .args(["-t", "2", "-threads", "1", "-c:v", "mpeg4", "-c:a", "aac"])
            .args(["-ac", "2", "-f", "mp4"])
            .arg(&file)
            .status()?;
        assert!(status.success());
        let timeout = Duration::from_secs(10);
        let bytes = decode(&file, 3, timeout, count)?.parse::<u64>()?;
        // AAC encoder padding can extend the stream slightly.
        assert!((64_000..66_000).contains(&bytes));
        assert!(
            decode(&file, 1, timeout, count)
                .unwrap_err()
                .is::<TooLong>()
        );
        let list = dir.path().join("playlist");
        std::fs::write(&list, b"ffconcat version 1.0\nfile 'clip'\n")?;
        assert!(decode(&list, 3, timeout, count).is_err());
        Ok(())
    }
}
