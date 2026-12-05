//! Lab: the CoreML engine on real audio with the real helper and the pinned models
//! (decision 0060). Skipped, with the reason printed, where one of them is absent.
//!
//! - the helper: `GMCLIP_ASR_COREML_HELPER`, else what `tools/build_asr_helper.sh`
//!   installed in `app/src-tauri/target/debug`;
//! - the models: the gmclip cache (`tools/fetch_models.sh`);
//! - the audio: `GMCLIP_COREML_WAV` (16 kHz mono 16-bit), else `/tmp/gmasr/w.wav`.
//!
//! `cargo test -p gmclip-ml --release --features lab --test lab_coreml -- --nocapture`
#![cfg(feature = "lab")]

use std::path::PathBuf;
use std::time::Instant;

use gmclip_ml::coreml::{CoremlParakeetAsr, HELPER_ENV, HELPER_NAME};
use gmclip_ml::models::{ModelCache, PARAKEET_TDT_V3_COREML};
use gmclip_ml::{Asr, AsrChunk, CancelToken};
use gmclip_model::Flicks;

const SEC: f64 = 705_600_000.0;

/// The samples of a 16 kHz mono 16-bit PCM WAV.
fn wav_16k(bytes: &[u8]) -> Vec<f32> {
    assert!(bytes.len() > 44 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE");
    let (mut at, mut fmt_ok) = (12usize, false);
    while at + 8 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + len).min(bytes.len())];
        match &bytes[at..at + 4] {
            b"fmt " => {
                let u16_at = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
                let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                assert_eq!(
                    (u16_at(0), u16_at(2), rate, u16_at(14)),
                    (1, 1, 16_000, 16),
                    "the lab audio must be 16 kHz mono 16-bit PCM"
                );
                fmt_ok = true;
            }
            b"data" => {
                assert!(fmt_ok);
                return body
                    .chunks_exact(2)
                    .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
                    .collect();
            }
            _ => {}
        }
        at += 8 + len + (len & 1);
    }
    panic!("no data chunk");
}

#[test]
fn real_audio_through_the_real_helper() {
    let helper = std::env::var_os(HELPER_ENV).map_or_else(
        || {
            PathBuf::from(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../app/src-tauri/target/debug"
            ))
            .join(HELPER_NAME)
        },
        PathBuf::from,
    );
    let wav = std::env::var_os("GMCLIP_COREML_WAV")
        .map_or_else(|| PathBuf::from("/tmp/gmasr/w.wav"), PathBuf::from);
    let Ok(helper) = std::fs::canonicalize(&helper) else {
        println!("skipped: no CoreML helper (tools/build_asr_helper.sh)");
        return;
    };
    let Ok(bytes) = std::fs::read(&wav) else {
        println!("skipped: no audio (set GMCLIP_COREML_WAV to a 16 kHz mono 16-bit WAV)");
        return;
    };
    let cache = ModelCache::default_cache().expect("cache");
    let t = Instant::now();
    let model = match cache.verify(&PARAKEET_TDT_V3_COREML) {
        Ok(m) => m,
        Err(e) => {
            println!("skipped: the CoreML model set does not verify ({e}); tools/fetch_models.sh");
            return;
        }
    };
    println!(
        "verified {} files in {:.2} s",
        model.entry.files.len(),
        t.elapsed().as_secs_f64()
    );
    let asr = CoremlParakeetAsr::new(&helper, &model).expect("engine");
    println!("asr_revision {}", asr.revision());

    let pcm = wav_16k(&bytes);
    let audio_s = pcm.len() as f64 / 16_000.0;
    let offset = Flicks((100.0 * SEC) as i64);
    let mut chunks = 0;
    let mut wall = Vec::new();
    let mut words = Vec::new();
    // twice: the first run after an install compiles the models for the Neural Engine
    for _ in 0..2 {
        let t = Instant::now();
        words = asr
            .transcribe_streaming(&pcm, offset, &CancelToken::default(), &mut |c: AsrChunk<
                '_,
            >| {
                chunks += 1;
                assert_eq!((c.index, c.of), (0, 1));
            })
            .expect("transcribe");
        wall.push(t.elapsed().as_secs_f64());
    }
    assert_eq!(chunks, 2);
    assert!(!words.is_empty(), "no words heard");
    let secs = |t: Flicks| (t.0 - offset.0) as f64 / SEC;
    for w in &words {
        assert!(!w.text.trim().is_empty());
        assert!(w.start <= w.end);
        assert!(secs(w.start) >= 0.0 && secs(w.end) <= audio_s + 1e-6);
    }
    assert!(words.windows(2).all(|p| p[0].start <= p[1].start));
    let show = |w: &gmclip_ml::AsrWord| {
        format!(
            "{:?} {:.2}-{:.2} s (confidence {:.2})",
            w.text,
            secs(w.start),
            secs(w.end),
            w.confidence.unwrap_or(f32::NAN)
        )
    };
    println!("{} words in {audio_s:.1} s of audio", words.len());
    println!("first {}", show(&words[0]));
    println!("last  {}", show(&words[words.len() - 1]));
    println!(
        "wall {:.2} s then {:.2} s, model load included: {:.0}x real time",
        wall[0],
        wall[1],
        audio_s / wall[1]
    );
    for l in asr.execution_report().lines {
        println!("{l}");
    }
    // a 10 s probe, as the edge harness cuts them
    let probe = &pcm[..pcm.len().min(160_000)];
    let t = Instant::now();
    let heard = asr
        .transcribe_window(probe, Flicks::ZERO, asr.input_gain(probe))
        .expect("probe");
    println!(
        "probe: {} words in {:.2} s wall",
        heard.len(),
        t.elapsed().as_secs_f64()
    );
}
