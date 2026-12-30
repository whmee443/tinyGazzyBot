## TinyASR

The tinyasr directory contains the Rust sources, package manifest, README and Apache-2.0 license from [dkaraush/tinyasr at c2e03f2](https://github.com/dkaraush/tinyasr/tree/c2e03f26442ab2e4b9e14c3919a85eede2f86d84). The current crates.io 0.1.0 package lacks the incremental Transcription API used here. Keeping a source snapshot avoids pulling all the model packs and their Git history on a small VPS.

No weights are vendored. The application fetches just the en-ru-uk INT4 and Silero VAD files from the same revision and checks their uncompressed SHA-256 values in src/weights.rs. Update the source snapshot and the verified assets together.
