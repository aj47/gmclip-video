//! The speech models on first run (SPEC §9 R-ML-3; coordinator 2026-10-15): they live in
//! `~/Library/Caches/gmclip` (never in the app bundle). When they are missing, the
//! transcript pane offers "Download speech model (N MB)" — **a click, never a silent
//! download** — which fetches the missing pinned files of the register
//! (`gmclip_ml::models::REGISTER`), over HTTPS only, with the OS's curl by absolute path
//! (`/usr/bin/curl`; Windows `System32\curl.exe`, no shell), and installs each through
//! `ModelCache::install_local_copy`, which refuses any file whose size or SHA-256 is not
//! the pin. The ONNX Runtime archive is hash-checked before its one dylib is extracted.
//! Until R-ML-3's CDN exists the URLs are the register's upstreams; the Windows ONNX
//! Runtime also has a mirror ([`ORT_1_30_0_NUGET`]) for when its upstream cannot be
//! fetched.
//!
//! **Required and extras** (decision 0060). The register is split by what this platform's
//! default speech engine (`gmclip_ml::engine`) cannot run without:
//!
//! - *required*: on macOS arm64 the CoreML model set; elsewhere the int8 ONNX set and the
//!   platform's ONNX Runtime. `installed` means these are all in the cache, verified. A
//!   download fetches them first, and fails if one cannot be had.
//! - *extras*: everything else this machine can use (Silero VAD, the aligner, MiniLM; on
//!   a Mac also the ONNX engine's set and ONNX Runtime, the fallback engine). They are
//!   fetched after the required files, best effort: an extra that cannot be fetched is
//!   reported in the status (`extras_unavailable`) and neither fails the download nor
//!   holds back `installed`.
//!
//! On a Mac every extra runs on ONNX Runtime, whose pinned archive may be gone (404 since
//! 2026-11-18, no mirror of the macOS dylib). So there the extras are counted in `bytes`
//! only while ONNX Runtime is in the cache. While it is not, a download ends by trying
//! its archive once: refused, that is reported and nothing else of the extras is fetched;
//! should it come, the download goes on to the extras that waited for it. `bytes`/`mb`
//! are what a download started now is sure to fetch (today: all it fetches), and
//! `extras_bytes` what it could fetch beyond that. A download asked for when only that
//! try is left (a click on a Mac that has its speech model) makes the try and, refused,
//! ends `failed` with the reason: nothing was downloaded.
//!
//! A CoreML file is first looked for in FluidAudio's own model folder
//! (`~/Library/Application Support/FluidAudio/Models/parakeet-tdt-0.6b-v3/`): a copy
//! there is installed by the same rule (size and SHA-256 are the pin) and not downloaded.
//! The CoreML helper is never downloaded: the status says whether it was found.
//!
//! Lane S (SPEC §12.5 "size, licence, metered warning, resumable"): the setup sheet starts
//! the download when it opens (a human opened it). Each file is fetched into
//! `<cache>/.partial/` and kept there on a failure or a pause, so the next start resumes
//! it (`curl -C -`) instead of starting over; **Pause** stops the transfer.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gmclip_ml::engine::{self, Engine};
use gmclip_ml::models::{
    ModelCache, ModelEntry, ORT_1_30_0_MACOS_ARM64, ORT_1_30_0_WINDOWS_X64, PARAKEET_TDT_V3_COREML,
    PinnedFile, REGISTER,
};
use serde_json::{Value, json};

use crate::core::AppCore;
use crate::error::{AppError, AppResult};

/// An ONNX Runtime row comes as Microsoft's archive: its file name in `.partial/`, its
/// sha256 (the register's `source` line names it) and the one member extracted.
struct OrtArchive {
    partial: &'static str,
    sha256: &'static str,
    member: &'static str,
    /// Where else Microsoft publishes the same file, for when the upstream is not there.
    mirror: Option<OrtMirror>,
}

/// Another archive from the same publisher that holds the pinned file, byte for byte.
/// The archive is hash-checked like the upstream one, and the file taken from it still
/// has to pass `ModelCache::install_local_copy` (the register's size and SHA-256).
struct OrtMirror {
    url: &'static str,
    partial: &'static str,
    sha256: &'static str,
    size: u64,
    member: &'static str,
}

/// Microsoft.ML.OnnxRuntime 1.30.0 on nuget.org. Its `runtimes/win-x64/native/
/// onnxruntime.dll` is the register's Windows DLL (same SHA-256, checked 2026-11-18, a
/// day `github.com/microsoft/onnxruntime` answered 404). Its macOS dylib is a different
/// file from the pinned one, so macOS has no mirror. The package is 157 MB, all
/// platforms, where the upstream archive is 16 MB: it is fetched only when the upstream
/// answers with an HTTP error.
const ORT_1_30_0_NUGET: OrtMirror = OrtMirror {
    url: "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.30.0/microsoft.ml.onnxruntime.1.30.0.nupkg",
    partial: "ort-nuget.nupkg",
    sha256: "30df119bd9164eaa187666d93147448fdd4a9a1a3caf83f1505daf7af2d1c5d2",
    size: 157_230_753,
    member: "runtimes/win-x64/native/onnxruntime.dll",
};

fn ort_archive(e: &ModelEntry) -> Option<OrtArchive> {
    // by id, not by address: a `const` has no one address, so `ptr::eq` against it holds
    // only where the compiler happens to share the promoted value
    if e.id == ORT_1_30_0_MACOS_ARM64.id {
        Some(OrtArchive {
            partial: "ort.tgz",
            sha256: "6ebb5062a934537c352937821f9fe9718e7de1a2db1122a93dd363ffd53a7012",
            member: "onnxruntime-osx-arm64-1.30.0/lib/libonnxruntime.1.30.0.dylib",
            mirror: None,
        })
    } else if e.id == ORT_1_30_0_WINDOWS_X64.id {
        Some(OrtArchive {
            partial: "ort-win-x64.zip",
            sha256: "c6ba983baf5681af108599675d2a89c2d145512d02de28aed0bff177cd0ba949",
            member: "onnxruntime-win-x64-1.30.0/lib/onnxruntime.dll",
            mirror: Some(ORT_1_30_0_NUGET),
        })
    } else {
        None
    }
}

/// One archive to fetch: where from, its file name in `.partial/`, its pin, and the
/// member wanted from it. `size` is known for a mirror (a whole file is not fetched again).
struct OrtFetch<'a> {
    url: &'a str,
    partial: &'a str,
    sha256: &'a str,
    size: Option<u64>,
    member: &'a str,
}

/// Why an archive was not fetched. `gone`: the server answered with an HTTP error, so the
/// file is not there and trying again does not change that. Anything else (the network,
/// a pause, a wrong hash, the disk) leaves `gone` false.
struct OrtFail {
    message: String,
    gone: bool,
}

impl From<String> for OrtFail {
    fn from(message: String) -> Self {
        OrtFail {
            message,
            gone: false,
        }
    }
}

/// curl's exit code, under `-f`, when the server answers with an HTTP error (a 404).
/// Not every curl says so: curl 8.7.1 (macOS 26) exits 56 on GitHub's HTTP/2 404, so the
/// HTTP status curl reports ([`Transfer::http`]) is read as well.
const CURL_HTTP_ERROR: i32 = 22;

/// How a transfer ended: curl's exit status and the last HTTP status the server gave.
#[derive(Copy, Clone, Debug)]
struct Transfer {
    status: std::process::ExitStatus,
    http: Option<u16>,
}

impl Transfer {
    fn success(&self) -> bool {
        self.status.success()
    }

    /// The server answered with an HTTP error: the file is not there.
    fn refused(&self) -> bool {
        refused(self.status.success(), self.status.code(), self.http)
    }
}

fn refused(success: bool, exit: Option<i32>, http: Option<u16>) -> bool {
    !success && (exit == Some(CURL_HTTP_ERROR) || http.is_some_and(|c| c >= 400))
}

/// Fetches one archive into `<tmp>/<partial>`, checks its hash and extracts `member`
/// under `<tmp>/ort`; returns the extracted file. The archive is removed once read.
fn fetch_ort_member(tmp: &Path, f: &OrtFetch, tick: &dyn Fn(u64)) -> Result<PathBuf, OrtFail> {
    let arc = tmp.join(f.partial);
    // an archive an earlier start fetched whole is not asked for again (a resume of a
    // complete file is an HTTP 416, which would read as "not there")
    let whole = std::fs::metadata(&arc).is_ok_and(|m| m.len() > 0)
        && gmclip_ml::sha256::file_hex(&arc).is_ok_and(|(h, _)| h == f.sha256);
    if !whole && let Some(t) = curl_status(f.url, &arc, f.size, tick)?.filter(|t| !t.success()) {
        return Err(OrtFail {
            message: download_failed(t.status),
            gone: t.refused(),
        });
    }
    let (h, _) = gmclip_ml::sha256::file_hex(&arc).map_err(|_| String::from("read"))?;
    if h != f.sha256 {
        // a whole archive that is not the pin is fetched again from the start
        let _ = std::fs::remove_file(&arc);
        return Err(String::from("the ONNX Runtime archive is not the pinned one").into());
    }
    let out = tmp.join("ort");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    // bsdtar detects the format (tgz on macOS, zip on Windows; a .nupkg is a zip)
    let st = std::process::Command::new(os_tool("tar"))
        .arg("-xf")
        .arg(&arc)
        .arg("-C")
        .arg(&out)
        .arg(f.member)
        .status()
        .map_err(|e| e.to_string())?;
    if !st.success() {
        return Err(String::from("extracting ONNX Runtime failed").into());
    }
    let _ = std::fs::remove_file(&arc);
    Ok(out.join(f.member))
}

/// The ONNX Runtime library for this platform, from the upstream archive. The mirror is
/// used only when the upstream is not there (the server answered with an HTTP error): a
/// transfer that broke part-way keeps its partial file and resumes from the upstream on
/// the next start, a pause stays a pause, and a wrong hash is an error. `tick` gets the
/// mirror's progress as bytes of the pinned file, `size` long.
fn fetch_ort(
    tmp: &Path,
    upstream: &str,
    a: &OrtArchive,
    size: u64,
    tick: &dyn Fn(u64),
) -> Result<PathBuf, OrtFail> {
    let first = OrtFetch {
        url: upstream,
        partial: a.partial,
        sha256: a.sha256,
        size: None,
        member: a.member,
    };
    let e = match fetch_ort_member(tmp, &first, &|_| {}) {
        Ok(p) => {
            // a mirror download an earlier start left unfinished
            if let Some(m) = &a.mirror {
                let _ = std::fs::remove_file(tmp.join(m.partial));
            }
            return Ok(p);
        }
        Err(e) => e,
    };
    let Some(m) = a.mirror.as_ref().filter(|_| e.gone) else {
        return Err(e);
    };
    // what an earlier start fetched of an upstream that has since gone
    let _ = std::fs::remove_file(tmp.join(a.partial));
    let second = OrtFetch {
        url: m.url,
        partial: m.partial,
        sha256: m.sha256,
        size: Some(m.size),
        member: m.member,
    };
    fetch_ort_member(tmp, &second, &|got| tick(mirror_share(got, m.size, size)))
}

/// `got` bytes of a mirror archive of `of` bytes, as bytes of the `size`-byte pinned file.
fn mirror_share(got: u64, of: u64, size: u64) -> u64 {
    let share = u128::from(got.min(of)) * u128::from(size) / u128::from(of.max(1));
    u64::try_from(share).unwrap_or(size)
}

/// An OS tool by absolute path (no PATH lookup): `/usr/bin/<name>`; Windows 10+ ships
/// curl and bsdtar (which reads zip too) in `%SystemRoot%\System32`.
fn os_tool(name: &str) -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot")
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| r"C:\Windows".into());
        PathBuf::from(root)
            .join("System32")
            .join(format!("{name}.exe"))
    } else {
        PathBuf::from("/usr/bin").join(name)
    }
}

static RUNNING: AtomicBool = AtomicBool::new(false);
/// Set by [`pause`]: the running transfer is stopped and the download ends "paused".
static PAUSED: AtomicBool = AtomicBool::new(false);
/// The transfer in flight, so Pause can stop it.
static CHILD: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// Where a file being downloaded waits until it is whole and checked: `<cache>/.partial/
/// <entry dir with / as _>__<name with / as _>` (outside the model folders, which the
/// loader reads; one flat folder, whatever the pin's own path).
pub fn partial_path(root: &Path, entry_dir: &str, name: &str) -> PathBuf {
    root.join(".partial").join(format!(
        "{}__{}",
        entry_dir.replace('/', "_"),
        name.replace('/', "_")
    ))
}

/// One file a download brings: `(entry, pin name, size)`.
type Todo = (&'static ModelEntry, &'static str, u64);

/// Bytes already downloaded towards the missing files (what a resume skips).
fn partial_bytes(c: &ModelCache, todo: &[Todo]) -> u64 {
    todo.iter()
        .map(|(e, name, size)| {
            let len = |p: PathBuf| std::fs::metadata(p).map_or(0, |m| m.len());
            let Some(a) = ort_archive(e) else {
                return len(partial_path(c.root(), e.dir, name)).min(*size);
            };
            let tmp = c.root().join(".partial");
            // the upstream archive; else what a mirror download has so far, to scale
            let got = len(tmp.join(a.partial)).min(*size);
            match a.mirror {
                Some(m) if got == 0 => mirror_share(len(tmp.join(m.partial)), m.size, *size),
                _ => got,
            }
        })
        .sum()
}

fn cache() -> AppResult<ModelCache> {
    ModelCache::default_cache().map_err(|e| AppError::internal(format!("model cache: {e:?}")))
}

/// The register rows this machine uses, split by what its default speech engine cannot
/// run without (decision 0060). Among the extras the ONNX Runtime comes first: on a Mac
/// the others wait for it.
struct Sets {
    engine: Engine,
    required: Vec<&'static ModelEntry>,
    extras: Vec<&'static ModelEntry>,
}

fn sets() -> Sets {
    let engine = Engine::platform_default();
    let required = engine.requires();
    let mut extras: Vec<&'static ModelEntry> = REGISTER
        .iter()
        .copied()
        // another platform's ONNX Runtime, or its CoreML set, is never fetched
        .filter(|e| gmclip_ml::models::needed_here(e))
        .filter(|e| !required.iter().any(|r| r.id == e.id))
        .collect();
    extras.sort_by_key(|e| ort_archive(e).is_none());
    Sets {
        engine,
        required,
        extras,
    }
}

/// Where FluidAudio keeps the same CoreML files, when it has downloaded them.
fn fluidaudio_models() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").filter(|h| !h.is_empty())?);
    home.is_absolute().then(|| {
        home.join("Library/Application Support/FluidAudio/Models")
            .join(gmclip_ml::coreml::FLUIDAUDIO_FOLDER)
    })
}

/// A copy of a CoreML pin in `local` (FluidAudio's folder): a regular file of the pinned
/// size, reached through no link. Its hash is checked when it is installed, not here.
fn local_copy(local: Option<&Path>, e: &ModelEntry, pin: &PinnedFile) -> Option<PathBuf> {
    if e.id != PARAKEET_TDT_V3_COREML.id {
        return None;
    }
    let rel = gmclip_ml::models::pin_path(pin.name).ok()?;
    let is = |p: &Path, dir: bool| {
        std::fs::symlink_metadata(p).is_ok_and(|m| {
            if dir {
                m.file_type().is_dir()
            } else {
                m.file_type().is_file() && m.len() == pin.size
            }
        })
    };
    let mut at = local?.to_path_buf();
    for part in rel.parent().into_iter().flat_map(Path::components) {
        at.push(part);
        if !is(&at, true) {
            return None;
        }
    }
    let p = local?.join(&rel);
    is(&p, false).then_some(p)
}

/// What a row's files looked like when the status last hashed them and found them whole:
/// `(cache root, entry id, each pin's length and modification time)`.
type Seen = (PathBuf, &'static str, gmclip_ml::models::Stamp);

/// Rows the status has verified, so that asking again does not hash 1.3 GB again (seconds
/// each time). **Only the status reads this**: every loader verifies for itself.
static WHOLE: std::sync::Mutex<Vec<Seen>> = std::sync::Mutex::new(Vec::new());

/// `ModelCache::missing_files`, remembered while the row's files keep their lengths and
/// modification times.
fn missing_files(c: &ModelCache, e: &'static ModelEntry) -> Vec<&'static PinnedFile> {
    let sig = c.stamp(e);
    let known = |g: &Vec<Seen>| {
        sig.as_ref().is_some_and(|s| {
            g.iter()
                .any(|(root, id, seen)| root == c.root() && *id == e.id && seen == s)
        })
    };
    if WHOLE.lock().is_ok_and(|g| known(&g)) {
        return Vec::new();
    }
    let missing = c.missing_files(e);
    if let Ok(mut g) = WHOLE.lock() {
        g.retain(|(root, id, _)| !(root == c.root() && *id == e.id));
        if let Some(s) = sig.filter(|_| missing.is_empty()) {
            g.push((c.root().to_path_buf(), e.id, s));
        }
    }
    missing
}

/// What a download started now would do.
struct Plan {
    engine: Engine,
    /// Missing files of the default engine: a download fails without them.
    required: Vec<Todo>,
    /// Missing extras a download fetches (best effort).
    extras: Vec<Todo>,
    /// The ONNX Runtime row a download ends by trying, uncounted (a CoreML platform
    /// without it).
    probe: Option<&'static ModelEntry>,
    /// Every extra with a file missing, fetched or not: `(id, bytes missing)`.
    extras_missing: Vec<(&'static str, u64)>,
    /// Bytes of `required` that come from FluidAudio's folder, not the network.
    local_bytes: u64,
    /// The ONNX engine's own rows are whole (the Mac's fallback).
    onnx_ready: bool,
}

impl Plan {
    fn installed(&self) -> bool {
        self.required.is_empty()
    }

    /// The files a download brings, in order.
    fn todo(&self) -> impl Iterator<Item = &Todo> {
        self.required.iter().chain(&self.extras)
    }

    /// Bytes a download fetches over the network.
    fn bytes(&self) -> u64 {
        self.todo().map(|t| t.2).sum::<u64>() - self.local_bytes
    }
}

fn plan(c: &ModelCache, local: Option<&Path>) -> Plan {
    let sets = sets();
    let missing = |e: &'static ModelEntry| -> Vec<Todo> {
        missing_files(c, e)
            .into_iter()
            .map(|f| (e, f.name, f.size))
            .collect()
    };
    let required: Vec<Todo> = sets.required.iter().flat_map(|e| missing(e)).collect();
    let local_bytes = required
        .iter()
        .filter(|(e, name, _)| {
            e.files
                .iter()
                .find(|f| f.name == *name)
                .is_some_and(|f| local_copy(local, e, f).is_some())
        })
        .map(|t| t.2)
        .sum();
    let per_extra: Vec<(&'static ModelEntry, Vec<Todo>)> = sets
        .extras
        .iter()
        .map(|e| (*e, missing(e)))
        .filter(|(_, m)| !m.is_empty())
        .collect();
    // on a CoreML platform every extra runs on ONNX Runtime: without it in the cache
    // they are not fetched, and its own archive is tried last, uncounted
    let ort = gmclip_ml::runtime::platform_entry();
    let ort_missing = ort.is_some_and(|o| {
        per_extra.iter().any(|(e, _)| e.id == o.id) || required.iter().any(|t| t.0.id == o.id)
    });
    let waits_for_ort = sets.engine == Engine::Coreml && ort_missing;
    let onnx_ready = ort.is_some()
        && Engine::Onnx.requires().iter().all(|e| {
            !required.iter().any(|t| t.0.id == e.id) && !per_extra.iter().any(|(x, _)| x.id == e.id)
        });
    Plan {
        engine: sets.engine,
        probe: ort.filter(|_| waits_for_ort),
        extras_missing: per_extra
            .iter()
            .map(|(e, m)| (e.id, m.iter().map(|t| t.2).sum()))
            .collect(),
        extras: if waits_for_ort {
            Vec::new()
        } else {
            per_extra.into_iter().flat_map(|(_, m)| m).collect()
        },
        onnx_ready,
        required,
        local_bytes,
    }
}

/// Extras the last download could not fetch: `(id, why)`, shape-only. Cleared when a
/// download starts.
static UNAVAILABLE: std::sync::Mutex<Vec<(&'static str, String)>> =
    std::sync::Mutex::new(Vec::new());

fn status_of(c: &ModelCache, local: Option<&Path>, helper: bool) -> Value {
    let p = plan(c, local);
    let todo: Vec<Todo> = p.todo().copied().collect();
    let bytes = p.bytes();
    // what is downloaded, under which licences (SPEC §15.3 model register)
    let licences: Vec<Value> = REGISTER
        .iter()
        .filter(|e| todo.iter().any(|t| t.0.id == e.id))
        .map(|e| json!({"id": e.id, "weights": e.weights_licence, "code": e.code_licence}))
        .collect();
    // the engine that would hear now: CoreML needs its helper as well as its files
    let ready = |e: Engine| match e {
        Engine::Coreml => p.engine == Engine::Coreml && p.installed() && helper,
        Engine::Onnx => p.onnx_ready,
    };
    let active = engine::plan(None).choose(ready).ok().map(Engine::name);
    let unavailable: Vec<Value> = UNAVAILABLE
        .lock()
        .map(|g| {
            g.iter()
                // only what is still missing
                .filter(|(id, _)| p.extras_missing.iter().any(|m| m.0 == *id))
                .map(|(id, why)| json!({"id": id, "reason": why}))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "installed": p.installed(),
        "missing_files": todo.len(),
        "bytes": bytes,
        "mb": (bytes as f64 / 1e6).round(),
        "root": c.root(),
        "running": RUNNING.load(Ordering::Relaxed),
        "partial_bytes": partial_bytes(c, &todo),
        "licences": licences,
        // decision 0060
        "engine": p.engine.name(),
        "active_engine": active,
        "helper": (p.engine == Engine::Coreml).then_some(helper),
        "local_bytes": p.local_bytes,
        "extras_missing": p.extras_missing.iter().map(|m| m.0).collect::<Vec<_>>(),
        "extras_bytes": p.extras_missing.iter().map(|m| m.1).sum::<u64>(),
        "extras_unavailable": unavailable,
    })
}

/// What the "Download speech model" button needs to say.
pub fn status() -> Value {
    match cache() {
        Ok(c) => status_of(
            &c,
            fluidaudio_models().as_deref(),
            gmclip_ml::coreml::helper_path().is_ok(),
        ),
        Err(e) => json!({"installed": false, "error": e.message}),
    }
}

/// Downloads `url` into `to`, continuing a partial file already there (`-C -`); a file
/// already of `size` bytes is left as it is. Pause stops it.
fn curl(url: &str, to: &Path, size: Option<u64>, tick: &dyn Fn(u64)) -> Result<(), OrtFail> {
    match curl_status(url, to, size, tick)? {
        Some(t) if !t.success() => Err(OrtFail {
            message: download_failed(t.status),
            gone: t.refused(),
        }),
        _ => Ok(()),
    }
}

fn download_failed(st: std::process::ExitStatus) -> String {
    format!("download failed ({st}); press Download again to resume")
}

/// [`curl`], returning how the transfer ended (`None`: the file was already whole, curl
/// did not run), for the caller that tells an HTTP error from a broken transfer.
fn curl_status(
    url: &str,
    to: &Path,
    size: Option<u64>,
    tick: &dyn Fn(u64),
) -> Result<Option<Transfer>, String> {
    if !url.starts_with("https://") {
        return Err("only HTTPS".into());
    }
    if size.is_some_and(|n| std::fs::metadata(to).is_ok_and(|m| m.len() == n)) {
        return Ok(None);
    }
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let mut child = std::process::Command::new(os_tool("curl"))
        .args([
            "-fsSL", "--proto", "=https", "--retry", "2", "-C", "-", "-o",
        ])
        .arg(to)
        // the last HTTP status, on stdout: three digits, read once curl has exited
        .args(["-w", "%{http_code}"])
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut said = child.stdout.take();
    if let Ok(mut g) = CHILD.lock() {
        *g = Some(child);
    }
    // wait without holding the lock, so Pause can stop it; progress about once a second
    let mut n = 0u32;
    let st = loop {
        n += 1;
        if n.is_multiple_of(10) {
            tick(std::fs::metadata(to).map_or(0, |m| m.len()));
        }
        if PAUSED.load(Ordering::SeqCst) {
            if let Some(mut ch) = CHILD.lock().ok().and_then(|mut g| g.take()) {
                let _ = ch.kill();
                let _ = ch.wait();
            }
            return Err("paused".into());
        }
        let done = CHILD
            .lock()
            .ok()
            .and_then(|mut g| g.as_mut().and_then(|ch| ch.try_wait().ok().flatten()));
        if let Some(st) = done {
            if let Ok(mut g) = CHILD.lock() {
                *g = None;
            }
            break st;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let mut code = String::new();
    if let Some(out) = said.as_mut() {
        use std::io::Read;
        let _ = out.take(16).read_to_string(&mut code);
    }
    Ok(Some(Transfer {
        status: st,
        http: code.trim().parse().ok().filter(|c| *c >= 100),
    }))
}

/// Pauses the download: the transfer stops and its partial file is kept for the resume.
pub fn pause() -> Value {
    let running = RUNNING.load(Ordering::SeqCst);
    if running {
        PAUSED.store(true, Ordering::SeqCst);
    }
    json!({"paused": running})
}

/// Why one file was not installed.
struct FileFail {
    message: String,
    /// The server answered with an HTTP error: the file is not there.
    gone: bool,
}

/// Brings one pinned file into the cache: a copy from `local` when it is the pin, else
/// the register's upstream (resumed from `.partial/`), installed through
/// `ModelCache::install_local_copy` either way. `tick` gets the bytes of this file so far.
fn fetch_file(
    c: &ModelCache,
    e: &'static ModelEntry,
    pin: &'static PinnedFile,
    local: Option<&Path>,
    tick: &dyn Fn(u64),
) -> Result<(), FileFail> {
    let plain = |message: String| FileFail {
        message,
        gone: false,
    };
    if let Some(copy) = local_copy(local, e, pin)
        && c.install_local_copy(e, pin.name, &copy).is_ok()
    {
        return Ok(());
    }
    let tmp = c.root().join(".partial");
    std::fs::create_dir_all(&tmp).map_err(|err| plain(err.to_string()))?;
    let from_net = |f: OrtFail| FileFail {
        message: f.message,
        gone: f.gone,
    };
    let src = if let Some(a) = ort_archive(e) {
        fetch_ort(&tmp, pin.upstream, &a, pin.size, tick).map_err(from_net)?
    } else {
        let f = partial_path(c.root(), e.dir, pin.name);
        curl(pin.upstream, &f, Some(pin.size), tick).map_err(from_net)?;
        f
    };
    let installed = c.install_local_copy(e, pin.name, &src);
    // a whole file that is not the pin is fetched again from the start
    let _ = std::fs::remove_file(&src);
    installed
        .map(|_| ())
        .map_err(|err| plain(format!("{}: {err}", pin.name)))
}

/// Why an extra is unavailable, in words that carry no path.
fn unavailable_reason(f: &FileFail) -> String {
    if f.gone {
        "the server answered with an HTTP error: the file is not there".to_owned()
    } else {
        f.message.chars().take(160).collect()
    }
}

/// The files of one download: `todo`, of which the first `required` are the default
/// engine's, and the ONNX Runtime row to try once they are in.
struct Job {
    todo: Vec<Todo>,
    required: usize,
    probe: Option<&'static ModelEntry>,
}

/// Runs a download. The required files first: one that cannot be had is the error. Then
/// the extras, best effort: an extra whose file fails is handed to `skip` and its other
/// files are not asked for. Then the probe: ONNX Runtime on a Mac that lacks it, and,
/// when it comes, the extras that waited for it. A pause is the error "paused" wherever
/// it falls. `progress` gets the bytes of `todo` done so far (`None` past its end) and
/// the file being fetched.
fn run(
    c: &ModelCache,
    local: Option<&Path>,
    job: &Job,
    progress: &dyn Fn(Option<u64>, &str),
    skip: &dyn Fn(&'static str, &FileFail),
) -> Result<(), String> {
    let paused = || PAUSED.load(Ordering::SeqCst);
    let mut done = 0u64;
    let mut dropped: Vec<&'static str> = Vec::new();
    for (i, (e, name, size)) in job.todo.iter().enumerate() {
        if !dropped.contains(&e.id) {
            progress(Some(done), name);
            let pin = e.files.iter().find(|f| f.name == *name).ok_or("pin")?;
            let at = done;
            let got = fetch_file(c, e, pin, local, &|got| {
                progress(Some(at + got.min(*size)), name)
            });
            match got {
                Ok(()) => {}
                Err(f) if paused() => return Err(f.message),
                Err(f) if i >= job.required => {
                    skip(e.id, &f);
                    dropped.push(e.id);
                }
                Err(f) => return Err(f.message),
            }
        }
        done += size;
    }
    let Some(ort) = job.probe else {
        return Ok(());
    };
    for pin in ort.files {
        progress(None, pin.name);
        match fetch_file(c, ort, pin, None, &|_| {}) {
            Ok(()) => {}
            Err(f) if paused() => return Err(f.message),
            Err(f) => {
                skip(ort.id, &f);
                // a download that was only this try says that it got nothing
                return if job.todo.is_empty() {
                    Err(format!(
                        "ONNX Runtime is not available ({}). Transcription does not need it; search by meaning, the voice detector and the word-edge arbiter do",
                        unavailable_reason(&f)
                    ))
                } else {
                    Ok(())
                };
            }
        }
    }
    // ONNX Runtime came: the extras that waited for it, in the same download
    for (e, name, _) in plan(c, local).extras {
        if dropped.contains(&e.id) {
            continue;
        }
        progress(None, name);
        let pin = e.files.iter().find(|f| f.name == name).ok_or("pin")?;
        match fetch_file(c, e, pin, local, &|_| {}) {
            Ok(()) => {}
            Err(f) if paused() => return Err(f.message),
            Err(f) => {
                skip(e.id, &f);
                dropped.push(e.id);
            }
        }
    }
    Ok(())
}

/// Starts the download (once at a time); progress goes to the `app` scope.
///
/// The files are the ones `status` counted when it started: the default engine's first
/// (a failure there fails the download), then the extras, best effort. A Mac without
/// ONNX Runtime then tries its archive, and goes on to the extras that wait for it only
/// if it comes (`extras_bytes` in all, beyond `bytes`). What became of the extras is read
/// from `status` (`extras_missing`, `extras_unavailable`) once the `done` event has come.
pub fn download(core: &Arc<AppCore>) -> AppResult<Value> {
    let c = cache()?;
    let local = fluidaudio_models();
    let p = plan(&c, local.as_deref());
    let job = Job {
        todo: p.todo().copied().collect(),
        required: p.required.len(),
        probe: p.probe,
    };
    if job.todo.is_empty() && job.probe.is_none() {
        return Ok(json!({"installed": p.installed(), "engine": p.engine.name()}));
    }
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err(AppError::new(
            "Busy",
            "the speech model is already downloading",
        ));
    }
    let total: u64 = job.todo.iter().map(|x| x.2).sum();
    let started = json!({"started": true, "bytes": p.bytes(), "engine": p.engine.name(),
                         "probing": job.probe.map(|e| e.id)});
    PAUSED.store(false, Ordering::SeqCst);
    if let Ok(mut g) = UNAVAILABLE.lock() {
        g.clear();
    }
    let weak = Arc::downgrade(core);
    let _ = std::thread::Builder::new()
        .name("gmclip-models".into())
        .spawn(move || {
            use crate::events::{AppEvent, ModelsState};
            let publish = |state: ModelsState,
                           done: Option<u64>,
                           file: Option<&str>,
                           error: Option<String>| {
                if let Some(core) = weak.upgrade() {
                    core.bus.app(AppEvent::Models {
                        state,
                        done,
                        total: done.map(|_| total),
                        file: file.map(str::to_owned),
                        error,
                    });
                }
            };
            let skip = |id: &'static str, f: &FileFail| {
                if let Ok(mut g) = UNAVAILABLE.lock()
                    && !g.iter().any(|x| x.0 == id)
                {
                    g.push((id, unavailable_reason(f)));
                }
            };
            let r = run(
                &c,
                local.as_deref(),
                &job,
                &|done, file| publish(ModelsState::Running, done, Some(file), None),
                &skip,
            );
            // partial files live in the cache, so a later start resumes them
            let _ = std::fs::remove_dir_all(c.root().join(".partial").join("ort"));
            RUNNING.store(false, Ordering::SeqCst);
            let paused = PAUSED.swap(false, Ordering::SeqCst);
            match r {
                Err(_) if paused => publish(ModelsState::Paused, None, None, None),
                Ok(()) => {
                    publish(ModelsState::Done, Some(total), None, None);
                    // transcribe what waited for the model
                    if let Some(core) = weak.upgrade() {
                        core.analysis.retry_after_models(&core);
                    }
                }
                Err(e) => publish(
                    ModelsState::Failed,
                    None,
                    None,
                    Some(e.chars().take(300).collect::<String>()),
                ),
            }
        });
    Ok(started)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ort_mirror_is_https_and_only_where_its_file_is_the_pinned_one() {
        let win = ort_archive(&ORT_1_30_0_WINDOWS_X64).unwrap();
        let m = win.mirror.expect("Windows has a mirror");
        assert!(m.url.starts_with("https://api.nuget.org/"));
        assert_eq!(m.sha256.len(), 64);
        // the mirror's member is the register's file, under the mirror's own layout
        assert!(m.member.ends_with(ORT_1_30_0_WINDOWS_X64.files[0].name));
        // the upstream and mirror archives never share a partial file (a resume of one
        // must not continue the other)
        assert_ne!(m.partial, win.partial);
        // NuGet's macOS dylib is not the pinned one
        assert!(
            ort_archive(&ORT_1_30_0_MACOS_ARM64)
                .unwrap()
                .mirror
                .is_none()
        );
        // every runtime row of the register is fetched as an archive, never as the file
        for e in gmclip_ml::models::ORT_BUILDS {
            assert!(ort_archive(e).is_some(), "{}", e.id);
        }
        assert!(ort_archive(REGISTER[0]).is_none());
        // the mirror's progress is reported in the pinned file's bytes
        assert_eq!(mirror_share(0, m.size, 16), 0);
        assert_eq!(mirror_share(m.size / 2, m.size, 16), 7);
        assert_eq!(mirror_share(m.size, m.size, 16), 16);
        assert_eq!(mirror_share(m.size * 2, m.size, 16), 16);
        // a mirror download in progress counts towards the resume, never past the file
        let root = std::env::temp_dir().join(format!("gmclip-mirror-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let c = ModelCache::new(root.clone()).unwrap();
        let e: &'static ModelEntry = gmclip_ml::models::ORT_BUILDS[1];
        assert_eq!(e.id, ORT_1_30_0_WINDOWS_X64.id);
        let f = e.files[0];
        std::fs::create_dir_all(root.join(".partial")).unwrap();
        std::fs::write(root.join(".partial").join(m.partial), vec![0u8; 4096]).unwrap();
        let got = partial_bytes(&c, &[(e, f.name, f.size)]);
        assert_eq!(got, mirror_share(4096, m.size, f.size));
        assert!(got > 0 && got < f.size, "{got}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn partial_files_wait_outside_the_model_folders_and_count_towards_a_resume() {
        let root = std::env::temp_dir().join(format!("gmclip-partial-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let p = partial_path(
            &root,
            "models/parakeet-tdt-0.6b-v3-int8",
            "encoder-model.int8.onnx",
        );
        assert_eq!(
            p,
            root.join(".partial/models_parakeet-tdt-0.6b-v3-int8__encoder-model.int8.onnx")
        );
        assert!(!p.starts_with(root.join("models")));
        let c = ModelCache::new(root.clone()).unwrap();
        let e: &'static ModelEntry = REGISTER[0];
        let f = e.files[0];
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(partial_path(&root, e.dir, f.name), vec![0u8; 1234]).unwrap();
        assert_eq!(partial_bytes(&c, &[(e, f.name, f.size)]), 1234);
        // nothing running: pause says so and changes nothing
        assert_eq!(pause()["paused"], false);
        // a nested pin waits in the same flat folder
        let n = partial_path(
            &root,
            PARAKEET_TDT_V3_COREML.dir,
            "Encoder.mlmodelc/weights/weight.bin",
        );
        assert_eq!(n.parent(), p.parent());
        assert_eq!(
            n.file_name().unwrap(),
            "models_coreml_parakeet-tdt-0.6b-v3__Encoder.mlmodelc_weights_weight.bin"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn scratch(tag: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "gmclip-models-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// The default engine's rows are required, the rest of what this machine uses are
    /// extras with the ONNX Runtime first, and nothing of another platform is in either.
    #[test]
    fn the_register_splits_into_required_and_extras() {
        let s = sets();
        let ids = |v: &[&'static ModelEntry]| v.iter().map(|e| e.id).collect::<Vec<_>>();
        let (required, extras) = (ids(&s.required), ids(&s.extras));
        assert_eq!(s.engine, Engine::platform_default());
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(s.engine, Engine::Coreml);
            assert_eq!(required, ["parakeet-tdt-0.6b-v3-coreml"]);
            assert_eq!(
                extras,
                [
                    "onnxruntime-1.30.0-osx-arm64",
                    "parakeet-tdt-0.6b-v3-int8",
                    "parakeet-tdt-0.6b-v3-aligner",
                    "silero-vad-v6.2.1",
                    "all-minilm-l6-v2",
                ]
            );
        } else {
            assert_eq!(s.engine, Engine::Onnx);
            assert_eq!(required[0], "parakeet-tdt-0.6b-v3-int8");
            assert!(!extras.contains(&"parakeet-tdt-0.6b-v3-coreml"));
            for id in [
                "parakeet-tdt-0.6b-v3-aligner",
                "silero-vad-v6.2.1",
                "all-minilm-l6-v2",
            ] {
                assert!(extras.contains(&id), "{id}");
            }
        }
        // each row this machine uses is in exactly one of the two
        for e in REGISTER
            .iter()
            .filter(|e| gmclip_ml::models::needed_here(e))
        {
            assert_eq!(
                required
                    .iter()
                    .chain(&extras)
                    .filter(|id| **id == e.id)
                    .count(),
                1,
                "{}",
                e.id
            );
        }
        assert_eq!(
            required.len() + extras.len(),
            REGISTER
                .iter()
                .filter(|e| gmclip_ml::models::needed_here(e))
                .count()
        );
    }

    /// An empty cache: nothing is installed, and `bytes` is what a download would fetch.
    /// On a Mac that is the CoreML set alone: the ONNX extras wait for ONNX Runtime, whose
    /// archive is tried last and not counted.
    #[test]
    fn an_empty_cache_counts_what_a_download_would_fetch() {
        let root = scratch("empty");
        let c = ModelCache::new(root.clone()).unwrap();
        let p = plan(&c, None);
        let v = status_of(&c, None, false);
        assert_eq!(v["installed"], false);
        assert_eq!(v["engine"], Engine::platform_default().name());
        assert_eq!(v["active_engine"], Value::Null);
        assert_eq!(v["partial_bytes"], 0);
        assert_eq!(v["local_bytes"], 0);
        assert_eq!(v["extras_unavailable"], json!([]));
        assert_eq!(v["root"], json!(root));
        // every field the UI had before decision 0060 is still there
        for key in [
            "installed",
            "missing_files",
            "bytes",
            "mb",
            "root",
            "running",
            "partial_bytes",
            "licences",
        ] {
            assert!(v.get(key).is_some(), "{key}");
        }
        let size = |e: &ModelEntry| e.files.iter().map(|f| f.size).sum::<u64>();
        let s = sets();
        let required: u64 = s.required.iter().map(|e| size(e)).sum();
        let extras: u64 = s.extras.iter().map(|e| size(e)).sum();
        assert_eq!(v["extras_bytes"], extras);
        assert_eq!(
            v["extras_missing"],
            json!(s.extras.iter().map(|e| e.id).collect::<Vec<_>>())
        );
        if s.engine == Engine::Coreml {
            assert_eq!(v["bytes"], 483_256_769u64);
            assert_eq!(v["mb"], 483.0);
            assert_eq!(v["missing_files"], 23);
            assert_eq!(v["helper"], false);
            assert_eq!(
                v["licences"],
                json!([{"id": "parakeet-tdt-0.6b-v3-coreml", "weights": "CC-BY-4.0",
                        "code": PARAKEET_TDT_V3_COREML.code_licence}])
            );
            assert!(p.extras.is_empty());
            assert_eq!(p.probe.map(|e| e.id), Some(ORT_1_30_0_MACOS_ARM64.id));
        } else {
            assert_eq!(v["bytes"], required + extras);
            assert_eq!(v["helper"], Value::Null);
            assert!(p.probe.is_none());
        }
        assert_eq!(p.bytes(), v["bytes"].as_u64().unwrap());
        assert_eq!(p.required.iter().map(|t| t.2).sum::<u64>(), required);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A model of this test's own, with a nested pin, under the CoreML row's id (the id
    /// is what makes a local copy acceptable).
    fn tiny_coreml() -> &'static ModelEntry {
        static E: std::sync::OnceLock<ModelEntry> = std::sync::OnceLock::new();
        E.get_or_init(|| {
            let pin = |name: &'static str, body: &[u8]| PinnedFile {
                name,
                sha256: Box::leak(gmclip_ml::sha256::hex(body).into_boxed_str()),
                size: body.len() as u64,
                // not HTTPS: a fetch of it fails before any network
                upstream: "",
            };
            ModelEntry {
                id: PARAKEET_TDT_V3_COREML.id,
                dir: "models/coreml/tiny",
                files: Box::leak(Box::new([
                    pin("m.mlmodelc/weights/weight.bin", b"weights"),
                    pin("vocab.json", b"{}"),
                ])),
                ..PARAKEET_TDT_V3_COREML
            }
        })
    }

    /// A CoreML file FluidAudio already has is copied in when it is the pin, and is not
    /// downloaded; one that is not the pin is not taken.
    #[test]
    fn a_local_copy_is_installed_only_when_it_is_the_pin() {
        let root = scratch("local");
        let c = ModelCache::new(root.join("cache")).unwrap();
        let local = root.join("FluidAudio");
        std::fs::create_dir_all(local.join("m.mlmodelc/weights")).unwrap();
        std::fs::write(local.join("m.mlmodelc/weights/weight.bin"), b"weights").unwrap();
        // the right size, the wrong bytes
        std::fs::write(local.join("vocab.json"), b"[]").unwrap();
        let e = tiny_coreml();
        let (weights, vocab) = (&e.files[0], &e.files[1]);
        assert!(local_copy(Some(&local), e, weights).is_some());
        assert!(local_copy(Some(&local), e, vocab).is_some());
        assert!(local_copy(None, e, weights).is_none());
        // only the CoreML set is looked for there
        assert!(local_copy(Some(&local), REGISTER[0], weights).is_none());

        fetch_file(&c, e, weights, Some(&local), &|_| {})
            .unwrap_or_else(|f| panic!("{}", f.message));
        assert_eq!(
            std::fs::read(c.dir(e).join("m.mlmodelc/weights/weight.bin")).unwrap(),
            b"weights"
        );
        // the wrong copy is refused, and the fetch that follows is the network's (which
        // this test's pin has none of)
        let f = fetch_file(&c, e, vocab, Some(&local), &|_| {})
            .err()
            .unwrap();
        assert_eq!(f.message, "only HTTPS");
        assert!(!f.gone);
        assert!(!c.dir(e).join("vocab.json").exists());
        assert_eq!(
            c.missing_files(e)
                .iter()
                .map(|f| f.name)
                .collect::<Vec<_>>(),
            ["vocab.json"]
        );
        // the right bytes, and the model is whole
        std::fs::write(local.join("vocab.json"), b"{}").unwrap();
        fetch_file(&c, e, vocab, Some(&local), &|_| {}).unwrap_or_else(|f| panic!("{}", f.message));
        c.verify(e).unwrap();
        // the status remembers a row it found whole, until one of its files changes
        assert!(missing_files(&c, e).is_empty());
        assert!(WHOLE.lock().unwrap().iter().any(|s| s.0 == c.root()));
        assert!(missing_files(&c, e).is_empty());
        std::fs::write(c.dir(e).join("vocab.json"), b"{ }").unwrap();
        assert_eq!(missing_files(&c, e).len(), 1);
        assert!(!WHOLE.lock().unwrap().iter().any(|s| s.0 == c.root()));
        std::fs::remove_file(c.dir(e).join("vocab.json")).unwrap();
        assert_eq!(missing_files(&c, e).len(), 1);
        fetch_file(&c, e, vocab, Some(&local), &|_| {}).unwrap_or_else(|f| panic!("{}", f.message));
        assert!(missing_files(&c, e).is_empty());
        // a link in FluidAudio's folder is not followed
        #[cfg(unix)]
        {
            let linked = root.join("linked");
            std::fs::create_dir_all(&linked).unwrap();
            std::os::unix::fs::symlink(local.join("m.mlmodelc"), linked.join("m.mlmodelc"))
                .unwrap();
            std::os::unix::fs::symlink(local.join("vocab.json"), linked.join("vocab.json"))
                .unwrap();
            assert!(local_copy(Some(&linked), e, weights).is_none());
            assert!(local_copy(Some(&linked), e, vocab).is_none());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// This machine's own status, printed (reads the OS cache; hashes it, so not in the
    /// default run): `cargo test --features custom-protocol,dev-bridge -- --ignored
    /// --nocapture this_machines_status`. The helper is looked for beside the test
    /// binary; set `GMCLIP_ASR_COREML_HELPER` to where the app's is.
    #[test]
    #[ignore = "reads and hashes the OS model cache"]
    fn this_machines_status() {
        let t = std::time::Instant::now();
        let v = status();
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        println!("({:.1} s)", t.elapsed().as_secs_f64());
        assert!(v.get("installed").is_some());
        // asked again, nothing is hashed again
        let t = std::time::Instant::now();
        assert_eq!(status(), v);
        println!("(again: {:.3} s)", t.elapsed().as_secs_f64());
    }

    /// A download: the required files first, then the extras best effort. An extra that
    /// cannot be fetched is skipped with its reason, its other files are not asked for,
    /// and the download still ends well; a required file that cannot be had is the error.
    #[test]
    fn extras_are_best_effort_and_required_files_are_not() {
        let root = scratch("run");
        let c = ModelCache::new(root.join("cache")).unwrap();
        let local = root.join("FluidAudio");
        std::fs::create_dir_all(local.join("m.mlmodelc/weights")).unwrap();
        std::fs::write(local.join("m.mlmodelc/weights/weight.bin"), b"weights").unwrap();
        std::fs::write(local.join("vocab.json"), b"{}").unwrap();
        let e = tiny_coreml();
        // an extra with no HTTPS upstream: every fetch of it fails before the network
        static EXTRA: std::sync::OnceLock<ModelEntry> = std::sync::OnceLock::new();
        let extra: &'static ModelEntry = EXTRA.get_or_init(|| ModelEntry {
            id: "test-extra",
            dir: "models/test-extra",
            files: Box::leak(Box::new([
                PinnedFile {
                    name: "a.onnx",
                    sha256: "",
                    size: 5,
                    upstream: "",
                },
                PinnedFile {
                    name: "b.onnx",
                    sha256: "",
                    size: 7,
                    upstream: "",
                },
            ])),
            ..*REGISTER[0]
        });
        let todo = |entries: &[&'static ModelEntry]| -> Vec<Todo> {
            entries
                .iter()
                .flat_map(|e| e.files.iter().map(|f| (*e, f.name, f.size)))
                .collect()
        };
        let seen = std::sync::Mutex::new(Vec::<(Option<u64>, String)>::new());
        let skipped = std::sync::Mutex::new(Vec::<(&'static str, String)>::new());
        let progress = |done: Option<u64>, file: &str| {
            seen.lock().unwrap().push((done, file.to_owned()));
        };
        let skip = |id: &'static str, f: &FileFail| {
            skipped.lock().unwrap().push((id, unavailable_reason(f)));
        };
        let job = Job {
            todo: todo(&[e, extra]),
            required: e.files.len(),
            probe: None,
        };
        run(&c, Some(&local), &job, &progress, &skip).unwrap();
        // the required model is whole, from the local copies
        c.verify(e).unwrap();
        // the extra was tried once, skipped with its reason, and its second file left
        assert_eq!(
            *skipped.lock().unwrap(),
            [("test-extra", "only HTTPS".to_owned())]
        );
        let files: Vec<String> = seen.lock().unwrap().iter().map(|x| x.1.clone()).collect();
        assert_eq!(
            files,
            ["m.mlmodelc/weights/weight.bin", "vocab.json", "a.onnx"]
        );
        // progress counts the bytes of the files before the one being fetched
        assert_eq!(
            seen.lock().unwrap().iter().map(|x| x.0).collect::<Vec<_>>(),
            [Some(0), Some(7), Some(9)]
        );
        // the same file as a required one fails the download, and nothing is skipped
        skipped.lock().unwrap().clear();
        let job = Job {
            todo: todo(&[extra]),
            required: extra.files.len(),
            probe: None,
        };
        assert_eq!(
            run(&c, Some(&local), &job, &progress, &skip).unwrap_err(),
            "only HTTPS"
        );
        assert!(skipped.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The Mac's ONNX Runtime archive as the network answers it today (a real request,
    /// so not in the default run): gone since 2026-11-18, which a download reports under
    /// `extras_unavailable` and goes on. Should the archive come back, this test installs
    /// it into its own scratch cache and says so.
    #[test]
    #[ignore = "asks github.com for the ONNX Runtime archive"]
    fn the_macos_ort_archive_is_gone_and_said_to_be() {
        let root = scratch("ort-probe");
        let c = ModelCache::new(root.clone()).unwrap();
        let e: &'static ModelEntry = gmclip_ml::models::ORT_BUILDS[0];
        assert_eq!(e.id, ORT_1_30_0_MACOS_ARM64.id);
        match fetch_file(&c, e, &e.files[0], None, &|_| {}) {
            Ok(()) => {
                c.verify(e).unwrap();
                println!("the archive is back: ONNX Runtime installed and verified");
            }
            Err(f) => {
                println!("gone: {} ({})", f.gone, unavailable_reason(&f));
                assert!(f.gone, "{}", f.message);
                assert!(c.missing_files(e).len() == 1);
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An HTTP error is told from a broken transfer by curl's exit code or by the status
    /// it reports: curl 8.7.1 exits 56, not 22, on GitHub's 404.
    #[test]
    fn an_http_error_is_read_from_the_status_too() {
        assert!(refused(false, Some(22), None));
        assert!(refused(false, Some(56), Some(404)));
        assert!(refused(false, Some(22), Some(404)));
        assert!(refused(false, Some(56), Some(503)));
        // the network, a pause (killed: no code), a redirect that broke
        assert!(!refused(false, Some(6), None));
        assert!(!refused(false, Some(56), Some(200)));
        assert!(!refused(false, None, None));
        assert!(!refused(false, Some(18), Some(206)));
        assert!(!refused(true, Some(0), Some(200)));
        let gone = FileFail {
            message: "download failed (exit status: 56); press Download again to resume".into(),
            gone: true,
        };
        let why = unavailable_reason(&gone);
        assert!(why.contains("HTTP error") && !why.contains('/'), "{why}");
    }
}
