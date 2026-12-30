use std::{
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

const REVISION: &str = "c2e03f26442ab2e4b9e14c3919a85eede2f86d84";
const MODEL: Asset = Asset {
    name: "en-ru-uk.tzf",
    size: 38_257_705,
    digest: "78ab8bfdf294829dcc804ec9403283bb9ce4e69483ea59812c49ea5934b7ee69",
};
const VAD: Asset = Asset {
    name: "silero_vad.onnx",
    size: 2_204_103,
    digest: "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31",
};

struct Asset {
    name: &'static str,
    size: u64,
    digest: &'static str,
}

impl Asset {
    fn verify(&self, path: &Path) -> Result<()> {
        let mut file = File::open(path)?;
        ensure!(
            file.metadata()?.len() == self.size,
            "unexpected size of {}",
            self.name
        );
        let mut hash = Sha256::new();
        let mut buf = [0; 32768];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        ensure!(
            hex::encode(hash.finalize()) == self.digest,
            "SHA-256 mismatch for {}",
            self.name
        );
        Ok(())
    }

    fn install(&self, dir: &Path) -> Result<PathBuf> {
        let path = dir.join(self.name);
        if path.try_exists()? {
            self.verify(&path).with_context(|| {
                format!(
                    "Проверьте файл {} или удалите его для повторного скачивания",
                    path.display()
                )
            })?;
            return Ok(path);
        }
        eprintln!("Скачиваю {}…", self.name);
        let url = format!(
            "https://raw.githubusercontent.com/dkaraush/tinyasr/{REVISION}/models/{}.gz",
            self.name
        );
        let mut download = ureq::get(&url)
            .config()
            .timeout_global(Some(Duration::from_secs(300)))
            .build()
            .call()?;
        let source = download.body_mut().as_reader().take(self.size + 1_048_576);
        let mut unpack = GzDecoder::new(source).take(self.size + 1);
        let mut file = NamedTempFile::new_in(dir)?;
        {
            let mut out = BufWriter::new(&mut file);
            io::copy(&mut unpack, &mut out)?;
            out.flush()?;
        }
        self.verify(file.path())?;
        file.persist_noclobber(&path)?;
        Ok(path)
    }
}

/// Only the pinned INT4 pack and its VAD are accepted, including on warm starts.
pub fn prepare(dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = MODEL.install(dir)?;
    VAD.install(dir)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_modified_weights_even_at_the_expected_length() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join(VAD.name);
        File::create(&path)?.set_len(VAD.size)?;
        assert!(
            VAD.install(dir.path())
                .unwrap_err()
                .root_cause()
                .to_string()
                .contains("SHA-256")
        );
        assert_eq!(path.metadata()?.len(), VAD.size);
        Ok(())
    }
}
