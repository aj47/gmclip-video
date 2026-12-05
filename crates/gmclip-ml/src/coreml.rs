//! Parakeet TDT 0.6B v3 on CoreML, in a helper process (decision 0060): the macOS arm64
//! default speech engine.
//!
//! The helper is FluidAudio's `fluidaudiocli` (Apache-2.0) built at a pinned commit
//! ([`FLUIDAUDIO_COMMIT`]) and installed beside gmclip's executable as
//! [`HELPER_NAME`] (`tools/build_asr_helper.sh`; inside the app bundle it sits in
//! `Contents/MacOS`, under the bundle's signature). gmclip never downloads it. It owns the
//! mel front end, the CoreML sessions, the TDT decode and its own windows (about 15 s,
//! 2 s overlap); this module owns what gmclip's model depends on: the input level, the
//! times on the source clock, the `asr_revision`, cancellation, and the process itself.
//!
//! One call is one process (SPEC R-ARCH-2: crash-prone native components run in helper
//! processes; this crate forbids `unsafe`, so CoreML is not bound in-process):
//!
//! - the audio goes in as a 16 kHz mono 16-bit WAV in a private directory (0700) under
//!   the OS temp directory, removed when the call ends, whatever its outcome;
//! - the helper is started by **absolute path**, with `--model-dir` set to the verified
//!   cache directory ([`crate::models::PARAKEET_TDT_V3_COREML`]), a cleared environment
//!   (`HOME` and `TMPDIR` only) and no stdio: it prints the transcript, which gmclip's
//!   logs never carry;
//! - on macOS it runs under `/usr/bin/sandbox-exec` with **no network** and **no write
//!   access to the model directory's parent**. FluidAudio's loader answers a failed model
//!   load by deleting the model folder and downloading it again from Hugging Face's
//!   `main`; the helper has no offline switch, so the sandbox is what keeps a download
//!   "a click, never silent" and the pinned files the only ones ever loaded;
//! - the helper reads the model files anew on every call, so before each one the files'
//!   lengths and modification times are compared with what they were when last
//!   verified, and a set that was touched is verified again (and refused if it is no
//!   longer the pins) before the helper sees it;
//! - the cancel token is polled while it runs and the process is killed on cancel;
//! - the result is the JSON file it writes. The helper exits 0 even when it failed, so a
//!   missing or unreadable result is the failure signal; that is tried once more, as
//!   `transcribe-anything` does.

#[cfg(target_os = "macos")]
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gmclip_analysis::pcm::VOICE_RATE;
use gmclip_analysis::span::samples_to_flicks;
use gmclip_model::Flicks;

use crate::models::{PARAKEET_TDT_V3_COREML, Stamp, VerifiedModel};
use crate::parakeet::ParakeetAsr;
use crate::{Asr, AsrChunk, AsrModelId, AsrWord, CancelToken, EpReport, MlError};

/// The helper's file name beside gmclip's executable.
pub const HELPER_NAME: &str = "gmclip-asr-coreml";
/// Overrides where the helper is looked for (tests and the lab): an absolute path.
pub const HELPER_ENV: &str = "GMCLIP_ASR_COREML_HELPER";
/// The FluidAudio commit the helper is built from (github.com/FluidInference/FluidAudio).
pub const FLUIDAUDIO_COMMIT: &str = "88d6d8166880dee1ac7c32c80f8e10cd782f8ca8";
/// The folder FluidAudio loads Parakeet v3 from: `<--model-dir>/../parakeet-tdt-0.6b-v3`,
/// whatever the last component of `--model-dir` is (checked with a real run: a folder of
/// any other name is "not found" and downloaded again).
pub const FLUIDAUDIO_FOLDER: &str = "parakeet-tdt-0.6b-v3";
/// The helper refuses less audio than this (0.3 s); gmclip hears no words in it instead.
pub const MIN_SAMPLES: usize = 4_800;
/// The most the helper decodes as one window (15 s); longer audio it chunks itself.
pub const WINDOW_SAMPLES: usize = 240_000;
/// A run is given this long plus the audio's own length. The first run after an install
/// compiles the models for the Neural Engine (about a minute on an M4 Pro); later runs
/// take a second or two.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(600);

#[cfg(target_os = "macos")]
const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
/// The helper's sandbox: everything a CoreML process needs, minus the network and writes
/// under the model directory's parent (`MODELS`, a canonical path).
#[cfg(target_os = "macos")]
const SANDBOX_PROFILE: &str =
    "(version 1)(allow default)(deny network*)(deny file-write* (subpath (param \"MODELS\")))";

/// Is CoreML the speech engine of this platform (macOS on Apple Silicon)?
pub fn supported_here() -> bool {
    cfg!(all(target_os = "macos", target_arch = "aarch64"))
}

/// The `asr_revision` of this engine: the model set's pins, the helper's commit, the
/// encoder precision and the input normalisation. It names CoreML, so words stored from
/// the ONNX engine are never taken for these.
pub fn revision() -> String {
    let mut h = crate::sha256::Sha256::new();
    for f in PARAKEET_TDT_V3_COREML.files {
        h.update(f.name.as_bytes());
        h.update(f.sha256.as_bytes());
    }
    let pins = h.finish_hex();
    format!(
        "{}@{}+fluidaudio-{}/int8/norm1",
        PARAKEET_TDT_V3_COREML.id,
        &pins[..12],
        &FLUIDAUDIO_COMMIT[..8]
    )
}

fn is_executable_file(p: &Path) -> bool {
    let Ok(m) = fs::symlink_metadata(p) else {
        return false;
    };
    if !m.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// `p` as the helper: an absolute path to an executable regular file (a link is not
/// followed), else `ModelMissing(HELPER_NAME)`.
pub fn check_helper(p: &Path) -> Result<PathBuf, MlError> {
    if !p.is_absolute() {
        return Err(MlError::Load("the CoreML helper path is not absolute"));
    }
    if !is_executable_file(p) {
        return Err(MlError::ModelMissing(HELPER_NAME.to_owned()));
    }
    Ok(p.to_path_buf())
}

/// Where the helper is: [`HELPER_ENV`] when set (an absolute path), else
/// [`HELPER_NAME`] beside the running executable. `ModelMissing(HELPER_NAME)` when no
/// executable regular file is there.
pub fn helper_path() -> Result<PathBuf, MlError> {
    match std::env::var_os(HELPER_ENV).filter(|v| !v.is_empty()) {
        Some(v) => check_helper(Path::new(&v)),
        None => {
            let exe = std::env::current_exe()
                .and_then(fs::canonicalize)
                .map_err(|_| MlError::Load("no executable path"))?;
            check_helper(&exe.with_file_name(HELPER_NAME))
        }
    }
}

/// A private directory for one call, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, MlError> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let base = std::env::temp_dir();
        if !base.is_absolute() {
            return Err(MlError::Load("no temp directory"));
        }
        for _ in 0..8 {
            let p = base.join(format!(
                "gmclip-asr-{}-{nanos}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            // not recursive: a directory someone else made at this name is not used
            let mut b = fs::DirBuilder::new();
            b.recursive(false);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            if b.create(&p).is_ok() {
                return Ok(Scratch(p));
            }
        }
        Err(MlError::Load("cannot create a temp directory"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 16 kHz mono 16-bit PCM WAV of `pcm` scaled by `gain` (clipped at full scale).
fn wav_bytes(pcm: &[f32], gain: f32) -> Result<Vec<u8>, MlError> {
    let data = u32::try_from(pcm.len() * 2)
        .ok()
        .filter(|n| *n <= u32::MAX - 36)
        .ok_or(MlError::Invalid("audio too long for one call"))?;
    let mut out = Vec::with_capacity(44 + pcm.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&VOICE_RATE.to_le_bytes());
    out.extend_from_slice(&(VOICE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for v in pcm {
        let x = v * gain;
        let x = if x.is_finite() {
            x.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        out.extend_from_slice(&((x * 32767.0).round() as i16).to_le_bytes());
    }
    Ok(out)
}

/// The helper's result (`wordTimings`: `word`, `startTime`, `endTime` in seconds from the
/// start of the audio, `confidence`) as words on the source clock: empty words dropped,
/// times kept inside the `samples` the helper was given, words in time order.
pub fn parse_words(json: &[u8], samples: usize, offset: Flicks) -> Result<Vec<AsrWord>, MlError> {
    let bad = || MlError::Backend("the CoreML helper's result");
    let v: serde_json::Value = serde_json::from_slice(json).map_err(|_| bad())?;
    let timings = v
        .get("wordTimings")
        .and_then(|w| w.as_array())
        .ok_or_else(bad)?;
    let len = samples as i64;
    let at = |secs: f64| -> i64 {
        // a time the helper could not have meant (NaN, negative, past the end) lands on
        // the nearest end of the audio
        if secs.is_nan() {
            return 0;
        }
        ((secs * f64::from(VOICE_RATE)).round() as i64).clamp(0, len)
    };
    let mut words = Vec::with_capacity(timings.len());
    for t in timings {
        let text = t
            .get("word")
            .and_then(|w| w.as_str())
            .ok_or_else(bad)?
            .trim();
        let start = t
            .get("startTime")
            .and_then(|x| x.as_f64())
            .ok_or_else(bad)?;
        let end = t.get("endTime").and_then(|x| x.as_f64()).ok_or_else(bad)?;
        if text.is_empty() {
            continue;
        }
        let s = at(start);
        let e = at(end).max(s);
        words.push(AsrWord {
            text: text.to_owned(),
            start: Flicks(offset.0 + samples_to_flicks(s, VOICE_RATE).0),
            end: Flicks(offset.0 + samples_to_flicks(e, VOICE_RATE).0),
            confidence: t
                .get("confidence")
                .and_then(|c| c.as_f64())
                .filter(|c| c.is_finite())
                .map(|c| c.clamp(0.0, 1.0) as f32),
        });
    }
    // stable: words the helper timed together keep the order it said them in
    words.sort_by_key(|w| w.start);
    Ok(words)
}

/// The largest result file read (a day of speech is under 20 MB).
const MAX_RESULT_BYTES: u64 = 256 << 20;

/// What the last run took, for the execution report (no content, no paths).
#[derive(Copy, Clone, Debug)]
struct RunFacts {
    audio_s: f64,
    wall_s: f64,
    attempts: u32,
}

/// The ASR backend.
pub struct CoremlParakeetAsr {
    helper: PathBuf,
    /// The verified model directory, canonical.
    model_dir: PathBuf,
    model: VerifiedModel,
    /// What the model files looked like when they were last verified.
    verified: Mutex<Option<Stamp>>,
    revision: String,
    timeout: Duration,
    /// One helper at a time: each holds the whole model in memory.
    running: Mutex<()>,
    last: Mutex<Option<RunFacts>>,
}

impl std::fmt::Debug for CoremlParakeetAsr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoremlParakeetAsr")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl CoremlParakeetAsr {
    /// The engine over a helper (an absolute path to an executable regular file) and the
    /// verified CoreML model directory. Nothing is started until the first call.
    pub fn new(helper: &Path, model: &VerifiedModel) -> Result<Self, MlError> {
        if model.entry.id != PARAKEET_TDT_V3_COREML.id {
            return Err(MlError::Invalid("not the CoreML Parakeet model"));
        }
        let helper = check_helper(helper)?;
        if !model.dir.is_absolute() {
            return Err(MlError::Load("the model directory is not absolute"));
        }
        // canonical: the sandbox profile matches real paths (macOS's temp directory and
        // `/tmp` are links)
        let model_dir = fs::canonicalize(&model.dir)
            .map_err(|_| MlError::ModelMissing(PARAKEET_TDT_V3_COREML.id.to_owned()))?;
        if model_dir.file_name().and_then(|n| n.to_str()) != Some(FLUIDAUDIO_FOLDER)
            || model_dir.parent().is_none()
        {
            return Err(MlError::Invalid(
                "the CoreML model directory is not named as the helper needs",
            ));
        }
        Ok(Self {
            helper,
            model_dir,
            verified: Mutex::new(model.stamp()),
            model: model.clone(),
            revision: revision(),
            timeout: RUN_TIMEOUT,
            running: Mutex::new(()),
            last: Mutex::new(None),
        })
    }

    /// The helper's command line for one WAV and one result file.
    fn command(&self, scratch: &Path, wav: &Path, json: &Path) -> Command {
        #[cfg(target_os = "macos")]
        let mut c = {
            let mut c = Command::new(SANDBOX_EXEC);
            let mut models = OsString::from("MODELS=");
            // `new` checked that the directory has a parent
            models.push(self.model_dir.parent().unwrap_or(&self.model_dir));
            c.arg("-D")
                .arg(models)
                .arg("-p")
                .arg(SANDBOX_PROFILE)
                .arg(&self.helper);
            c
        };
        #[cfg(not(target_os = "macos"))]
        let mut c = Command::new(&self.helper);
        c.arg("transcribe")
            .arg(wav)
            .args(["--model-version", "v3", "--encoder-precision", "int8"])
            .arg("--word-timestamps")
            .arg("--output-json")
            .arg(json)
            .arg("--model-dir")
            .arg(&self.model_dir);
        // no tokens, proxies or anything else of the user's reaches the helper
        c.env_clear();
        for key in ["HOME", "TMPDIR"] {
            if let Some(v) = std::env::var_os(key) {
                c.env(key, v);
            }
        }
        c.current_dir(scratch)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        c
    }

    /// Runs the helper once and waits for it, killing it on cancel or at `deadline`.
    fn run_once(
        &self,
        scratch: &Path,
        wav: &Path,
        json: &Path,
        cancel: Option<&CancelToken>,
        deadline: Instant,
    ) -> Result<(), MlError> {
        let mut child = self
            .command(scratch, wav, json)
            .spawn()
            .map_err(|_| MlError::Backend("starting the CoreML helper"))?;
        let stop = |child: &mut std::process::Child| {
            let _ = child.kill();
            let _ = child.wait();
        };
        loop {
            match child.try_wait() {
                Ok(Some(st)) if st.success() => return Ok(()),
                Ok(Some(_)) => return Err(MlError::Backend("the CoreML helper failed")),
                Ok(None) => {}
                Err(_) => {
                    stop(&mut child);
                    return Err(MlError::Backend("waiting for the CoreML helper"));
                }
            }
            if cancel.is_some_and(CancelToken::is_cancelled) {
                stop(&mut child);
                return Err(MlError::Cancelled);
            }
            if Instant::now() >= deadline {
                stop(&mut child);
                return Err(MlError::Backend("the CoreML helper timed out"));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The model files are still the ones that were verified: untouched since, or
    /// verified again now. The helper loads them from disk on every call.
    fn check_models(&self) -> Result<(), MlError> {
        let now = self.model.stamp();
        let mut seen = self.verified.lock().unwrap_or_else(|p| p.into_inner());
        if now.is_some() && *seen == now {
            return Ok(());
        }
        *seen = None;
        self.model.verify_again()?;
        *seen = self.model.stamp();
        Ok(())
    }

    /// Words of `pcm` heard at `gain`, on the source clock.
    fn hear(
        &self,
        pcm: &[f32],
        offset: Flicks,
        gain: f32,
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<AsrWord>, MlError> {
        let cancelled = || cancel.is_some_and(CancelToken::is_cancelled);
        if cancelled() {
            return Err(MlError::Cancelled);
        }
        if pcm.len() < MIN_SAMPLES {
            return Ok(Vec::new());
        }
        // one helper at a time; a cancel does not wait for the one running
        let _one = loop {
            match self.running.try_lock() {
                Ok(g) => break g,
                Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if cancelled() {
                        return Err(MlError::Cancelled);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        };
        self.check_models()?;
        let scratch = Scratch::new()?;
        let wav = scratch.0.join("in.wav");
        let json = scratch.0.join("out.json");
        {
            let bytes = wav_bytes(pcm, gain)?;
            let mut o = fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            let mut f = o
                .open(&wav)
                .map_err(|_| MlError::Load("cannot write the audio for the CoreML helper"))?;
            f.write_all(&bytes)
                .and_then(|()| f.flush())
                .map_err(|_| MlError::Load("cannot write the audio for the CoreML helper"))?;
        }
        let audio_s = pcm.len() as f64 / f64::from(VOICE_RATE);
        let began = Instant::now();
        let mut attempts = 0u32;
        let words = loop {
            attempts += 1;
            let _ = fs::remove_file(&json);
            let deadline = Instant::now() + self.timeout + Duration::from_secs_f64(audio_s);
            self.run_once(&scratch.0, &wav, &json, cancel, deadline)?;
            let read = fs::symlink_metadata(&json)
                .ok()
                .filter(|m| m.file_type().is_file() && m.len() <= MAX_RESULT_BYTES)
                .and_then(|_| fs::read(&json).ok())
                .ok_or(MlError::Backend("the CoreML helper wrote no result"))
                .and_then(|bytes| parse_words(&bytes, pcm.len(), offset));
            match read {
                Ok(w) => break w,
                // the helper exits 0 when it failed; one more try, as transcribe-anything does
                Err(_) if attempts < 2 && !cancelled() => {}
                Err(e) => return Err(e),
            }
        };
        if let Ok(mut g) = self.last.lock() {
            *g = Some(RunFacts {
                audio_s,
                wall_s: began.elapsed().as_secs_f64(),
                attempts,
            });
        }
        Ok(words)
    }
}

impl Asr for CoremlParakeetAsr {
    fn id(&self) -> AsrModelId {
        AsrModelId(PARAKEET_TDT_V3_COREML.id.to_owned())
    }

    fn revision(&self) -> String {
        self.revision.clone()
    }

    /// The whole buffer in one helper run (the helper windows it), then one chunk: its
    /// words are final when the process ends, not before.
    fn transcribe_streaming(
        &self,
        pcm: &[f32],
        offset: Flicks,
        cancel: &CancelToken,
        on_chunk: &mut dyn FnMut(AsrChunk<'_>),
    ) -> Result<Vec<AsrWord>, MlError> {
        let words = self.hear(pcm, offset, ParakeetAsr::speech_gain(pcm), Some(cancel))?;
        on_chunk(AsrChunk {
            index: 0,
            of: 1,
            words: &words,
            final_until: Flicks(offset.0 + samples_to_flicks(pcm.len() as i64, VOICE_RATE).0),
        });
        Ok(words)
    }

    fn transcribe_window(
        &self,
        pcm: &[f32],
        offset: Flicks,
        gain: f32,
    ) -> Result<Vec<AsrWord>, MlError> {
        if pcm.len() > WINDOW_SAMPLES {
            return Err(MlError::Invalid("window longer than the model window"));
        }
        if !(gain.is_finite() && gain > 0.0) {
            return Err(MlError::Invalid("gain"));
        }
        self.hear(pcm, offset, gain, None)
    }

    /// The same level normalisation as the ONNX engine: it is the model's log-mel front
    /// end that drops quiet voices, whichever runtime runs it.
    fn input_gain(&self, pcm: &[f32]) -> f32 {
        ParakeetAsr::speech_gain(pcm)
    }

    fn execution_report(&self) -> EpReport {
        let mut lines = vec![
            format!(
                "requested: CoreML (int8 encoder) in the {HELPER_NAME} helper process, FluidAudio {}, one process per call",
                &FLUIDAUDIO_COMMIT[..8]
            ),
            "compute units: FluidAudio's defaults; CoreML places each model on CPU, GPU or Neural Engine and reports no per-node assignment".to_owned(),
        ];
        if let Ok(g) = self.last.lock()
            && let Some(r) = *g
        {
            lines.push(format!(
                "last run: {:.1} s of audio in {:.2} s wall, model load included ({:.0}x real time), {} attempt(s)",
                r.audio_s,
                r.wall_s,
                r.audio_s / r.wall_s.max(1e-6),
                r.attempts
            ));
        }
        EpReport { lines }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: i64 = 705_600_000;

    /// The helper's own output for a 95 s window, cut to its head and tail (the words and
    /// times are the real run's; `/tmp/gmasr/o.json`).
    const FIXTURE: &str = r#"{
      "audioFile" : "\/private\/tmp\/in.wav",
      "confidence" : 0.9434282,
      "durationSeconds" : 95,
      "mode" : "batch",
      "modelVersion" : "v3",
      "processingTimeSeconds" : 0.600193977355957,
      "rtfx" : 158.28217,
      "text" : "It was sequential. Oops.",
      "wordTimings" : [
        { "confidence" : 0.9871, "endTime" : 0.48, "startTime" : 0.32, "word" : "It" },
        { "confidence" : 0.9968, "endTime" : 0.64, "startTime" : 0.48, "word" : "was" },
        { "confidence" : 0.8402, "endTime" : 1.52, "startTime" : 0.72, "word" : "sequential." },
        { "confidence" : 0.5, "endTime" : 1.6, "startTime" : 1.6, "word" : "  " },
        { "confidence" : 1.7, "endTime" : 99.0, "startTime" : 94.8, "word" : " Oops. " }
      ]
    }"#;

    #[test]
    fn the_helpers_json_becomes_words_on_the_source_clock() {
        let offset = Flicks(10 * SEC);
        let w = parse_words(FIXTURE.as_bytes(), 95 * 16_000, offset).unwrap();
        let text: Vec<&str> = w.iter().map(|x| x.text.as_str()).collect();
        // the blank word is dropped, the padded one trimmed
        assert_eq!(text, ["It", "was", "sequential.", "Oops."]);
        assert_eq!(w[0].start, Flicks(10 * SEC + SEC * 32 / 100));
        assert_eq!(w[0].end, Flicks(10 * SEC + SEC * 48 / 100));
        assert_eq!(w[2].end, Flicks(10 * SEC + SEC * 152 / 100));
        assert_eq!(w[0].confidence, Some(0.9871));
        // a word cannot end past the audio it was heard in, nor be surer than sure
        assert_eq!(w[3].start, Flicks(10 * SEC + SEC * 948 / 10));
        assert_eq!(w[3].end, Flicks(10 * SEC + 95 * SEC));
        assert_eq!(w[3].confidence, Some(1.0));
        assert!(w.windows(2).all(|p| p[0].start <= p[1].start));
        assert!(w.iter().all(|x| x.start <= x.end));
    }

    #[test]
    fn odd_results_are_ordered_and_kept_inside_the_audio() {
        let j = br#"{"wordTimings":[
            {"word":"b","startTime":2.0,"endTime":1.0},
            {"word":"a","startTime":-3.0,"endTime":0.5,"confidence":null},
            {"word":"c","startTime":2.0,"endTime":2.5}]}"#;
        let w = parse_words(j, 16_000 * 2, Flicks::ZERO).unwrap();
        let text: Vec<&str> = w.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(text, ["a", "b", "c"]);
        assert_eq!((w[0].start, w[0].end), (Flicks(0), Flicks(SEC / 2)));
        // an end before its start is the start; ties keep the helper's order
        assert_eq!((w[1].start, w[1].end), (Flicks(2 * SEC), Flicks(2 * SEC)));
        assert_eq!((w[2].start, w[2].end), (Flicks(2 * SEC), Flicks(2 * SEC)));
        assert_eq!(w[0].confidence, None);
        // no speech is a result, not an error
        assert!(
            parse_words(br#"{"text":"","wordTimings":[]}"#, 16_000, Flicks::ZERO)
                .unwrap()
                .is_empty()
        );
        for bad in [
            &b""[..],
            b"{",
            b"[]",
            br#"{"text":"x"}"#,
            br#"{"wordTimings":{}}"#,
            br#"{"wordTimings":[{"word":"x","startTime":"0","endTime":1}]}"#,
            br#"{"wordTimings":[{"startTime":0,"endTime":1}]}"#,
        ] {
            assert_eq!(
                parse_words(bad, 16_000, Flicks::ZERO).unwrap_err(),
                MlError::Backend("the CoreML helper's result")
            );
        }
    }

    #[test]
    fn the_wav_is_16k_mono_16_bit() {
        let b = wav_bytes(&[0.0, 0.5, -1.0, 4.0, f32::NAN], 1.0).unwrap();
        assert_eq!(b.len(), 44 + 10);
        assert_eq!(&b[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), 36 + 10);
        assert_eq!(&b[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes(b[20..22].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(b[22..24].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(b[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(b[28..32].try_into().unwrap()), 32_000);
        assert_eq!(u16::from_le_bytes(b[34..36].try_into().unwrap()), 16);
        assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 10);
        let s: Vec<i16> = b[44..]
            .chunks(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(s, [0, 16_384, -32_767, 32_767, 0]);
        // the gain is applied before the 16-bit rounding
        let g = wav_bytes(&[0.001], 10.0).unwrap();
        assert_eq!(i16::from_le_bytes([g[44], g[45]]), 328);
    }

    #[test]
    fn the_revision_names_the_engine_and_its_pins() {
        let r = revision();
        assert!(
            r.starts_with("parakeet-tdt-0.6b-v3-coreml@")
                && r.ends_with("+fluidaudio-88d6d816/int8/norm1"),
            "{r}"
        );
        // a word names its revision in at most 128 bytes, with the chunker's suffixes
        assert!(r.len() + "+chunked".len() + "/span".len() <= 128, "{r}");
        assert!(!r.contains("parakeet-rs") && !r.contains("int8@"));
    }

    #[cfg(unix)]
    mod process {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        /// A model of the tests' own under the CoreML row's id: two small pins, one
        /// nested, in a folder of the name the engine wants.
        fn tiny() -> &'static crate::models::ModelEntry {
            static E: std::sync::OnceLock<crate::models::ModelEntry> = std::sync::OnceLock::new();
            E.get_or_init(|| {
                let pin = |name: &'static str, body: &[u8]| crate::models::PinnedFile {
                    name,
                    sha256: Box::leak(crate::sha256::hex(body).into_boxed_str()),
                    size: body.len() as u64,
                    upstream: "",
                };
                crate::models::ModelEntry {
                    dir: "coreml/parakeet-tdt-0.6b-v3",
                    files: Box::leak(Box::new([
                        pin("Encoder.mlmodelc/weights/weight.bin", b"weights"),
                        pin("parakeet_vocab.json", b"{}"),
                    ])),
                    ..PARAKEET_TDT_V3_COREML
                }
            })
        }

        /// A scratch cache holding [`tiny`], installed and verified.
        struct Rig {
            root: PathBuf,
            model: VerifiedModel,
        }

        impl Drop for Rig {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.root);
            }
        }

        fn new_rig(tag: &str) -> Rig {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let root = std::env::temp_dir().join(format!(
                "gmclip-coreml-test-{tag}-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            let cache = crate::models::ModelCache::new(&root).unwrap();
            for (name, body) in [
                ("Encoder.mlmodelc/weights/weight.bin", &b"weights"[..]),
                ("parakeet_vocab.json", b"{}"),
            ] {
                let src = root.join("src");
                fs::write(&src, body).unwrap();
                cache.install_local_copy(tiny(), name, &src).unwrap();
                fs::remove_file(&src).unwrap();
            }
            Rig {
                model: cache.verify(tiny()).unwrap(),
                root,
            }
        }

        /// A fake helper: a shell script whose body sees the real helper's arguments
        /// (`$1` = `transcribe`, `$2` = the WAV, `$OUT` = the `--output-json` path,
        /// `$MODELS` = the `--model-dir`).
        fn helper(rig: &Rig, body: &str) -> PathBuf {
            let p = rig.root.join("fake-helper");
            let script = format!(
                "#!/bin/sh\nHERE='{}'\nWAV=\"$2\"\nwhile [ $# -gt 0 ]; do\n  case \"$1\" in\n    --output-json) OUT=\"$2\";;\n    --model-dir) MODELS=\"$2\";;\n  esac\n  shift\ndone\n{body}\n",
                rig.root.display()
            );
            fs::write(&p, script).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            p
        }

        const TWO_WORDS: &str = r#"{"wordTimings":[{"word":"hello","startTime":0.24,"endTime":0.56,"confidence":0.9},{"word":"there","startTime":0.64,"endTime":0.96,"confidence":0.8}]}"#;

        fn second() -> Vec<f32> {
            (0..16_000).map(|i| (i as f32 * 0.05).sin() * 0.1).collect()
        }

        /// The scratch directory a fake helper said it was given (`dirname "$WAV" >
        /// "$HERE/dir"`).
        fn scratch_of(rig: &Rig) -> PathBuf {
            PathBuf::from(fs::read_to_string(rig.root.join("dir")).unwrap().trim())
        }

        #[test]
        fn a_run_gives_the_helpers_words_and_leaves_nothing_behind() {
            let rig = new_rig("ok");
            // the script records what it was given, then answers
            let h = helper(
                &rig,
                &format!(
                    concat!(
                        "printf '%s\\n' \"$WAV\" \"$OUT\" \"$MODELS\" \"$PWD\" \"${{CARGO_MANIFEST_DIR:-none}}\" > \"$HERE/seen\"\n",
                        "wc -c < \"$WAV\" >> \"$HERE/seen\"\n",
                        "D=$(dirname \"$WAV\")\n",
                        "stat -c '%a' \"$D\" >> \"$HERE/seen\" 2>/dev/null || stat -f '%Lp' \"$D\" >> \"$HERE/seen\"\n",
                        "echo transcript-on-stdout\n",
                        "printf '%s' '{}' > \"$OUT\""
                    ),
                    TWO_WORDS
                ),
            );
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            assert_eq!(asr.id(), AsrModelId("parakeet-tdt-0.6b-v3-coreml".into()));
            assert_eq!(asr.revision(), revision());
            let pcm = second();
            let mut chunks = Vec::new();
            let words = asr
                .transcribe_streaming(
                    &pcm,
                    Flicks(5 * SEC),
                    &CancelToken::default(),
                    &mut |c: AsrChunk<'_>| {
                        chunks.push((c.index, c.of, c.words.to_vec(), c.final_until));
                    },
                )
                .unwrap();
            assert_eq!(words.len(), 2);
            assert_eq!(words[0].text, "hello");
            assert_eq!(words[0].start, Flicks(5 * SEC + SEC * 24 / 100));
            assert_eq!(words[1].end, Flicks(5 * SEC + SEC * 96 / 100));
            // streaming callers see the words once, final to the end of the audio
            assert_eq!(chunks.len(), 1);
            assert_eq!(chunks[0], (0, 1, words.clone(), Flicks(6 * SEC)));

            let seen = fs::read_to_string(rig.root.join("seen")).unwrap();
            let seen: Vec<&str> = seen.lines().map(str::trim).collect();
            let (wav, out, models, cwd) = (
                Path::new(seen[0]),
                Path::new(seen[1]),
                Path::new(seen[2]),
                seen[3],
            );
            assert!(wav.is_absolute() && out.is_absolute() && models.is_absolute());
            assert_eq!(wav.parent(), out.parent());
            assert_eq!(models, fs::canonicalize(&rig.model.dir).unwrap());
            // it runs in its own scratch directory
            let scratch = wav.parent().unwrap().file_name().unwrap();
            assert!(cwd.ends_with(scratch.to_str().unwrap()), "{cwd}");
            // the user's environment does not reach the helper (cargo sets this one for
            // the test itself)
            assert_eq!(seen[4], "none");
            // a 44-byte header and 16-bit samples, in a directory only the user can open
            assert_eq!(seen[5], (44 + 2 * pcm.len()).to_string());
            assert_eq!(seen[6], "700");
            // and the directory is gone
            assert!(!wav.parent().unwrap().exists());

            let report = asr.execution_report().lines.join("\n");
            assert!(report.contains("CoreML") && report.contains("last run: 1.0 s of audio"));
            assert!(!report.contains("hello") && !report.contains(seen[0]));
            // the arbiter's probe takes the same path, at the gain it is given
            let probe = asr.transcribe_window(&pcm, Flicks::ZERO, 2.0).unwrap();
            assert_eq!(probe[1].text, "there");
            assert_eq!(probe[0].start, Flicks(SEC * 24 / 100));
            assert_eq!(asr.input_gain(&pcm), ParakeetAsr::speech_gain(&pcm));
        }

        #[test]
        fn a_helper_that_fails_is_an_error_and_is_not_run_again() {
            let rig = new_rig("exit");
            let h = helper(
                &rig,
                "echo run >> \"$HERE/runs\"\ndirname \"$WAV\" > \"$HERE/dir\"\nexit 3",
            );
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            assert_eq!(
                asr.transcribe(&second(), Flicks::ZERO, &CancelToken::default())
                    .unwrap_err(),
                MlError::Backend("the CoreML helper failed")
            );
            assert_eq!(fs::read_to_string(rig.root.join("runs")).unwrap(), "run\n");
            // the audio is removed after an error too
            let dir = scratch_of(&rig);
            assert!(dir.is_absolute() && !dir.exists(), "{dir:?}");
        }

        #[test]
        fn a_missing_result_is_tried_once_more() {
            // the helper exits 0 without a result the first time (as the real one does
            // when a load fails), and answers the second
            let rig = new_rig("retry");
            let h = helper(
                &rig,
                &format!(
                    "echo run >> \"$HERE/runs\"\nif [ \"$(wc -l < \"$HERE/runs\")\" -ge 2 ]; then printf '%s' '{TWO_WORDS}' > \"$OUT\"; fi"
                ),
            );
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            let words = asr
                .transcribe(&second(), Flicks::ZERO, &CancelToken::default())
                .unwrap();
            assert_eq!(words.len(), 2);
            assert_eq!(
                fs::read_to_string(rig.root.join("runs")).unwrap(),
                "run\nrun\n"
            );
            assert!(
                asr.execution_report()
                    .lines
                    .iter()
                    .any(|l| l.ends_with("2 attempt(s)"))
            );

            // never a result: two runs, then the error
            let rig = new_rig("never");
            let h = helper(&rig, "echo run >> \"$HERE/runs\"");
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            assert_eq!(
                asr.transcribe(&second(), Flicks::ZERO, &CancelToken::default())
                    .unwrap_err(),
                MlError::Backend("the CoreML helper wrote no result")
            );
            assert_eq!(
                fs::read_to_string(rig.root.join("runs")).unwrap(),
                "run\nrun\n"
            );

            // a result that is not the helper's JSON is the same failure
            let rig = new_rig("garbage");
            let h = helper(&rig, "echo run >> \"$HERE/runs\"\necho '{' > \"$OUT\"");
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            assert_eq!(
                asr.transcribe(&second(), Flicks::ZERO, &CancelToken::default())
                    .unwrap_err(),
                MlError::Backend("the CoreML helper's result")
            );
            assert_eq!(
                fs::read_to_string(rig.root.join("runs")).unwrap(),
                "run\nrun\n"
            );
        }

        #[test]
        fn a_cancel_kills_the_helper() {
            let rig = new_rig("cancel");
            let h = helper(
                &rig,
                "dirname \"$WAV\" > \"$HERE/dir\"\necho $$ > \"$HERE/pid\"\nexec sleep 30",
            );
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            let cancel = CancelToken::default();
            let began = Instant::now();
            let r = std::thread::scope(|s| {
                s.spawn(|| {
                    // once the helper is up
                    while !rig.root.join("pid").exists()
                        && began.elapsed() < Duration::from_secs(20)
                    {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    cancel.cancel();
                });
                asr.transcribe(&second(), Flicks::ZERO, &cancel)
            });
            assert_eq!(r.unwrap_err(), MlError::Cancelled);
            assert!(began.elapsed() < Duration::from_secs(20));
            // the process is gone (reaped), and so is its audio
            let pid = fs::read_to_string(rig.root.join("pid")).unwrap();
            let alive = Command::new("/bin/kill")
                .args(["-0", pid.trim()])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success();
            assert!(!alive, "the helper outlived its cancel");
            let dir = scratch_of(&rig);
            assert!(dir.is_absolute() && !dir.exists(), "{dir:?}");
            // a token cancelled beforehand starts nothing
            fs::remove_file(rig.root.join("pid")).unwrap();
            assert_eq!(
                asr.transcribe(&second(), Flicks::ZERO, &cancel)
                    .unwrap_err(),
                MlError::Cancelled
            );
            assert!(!rig.root.join("pid").exists());
        }

        /// The helper reads the models from disk on every call: a set touched since it
        /// was verified is verified again first, and one that is no longer the pins never
        /// reaches the helper.
        #[test]
        fn models_changed_after_the_check_are_checked_again() {
            let rig = new_rig("changed");
            let h = helper(
                &rig,
                &format!("echo run >> \"$HERE/runs\"\nprintf '%s' '{TWO_WORDS}' > \"$OUT\""),
            );
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            let hear = || asr.transcribe(&second(), Flicks::ZERO, &CancelToken::default());
            let runs =
                || fs::read_to_string(rig.root.join("runs")).map_or(0, |s| s.lines().count());
            assert_eq!(hear().unwrap().len(), 2);
            assert_eq!(runs(), 1);
            let vocab = rig.model.dir.join("parakeet_vocab.json");
            // other bytes of the same length
            fs::write(&vocab, b"[]").unwrap();
            assert_eq!(
                hear().unwrap_err(),
                MlError::Refused(crate::models::NOT_OUR_MODEL)
            );
            // a file gone, and a file that is not a pin beside them
            fs::remove_file(&vocab).unwrap();
            assert!(matches!(hear(), Err(MlError::ModelMissing(_))));
            assert_eq!(runs(), 1);
            // the pins back (a new file: new times), and it hears again
            fs::write(&vocab, b"{}").unwrap();
            assert_eq!(hear().unwrap().len(), 2);
            assert_eq!(hear().unwrap().len(), 2);
            assert_eq!(runs(), 3);
        }

        #[test]
        fn a_helper_that_hangs_is_stopped_at_the_deadline() {
            let rig = new_rig("hang");
            let h = helper(&rig, "exec sleep 30");
            let mut asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            asr.timeout = Duration::from_millis(200);
            let began = Instant::now();
            assert_eq!(
                asr.transcribe(&second(), Flicks::ZERO, &CancelToken::default())
                    .unwrap_err(),
                MlError::Backend("the CoreML helper timed out")
            );
            assert!(began.elapsed() < Duration::from_secs(20));
        }

        #[test]
        fn audio_too_short_for_the_helper_has_no_words_and_starts_nothing() {
            let rig = new_rig("short");
            let h = helper(&rig, "echo run >> \"$HERE/runs\"");
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            let mut chunks = 0;
            for n in [0, 1, MIN_SAMPLES - 1] {
                let w = asr
                    .transcribe_streaming(
                        &vec![0.1; n],
                        Flicks::ZERO,
                        &CancelToken::default(),
                        &mut |_| chunks += 1,
                    )
                    .unwrap();
                assert!(w.is_empty());
            }
            // a streaming caller still hears that the audio is done
            assert_eq!(chunks, 3);
            assert!(!rig.root.join("runs").exists());
            // the probe refuses what the helper would chunk, and a gain that is not one
            assert_eq!(
                asr.transcribe_window(&vec![0.0; WINDOW_SAMPLES + 1], Flicks::ZERO, 1.0)
                    .unwrap_err(),
                MlError::Invalid("window longer than the model window")
            );
            for gain in [0.0, -1.0, f32::NAN, f32::INFINITY] {
                assert_eq!(
                    asr.transcribe_window(&second(), Flicks::ZERO, gain)
                        .unwrap_err(),
                    MlError::Invalid("gain")
                );
            }
            assert!(!rig.root.join("runs").exists());
        }

        #[test]
        fn the_helper_must_be_an_absolute_executable_file_and_the_model_ours() {
            let rig = new_rig("new");
            let h = helper(&rig, "true");
            assert!(matches!(
                CoremlParakeetAsr::new(Path::new("fake-helper"), &rig.model),
                Err(MlError::Load(_))
            ));
            assert_eq!(
                CoremlParakeetAsr::new(&rig.root.join("absent"), &rig.model).unwrap_err(),
                MlError::ModelMissing(HELPER_NAME.into())
            );
            // not executable
            let plain = rig.root.join("plain");
            fs::write(&plain, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&plain, fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(
                CoremlParakeetAsr::new(&plain, &rig.model).unwrap_err(),
                MlError::ModelMissing(HELPER_NAME.into())
            );
            // a link to the helper is not the helper
            let link = rig.root.join("link");
            std::os::unix::fs::symlink(&h, &link).unwrap();
            assert_eq!(
                CoremlParakeetAsr::new(&link, &rig.model).unwrap_err(),
                MlError::ModelMissing(HELPER_NAME.into())
            );
            // another model's directory, or one the helper would not find
            let other = VerifiedModel {
                entry: &crate::models::PARAKEET_TDT_V3_INT8,
                dir: rig.model.dir.clone(),
            };
            assert!(matches!(
                CoremlParakeetAsr::new(&h, &other),
                Err(MlError::Invalid(_))
            ));
            let misnamed = rig.root.join("coreml").join("parakeet");
            fs::create_dir_all(&misnamed).unwrap();
            assert_eq!(
                rig.model.dir,
                rig.root.join("coreml").join(FLUIDAUDIO_FOLDER)
            );
            let misnamed = VerifiedModel {
                entry: &PARAKEET_TDT_V3_COREML,
                dir: misnamed,
            };
            assert!(matches!(
                CoremlParakeetAsr::new(&h, &misnamed),
                Err(MlError::Invalid(_))
            ));
            CoremlParakeetAsr::new(&h, &rig.model).unwrap();
        }

        /// The sandbox the helper runs in on macOS: no network, no writes beside the models.
        #[cfg(target_os = "macos")]
        #[test]
        fn the_helper_cannot_reach_the_network_or_write_beside_the_models() {
            let rig = new_rig("sandbox");
            // something local to connect to, so the test needs no network of its own
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            // tries to replace the model folder (as FluidAudio's loader does after a
            // failed load), to add one beside it, and to open a socket; reports each
            let h = helper(
                &rig,
                &format!(
                    concat!(
                        "R=''\n",
                        "rm -rf \"$MODELS\" 2>/dev/null && R=\"$R removed\"\n",
                        "mkdir \"$(dirname \"$MODELS\")/other\" 2>/dev/null && R=\"$R created\"\n",
                        ": 2>/dev/null > \"$MODELS/x\" && R=\"$R wrote\"\n",
                        "/usr/bin/nc -z -w 2 127.0.0.1 {} 2>/dev/null && R=\"$R connected\"\n",
                        "printf '{{\"wordTimings\":[{{\"word\":\"did:%s\",\"startTime\":0,\"endTime\":0.1}}]}}' \"$R\" > \"$OUT\""
                    ),
                    port
                ),
            );
            let asr = CoremlParakeetAsr::new(&h, &rig.model).unwrap();
            let w = asr
                .transcribe(&second(), Flicks::ZERO, &CancelToken::default())
                .unwrap();
            assert_eq!(w[0].text, "did:");
            drop(listener);
            rig.model.verify_again().unwrap();
            assert!(!rig.model.dir.join("x").exists());
            assert!(!rig.root.join("coreml").join("other").exists());
        }
    }
}
