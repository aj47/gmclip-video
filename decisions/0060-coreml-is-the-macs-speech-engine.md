# 0060 — CoreML is the Mac's speech engine, in a helper process; ONNX stays for Windows and as the Mac's fallback

Date: 2026-12-05 · Decided by: agent (go from AJ on 2026-12-05: "coreml should be default for mac") · Status: adopted

## Context
Transcription was impossible on a Mac that did not already have ONNX Runtime. The pinned ORT 1.30.0 macOS dylib comes only from `github.com/microsoft/onnxruntime`, which has answered 404 for the release since 2026-11-18; NuGet's macOS dylib is a different file, so there is no mirror (`app/src-tauri/src/models.rs`). `models_status.installed` required it, so such a Mac could neither download nor hear. AJ's own tools already transcribe on this Mac with Parakeet on CoreML through FluidAudio. K4 (§20) names CoreML as the Mac's fallback for throughput; it is taken here for availability.

## Decision
- **Engine per platform** (`gmclip_ml::engine`). macOS arm64: Parakeet TDT 0.6B v3 on CoreML. Everywhere else: parakeet-rs on ONNX Runtime, unchanged. A Mac whose CoreML engine is not ready (no helper, or its model set does not verify) uses the ONNX engine when that one is whole; when neither is, the reason given is the CoreML engine's (the model is not installed, or it is installed and the helper is missing: `tools/build_asr_helper.sh`). `GMCLIP_ASR_ENGINE=coreml|onnx` names one engine and turns the fallback off.
- **A helper process, not a binding** (R-ARCH-2; `gmclip-ml` forbids `unsafe`, and no crate is added). The helper is FluidAudio's `fluidaudiocli` (Apache-2.0) at commit `88d6d8166880dee1ac7c32c80f8e10cd782f8ca8`, installed as `gmclip-asr-coreml` beside the executable and looked up there only (`GMCLIP_ASR_COREML_HELPER`, an absolute path, for tests and the lab). gmclip never downloads it; `dev-app-mac.sh` and `bundle-mac.sh` copy it into `Contents/MacOS` and sign it, so the bundle's seal covers it (R-LOAD-1's rule for loaded code).
- **One call, one process** (`crates/gmclip-ml/src/coreml.rs`): the audio as a 16 kHz mono 16-bit WAV in a 0700 directory under the OS temp directory, removed whatever the outcome; the helper started by absolute path with a cleared environment and no stdio (it prints the transcript; logs carry none); killed on cancel and at a deadline; its JSON result parsed into words on the source clock. The helper exits 0 when it failed, so a missing or unreadable result is the failure and is tried once more.
- **The helper is sandboxed** (`/usr/bin/sandbox-exec`): no network, no writes under `models/coreml`. FluidAudio answers a failed model load by deleting the model folder and downloading it again from Hugging Face's `main`, and the CLI has no offline switch. The sandbox is what keeps a download "a click, never silent" and the pinned files the only ones loaded (R-LOAD-2).
- **The model set is pinned file by file**: 23 files (four compiled `.mlmodelc` trees, int8 encoder, and the vocabularies), 483 256 769 bytes, from `FluidInference/parakeet-tdt-0.6b-v3-coreml` @ `aed02740059203c4a87495924f685de3722ae9ce`. A pin's name may now be a nested relative path; `ModelCache` walks the tree and refuses a symlinked directory, a file that is not a pin at any depth, and a path with `..`. The cache directory is `models/coreml/parakeet-tdt-0.6b-v3`: the helper loads `<--model-dir>/../parakeet-tdt-0.6b-v3` whatever the last component says.
- **Same input level as the ONNX engine** (one gain per buffer to −20 dBFS speech, `norm1`). `asr_revision` is `parakeet-tdt-0.6b-v3-coreml@<pins>+fluidaudio-88d6d816/int8/norm1`, so stored ONNX words and windows are never mixed with these.
- **Required and extras** (the app's download). `installed` means the default engine's files are in the cache, verified: on a Mac the CoreML set; elsewhere the int8 ONNX set and the platform's ORT. Everything else is an extra, fetched after, best effort, never failing the download or holding back `installed`, and reported in the status (`extras_missing`, `extras_unavailable`). On a Mac every extra runs on ORT, so the extras are counted and fetched only while ORT is in the cache; while it is not, a download ends by trying ORT's archive once (44 MB, uncounted) and reports the refusal. `bytes` is what a download started now fetches, and it fetches no more. A CoreML file FluidAudio already has (`~/Library/Application Support/FluidAudio/Models/parakeet-tdt-0.6b-v3/`) is installed by the "use a local copy" rule instead of being downloaded.
- **The arbiter, the VAD and search by meaning stay on ORT** and stay unavailable on a Mac without it, as before; the arbiter now says so in its own words.

## Evidence
- Pins: every one of the 23 files in FluidAudio's folder on AJ's Mac equals the Hugging Face revision by size and SHA-256 (checked 2026-12-05); `tools/fetch_models.sh` installed all 23 from there under the same check.
- Speed, M4 Pro, `crates/gmclip-ml/tests/lab_coreml.rs` on a 95 s window of a stream: 198 words in 0.73 s wall per call, process start and model load included (130× real time); the first call at a new model path took 27–61 s while CoreML compiled for the Neural Engine. Checking the 483 MB of pins takes 2.5 s (release), once per process. The helper alone: 0.87–2.3 s wall, 158× real time by its own count.
- The sandbox: the same 197 words with and without it; inside it `curl` cannot resolve a host, and a helper given a folder of another name fails on the write it is denied instead of downloading.
- `the_coreml_engine_hears_through_its_helper` (gmclip-cli): transcribe, a span, listen, sweeps and verify{joins} through the real helper and models.
- curl 8.7.1 (macOS 26) exits 56, not 22, on GitHub's 404: the HTTP status is read as well.

## Not done
- **The helper is built locally.** It is not built or signed in CI, has no hash pin (the build is not reproducible), and `--from` takes the caller's word for the commit.
- **One helper process per call.** Each 90 s window of the outer chunker, each `listen` and each join check pays the process start and model load (0.5–2 s); the first after an install pays the Neural Engine compile.
- **R-ML-2 is not measured for this engine**: word edges against the hand marks, and against the ONNX engine's. Hole filling (decision 0044) is the ONNX engine's and is not applied here. R-ML-1's per-node EP log does not exist: CoreML reports none.
- **Short clips.** A clip under about 1.5 s that stops mid-word is heard unreliably (words added at the cut, or none): measured on 0.35–1.0 s cuts of one sentence. A join check whose part starts at its source's first half second can fail on it.
- `sandbox-exec` is deprecated by Apple, though shipped; an App-Sandboxed gmclip would need another way to confine the helper.
- The download's `done` event does not carry what happened to the extras (its schema is the UI's generated `events.ts`): read `models_status`.
- Windows and Linux: compiled paths unchanged in intent, tested on macOS only.

## Sections changed
- `spec/SPEC.md` §9: the ASR row (an engine per platform; the helper, its sandbox and its pins), the "If K4 fires" bullet.
- `spec/SPEC.md` §20: the K4 row (taken on macOS arm64 by this decision).
- `spec/model-register.md`: 23 rows for the CoreML set, a section for the helper (commit, licence).
- `tools/fetch_models.sh` (the CoreML set before ORT; ORT's 404 not fatal on macOS), `tools/build_asr_helper.sh` (new), `app/scripts/dev-app-mac.sh`, `app/scripts/bundle-mac.sh`.
