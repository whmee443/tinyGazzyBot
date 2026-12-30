use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use tinyasr::{DEFAULT_BEAM, Models, SAMPLE_RATE, Transcription, Word};

const LANGUAGE: &str = "ru";
const CHUNK_SAMPLES: usize = SAMPLE_RATE as usize; // one second

pub struct Asr {
    models: Models,
}

impl Asr {
    /// Load the verified Telegram INT4 weights once, together with Silero VAD.
    pub fn load(model: &Path, threads: usize) -> Result<Self> {
        ensure!(threads > 0, "TinyASR requires at least one CPU thread");
        let mut models = Models::load_file(model, model.with_file_name("silero_vad.onnx"))
            .map_err(anyhow::Error::msg)
            .context("loading TinyASR and Silero VAD")?;
        ensure!(
            models.langs().contains(&LANGUAGE),
            "TinyASR model lacks Russian"
        );
        models.set_threads(threads);
        Ok(Self { models })
    }

    /// Each recording has its own decoder and VAD state. The caller limits PCM duration.
    pub fn transcribe(&mut self, pcm: impl Read) -> Result<String> {
        let mut decoder =
            Transcription::new(&self.models, LANGUAGE, DEFAULT_BEAM).map_err(anyhow::Error::msg)?;
        let mut text = String::new();
        stream_pcm(pcm, |samples| {
            decoder.push(samples);
            // Pull ready pieces now so TinyASR can discard their audio.
            append_words(&mut text, &mut decoder);
        })?;
        decoder.finish();
        append_words(&mut text, decoder);
        Ok(text)
    }
}

fn stream_pcm(mut pcm: impl Read, mut push: impl FnMut(&[f32])) -> Result<()> {
    const CHUNK_BYTES: usize = CHUNK_SAMPLES * 2;
    let mut bytes = Vec::with_capacity(CHUNK_BYTES);
    let mut samples = Vec::with_capacity(CHUNK_SAMPLES);
    loop {
        bytes.clear();
        // A pipe can split a sample across reads. Fill a bounded chunk up to EOF.
        let n = pcm
            .by_ref()
            .take(CHUNK_BYTES as u64)
            .read_to_end(&mut bytes)
            .context("reading PCM from FFmpeg")?;
        if n == 0 {
            return Ok(());
        }
        ensure!(n.is_multiple_of(2), "incomplete 16-bit PCM sample");
        samples.clear();
        samples.extend(
            bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0),
        );
        push(&samples);
    }
}

fn append_words(text: &mut String, pieces: impl Iterator<Item = Vec<Word>>) {
    for word in pieces.flatten() {
        if !text.is_empty() && !word.join {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_carries_split_samples_and_flushes_the_last_short_chunk() {
        let mut bytes = vec![0; CHUNK_SAMPLES * 2];
        bytes.extend([0x00, 0x80, 0xff, 0x7f, 0x00, 0x40]);
        let (first, rest) = bytes.split_at(1);
        let mut chunks = Vec::new();
        stream_pcm(first.chain(rest), |chunk| chunks.push(chunk.to_vec())).unwrap();
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0], vec![0.0; CHUNK_SAMPLES]);
        assert_eq!(chunks[1], [-1.0, 32767.0 / 32768.0, 0.5]);
    }

    #[test]
    fn pcm_rejects_truncated_samples_and_propagates_read_errors() {
        struct BrokenPipe;
        impl Read for BrokenPipe {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("decoder stopped"))
            }
        }
        stream_pcm(std::io::empty(), |_| panic!()).unwrap();
        assert!(stream_pcm(&[0_u8; 3][..], |_| panic!()).is_err());
        let err = stream_pcm(BrokenPipe, |_| panic!()).unwrap_err();
        assert!(err.is::<std::io::Error>());
    }

    #[test]
    fn word_spacing_survives_piece_boundaries() {
        let word = |text: &str, join| Word {
            text: text.into(),
            start: 0.0,
            end: 0.0,
            join,
        };
        let mut text = String::new();
        append_words(&mut text, [vec![word("Привет,", false)]].into_iter());
        append_words(
            &mut text,
            [vec![word("мир", false), word("!", true)]].into_iter(),
        );
        assert_eq!(text, "Привет, мир!");
    }
}
