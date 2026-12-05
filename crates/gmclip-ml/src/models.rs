//! The model register and cache (SPEC §9 R-ML-3, §15.3; SR R-LOAD-1/2).
//!
//! Every file gmclip loads at runtime (model weights and the ONNX Runtime dylib) has a
//! row here with its SHA-256 and size. A pin's name is a path relative to its model
//! directory: one file name, or a nested path for a model that is a directory tree (the
//! compiled CoreML models, decision 0060). A file loads only from an **absolute** path under
//! the cache root (or, in a release, the signed bundle) and only after its hash equals
//! the pin; a symlink is refused rather than followed. Nothing in this module talks to
//! the network: the CDN downloader lands with the CDN (B13). Until then the lab cache
//! is filled by `tools/fetch_models.sh` (dev-only, curl + `shasum`), and a user's
//! "use a local copy" goes through [`ModelCache::install_local_copy`], which refuses
//! a file whose hash is not the pin ("This file is not the model gmclip ships").
//!
//! `spec/model-register.md` is the human-readable register; a test keeps its hashes
//! equal to the ones below.

use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use crate::MlError;
use crate::sha256;

/// One pinned file.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PinnedFile {
    /// The file's path under the model directory, `/`-separated: a file name or a nested
    /// relative path (never absolute, never with `..`; [`pin_path`] checks it).
    pub name: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    /// Where the lab fetch takes it from (never fetched by the app; R-ML-3's CDN replaces it).
    pub upstream: &'static str,
}

/// One register row.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ModelEntry {
    pub id: &'static str,
    /// Directory under the cache root.
    pub dir: &'static str,
    pub weights_licence: &'static str,
    pub code_licence: &'static str,
    pub source: &'static str,
    pub files: &'static [PinnedFile],
}

macro_rules! hf {
    ($f:literal) => {
        concat!(
            "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce/",
            $f
        )
    };
}

/// Parakeet TDT 0.6B v3, int8 ONNX export (encoder + decoder/joint + vocabulary).
pub const PARAKEET_TDT_V3_INT8: ModelEntry = ModelEntry {
    id: "parakeet-tdt-0.6b-v3-int8",
    dir: "models/parakeet-tdt-0.6b-v3-int8",
    weights_licence: "CC-BY-4.0",
    code_licence: "MIT OR Apache-2.0 (parakeet-rs 0.4.1)",
    source: "nvidia/parakeet-tdt-0.6b-v3, ONNX by istupakov/parakeet-tdt-0.6b-v3-onnx @ 8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce",
    files: &[
        PinnedFile {
            name: "encoder-model.int8.onnx",
            sha256: "6139d2fa7e1b086097b277c7149725edbab89cc7c7ae64b23c741be4055aff09",
            size: 652_183_999,
            upstream: hf!("encoder-model.int8.onnx"),
        },
        PinnedFile {
            name: "decoder_joint-model.int8.onnx",
            sha256: "eea7483ee3d1a30375daedc8ed83e3960c91b098812127a0d99d1c8977667a70",
            size: 18_202_004,
            upstream: hf!("decoder_joint-model.int8.onnx"),
        },
        PinnedFile {
            name: "vocab.txt",
            sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
            size: 93_939,
            upstream: hf!("vocab.txt"),
        },
        PinnedFile {
            name: "config.json",
            sha256: "666903c76b9798caf2c210afd4f6cd60b08a8dbf9800ec8d7a3bc0d2148ac466",
            size: 97,
            upstream: hf!("config.json"),
        },
    ],
};

/// The forced-alignment pieces for the same model (decision 0006): NeMo's preprocessor
/// exported to ONNX and the fp32 decoder/joint (the int8 joint quantises activations per
/// call, so a joint grid would not equal frame-by-frame steps). The encoder and the
/// vocabulary come from [`PARAKEET_TDT_V3_INT8`]. A directory of its own, so parakeet-rs
/// (which prefers an fp32 joint when it sees one) keeps decoding with the int8 one.
pub const PARAKEET_ALIGNER: ModelEntry = ModelEntry {
    id: "parakeet-tdt-0.6b-v3-aligner",
    dir: "models/parakeet-tdt-0.6b-v3-aligner",
    weights_licence: "CC-BY-4.0",
    code_licence: "gmclip (own TDT forward algorithm)",
    source: "nvidia/parakeet-tdt-0.6b-v3, ONNX by istupakov/parakeet-tdt-0.6b-v3-onnx @ 8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce",
    files: &[
        PinnedFile {
            name: "nemo128.onnx",
            sha256: "a9fde1486ebfcc08f328d75ad4610c67835fea58c73ba57e3209a6f6cf019e9f",
            size: 139_764,
            upstream: hf!("nemo128.onnx"),
        },
        PinnedFile {
            name: "decoder_joint-model.onnx",
            sha256: "e978ddf6688527182c10fde2eb4b83068421648985ef23f7a86be732be8706c1",
            size: 72_520_893,
            upstream: hf!("decoder_joint-model.onnx"),
        },
    ],
};

/// Silero VAD v6.2.1 (MIT).
pub const SILERO_VAD_V6_2_1: ModelEntry = ModelEntry {
    id: "silero-vad-v6.2.1",
    dir: "models/silero-vad-v6.2.1",
    weights_licence: "MIT",
    code_licence: "MIT",
    source: "snakers4/silero-vad tag v6.2.1, src/silero_vad/data/silero_vad.onnx",
    files: &[
        PinnedFile {
            name: "silero_vad.onnx",
            sha256: "1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3",
            size: 2_327_524,
            upstream: "https://raw.githubusercontent.com/snakers4/silero-vad/v6.2.1/src/silero_vad/data/silero_vad.onnx",
        },
        PinnedFile {
            name: "LICENSE",
            sha256: "2e63e9a38b6e8fc0c7bc37ce174caca1862870856c6daf5697cfb785e925520b",
            size: 1_075,
            upstream: "https://raw.githubusercontent.com/snakers4/silero-vad/v6.2.1/LICENSE",
        },
    ],
};

/// ONNX Runtime 1.30.0, Microsoft's macOS arm64 release (MIT). One per process.
pub const ORT_1_30_0_MACOS_ARM64: ModelEntry = ModelEntry {
    id: "onnxruntime-1.30.0-osx-arm64",
    dir: "models/onnxruntime-1.30.0",
    weights_licence: "n/a",
    code_licence: "MIT (+ ThirdPartyNotices.txt)",
    source: "github.com/microsoft/onnxruntime release v1.30.0 (commit f2c39fe2f838cf35ce7da92824f5a5e3ee6e88a7), onnxruntime-osx-arm64-1.30.0.tgz sha256 6ebb5062a934537c352937821f9fe9718e7de1a2db1122a93dd363ffd53a7012",
    files: &[PinnedFile {
        name: "libonnxruntime.1.30.0.dylib",
        sha256: "bcc9110f9d638a119de2db7afb3ba9a1da8085f0cb3401e1c48ae1caf450b6fa",
        size: 43_879_424,
        upstream: "https://github.com/microsoft/onnxruntime/releases/download/v1.30.0/onnxruntime-osx-arm64-1.30.0.tgz",
    }],
};

/// ONNX Runtime 1.30.0, Microsoft's Windows x64 release (MIT; CPU execution provider).
/// The DLL is Authenticode-signed by Microsoft Corporation (checked when pinned).
pub const ORT_1_30_0_WINDOWS_X64: ModelEntry = ModelEntry {
    id: "onnxruntime-1.30.0-win-x64",
    dir: "models/onnxruntime-1.30.0-win-x64",
    weights_licence: "n/a",
    code_licence: "MIT (+ ThirdPartyNotices.txt)",
    source: "github.com/microsoft/onnxruntime release v1.30.0 (commit f2c39fe2f838cf35ce7da92824f5a5e3ee6e88a7), onnxruntime-win-x64-1.30.0.zip sha256 c6ba983baf5681af108599675d2a89c2d145512d02de28aed0bff177cd0ba949",
    files: &[PinnedFile {
        name: "onnxruntime.dll",
        sha256: "7e39e2bdbba836d98071ef28620735ba36a47c554cf794585269aecc50fab0da",
        size: 16_462_648,
        upstream: "https://github.com/microsoft/onnxruntime/releases/download/v1.30.0/onnxruntime-win-x64-1.30.0.zip",
    }],
};

macro_rules! hfc {
    ($f:literal) => {
        concat!(
            "https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/aed02740059203c4a87495924f685de3722ae9ce/",
            $f
        )
    };
}

/// Parakeet TDT 0.6B v3 compiled for CoreML (decision 0060): the macOS arm64 default
/// speech engine, run by the FluidAudio helper process ([`crate::coreml`]). Four compiled
/// models (`.mlmodelc` directories: preprocessor, int8 encoder, decoder, joint) and the
/// vocabularies, 483256769 bytes in 23 files.
///
/// The directory's last component is the folder name FluidAudio looks for beside the
/// `--model-dir` it is given ([`crate::coreml::FLUIDAUDIO_FOLDER`]); it sits alone under
/// `models/coreml`, the one directory the helper is denied writes to.
pub const PARAKEET_TDT_V3_COREML: ModelEntry = ModelEntry {
    id: "parakeet-tdt-0.6b-v3-coreml",
    dir: "models/coreml/parakeet-tdt-0.6b-v3",
    weights_licence: "CC-BY-4.0",
    code_licence: "Apache-2.0 (FluidAudio @ 88d6d8166880dee1ac7c32c80f8e10cd782f8ca8, helper process)",
    source: "nvidia/parakeet-tdt-0.6b-v3, CoreML by FluidInference/parakeet-tdt-0.6b-v3-coreml @ aed02740059203c4a87495924f685de3722ae9ce",
    files: &[
        PinnedFile {
            name: "Decoder.mlmodelc/analytics/coremldata.bin",
            sha256: "4238c4e81ecd0dc94bd7dfbb60f7e2cc824107c1ffe0387b8607b72833dba350",
            size: 243,
            upstream: hfc!("Decoder.mlmodelc/analytics/coremldata.bin"),
        },
        PinnedFile {
            name: "Decoder.mlmodelc/coremldata.bin",
            sha256: "18647af085d87bd8f3121c8a9b4d4564c1ede038dab63d295b4e745cf2d7fb99",
            size: 554,
            upstream: hfc!("Decoder.mlmodelc/coremldata.bin"),
        },
        PinnedFile {
            name: "Decoder.mlmodelc/metadata.json",
            sha256: "a39e93cd8371b8ded92635c7804fcd0590f0d1dd9415c6d19a0484be073077d9",
            size: 3_427,
            upstream: hfc!("Decoder.mlmodelc/metadata.json"),
        },
        PinnedFile {
            name: "Decoder.mlmodelc/model.mil",
            sha256: "ef2a0a281695398a62fde86ac269c68f73d5b578d7ed3b31f2ba91a2d1ea1f35",
            size: 13_110,
            upstream: hfc!("Decoder.mlmodelc/model.mil"),
        },
        PinnedFile {
            name: "Decoder.mlmodelc/weights/weight.bin",
            sha256: "48adf0f0d47c406c8253d4f7fef967436a39da14f5a65e66d5a4b407be355d41",
            size: 23_604_992,
            upstream: hfc!("Decoder.mlmodelc/weights/weight.bin"),
        },
        PinnedFile {
            name: "Encoder.mlmodelc/analytics/coremldata.bin",
            sha256: "42e638870d73f26b332918a3496ce36793fbb413a81cbd3d16ba01328637a105",
            size: 243,
            upstream: hfc!("Encoder.mlmodelc/analytics/coremldata.bin"),
        },
        PinnedFile {
            name: "Encoder.mlmodelc/coremldata.bin",
            sha256: "d48034a167a82e88fc3df64f60af963ab3983538271175b8319e7d5720a0fb86",
            size: 485,
            upstream: hfc!("Encoder.mlmodelc/coremldata.bin"),
        },
        PinnedFile {
            name: "Encoder.mlmodelc/metadata.json",
            sha256: "da24da9cca943fb29d7fa8e376d57fca7cb3aa08ca51b956b0b0e56813f087e9",
            size: 2_921,
            upstream: hfc!("Encoder.mlmodelc/metadata.json"),
        },
        PinnedFile {
            name: "Encoder.mlmodelc/model.mil",
            sha256: "ed7b19156ca29fa7dfd6891deb9fda4b0e8893f68597c985d135736546a43808",
            size: 959_769,
            upstream: hfc!("Encoder.mlmodelc/model.mil"),
        },
        PinnedFile {
            name: "Encoder.mlmodelc/weights/weight.bin",
            sha256: "e2020f323703477a5b21d7c2d282c403e371afb5962e79877e3033e73ba6f421",
            size: 445_187_200,
            upstream: hfc!("Encoder.mlmodelc/weights/weight.bin"),
        },
        PinnedFile {
            name: "JointDecisionv3.mlmodelc/analytics/coremldata.bin",
            sha256: "26def4bf73dd56d29dee21c8ef97cb8969e62f6120ed1adc91e46828e2737b6c",
            size: 243,
            upstream: hfc!("JointDecisionv3.mlmodelc/analytics/coremldata.bin"),
        },
        PinnedFile {
            name: "JointDecisionv3.mlmodelc/coremldata.bin",
            sha256: "f5fc08b741400f0088492c9e839418b1e18522f19cba28d361dd030c5f398342",
            size: 521,
            upstream: hfc!("JointDecisionv3.mlmodelc/coremldata.bin"),
        },
        PinnedFile {
            name: "JointDecisionv3.mlmodelc/metadata.json",
            sha256: "d9307211b9a37e0f0ac260c7660b1571a3de25841035cfdf9b58fd40425f890f",
            size: 3_453,
            upstream: hfc!("JointDecisionv3.mlmodelc/metadata.json"),
        },
        PinnedFile {
            name: "JointDecisionv3.mlmodelc/model.mil",
            sha256: "be60732943389a047175111a83f8839f3eb39d4803adafa828a0871b2f39818d",
            size: 11_775,
            upstream: hfc!("JointDecisionv3.mlmodelc/model.mil"),
        },
        PinnedFile {
            name: "JointDecisionv3.mlmodelc/weights/weight.bin",
            sha256: "4e0e63d840032f7f07ddb1d64446051166281e5491bf22da8a945c41f6eedb3e",
            size: 12_642_764,
            upstream: hfc!("JointDecisionv3.mlmodelc/weights/weight.bin"),
        },
        PinnedFile {
            name: "Preprocessor.mlmodelc/analytics/coremldata.bin",
            sha256: "c9beeb989c8d66f8be11df59bc6df277ec76cee404f6865b46243835ef562f6d",
            size: 243,
            upstream: hfc!("Preprocessor.mlmodelc/analytics/coremldata.bin"),
        },
        PinnedFile {
            name: "Preprocessor.mlmodelc/coremldata.bin",
            sha256: "dbde3f2300842c1fd51ef3ff948a0bcffe65ffd2dca10707f2509f32c1d65b1d",
            size: 486,
            upstream: hfc!("Preprocessor.mlmodelc/coremldata.bin"),
        },
        PinnedFile {
            name: "Preprocessor.mlmodelc/metadata.json",
            sha256: "2a98699e22d279dd37fa1d238aeb1c6db1df0d6fad687775324157689d8f3acf",
            size: 2_841,
            upstream: hfc!("Preprocessor.mlmodelc/metadata.json"),
        },
        PinnedFile {
            name: "Preprocessor.mlmodelc/model.mil",
            sha256: "4b8518a956450fec57f06c2a21bdffc26973f7f1fa6842fb38fe917f896b6b93",
            size: 28_181,
            upstream: hfc!("Preprocessor.mlmodelc/model.mil"),
        },
        PinnedFile {
            name: "Preprocessor.mlmodelc/weights/weight.bin",
            sha256: "129b76e3aeafa8afa3ea76d995b964b145fe83700d579f6ff42c4c38fa0968ea",
            size: 491_072,
            upstream: hfc!("Preprocessor.mlmodelc/weights/weight.bin"),
        },
        PinnedFile {
            name: "config.json",
            sha256: "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a",
            size: 2,
            upstream: hfc!("config.json"),
        },
        PinnedFile {
            name: "parakeet_v3_vocab.json",
            sha256: "7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735",
            size: 151_122,
            upstream: hfc!("parakeet_v3_vocab.json"),
        },
        PinnedFile {
            name: "parakeet_vocab.json",
            sha256: "7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735",
            size: 151_122,
            upstream: hfc!("parakeet_vocab.json"),
        },
    ],
};

/// Every ONNX Runtime build in the register; a machine needs only its own
/// ([`crate::runtime::platform_entry`]).
pub const ORT_BUILDS: &[&ModelEntry] = &[&ORT_1_30_0_MACOS_ARM64, &ORT_1_30_0_WINDOWS_X64];

/// Does this machine need `e`? Of the runtimes, only this platform's; the CoreML model
/// set only where CoreML is the speech engine ([`crate::coreml::supported_here`]); every
/// other model everywhere.
pub fn needed_here(e: &ModelEntry) -> bool {
    if ORT_BUILDS
        .iter()
        .any(|o| std::ptr::eq(*o, e) || o.id == e.id)
    {
        crate::runtime::platform_entry().is_some_and(|p| p.id == e.id)
    } else if e.id == PARAKEET_TDT_V3_COREML.id {
        crate::coreml::supported_here()
    } else {
        true
    }
}

/// all-MiniLM-L6-v2 (Apache-2.0): 384-d sentence embeddings for search by meaning (L.02),
/// the fp32 ONNX export in the upstream repository and its WordPiece vocabulary.
pub const MINILM_L6_V2: ModelEntry = ModelEntry {
    id: "all-minilm-l6-v2",
    dir: "models/all-minilm-l6-v2",
    weights_licence: "Apache-2.0",
    code_licence: "gmclip (own WordPiece tokenizer and mean pooling)",
    source: "sentence-transformers/all-MiniLM-L6-v2 @ 1110a243fdf4706b3f48f1d95db1a4f5529b4d41",
    files: &[
        PinnedFile {
            name: "model.onnx",
            sha256: "6fd5d72fe4589f189f8ebc006442dbb529bb7ce38f8082112682524616046452",
            size: 90_405_214,
            upstream: "https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/resolve/1110a243fdf4706b3f48f1d95db1a4f5529b4d41/onnx/model.onnx",
        },
        PinnedFile {
            name: "vocab.txt",
            sha256: "07eced375cec144d27c900241f3e339478dec958f92fddbc551f295c992038a3",
            size: 231_508,
            upstream: "https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/resolve/1110a243fdf4706b3f48f1d95db1a4f5529b4d41/vocab.txt",
        },
    ],
};

/// Every register row.
pub const REGISTER: &[&ModelEntry] = &[
    &PARAKEET_TDT_V3_INT8,
    &PARAKEET_ALIGNER,
    &SILERO_VAD_V6_2_1,
    &ORT_1_30_0_MACOS_ARM64,
    &ORT_1_30_0_WINDOWS_X64,
    &MINILM_L6_V2,
    &PARAKEET_TDT_V3_COREML,
];

/// The cache root: `<OS cache dir>/gmclip` (`~/Library/Caches/gmclip` on macOS).
pub fn default_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let p = if cfg!(target_os = "macos") {
        home?.join("Library/Caches/gmclip")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("gmclip")
    } else {
        match std::env::var_os("XDG_CACHE_HOME") {
            Some(x) => PathBuf::from(x).join("gmclip"),
            None => home?.join(".cache/gmclip"),
        }
    };
    p.is_absolute().then_some(p)
}

/// A model whose files all matched their pins.
#[derive(Clone, Debug)]
pub struct VerifiedModel {
    pub entry: &'static ModelEntry,
    pub dir: PathBuf,
}

impl VerifiedModel {
    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Checks every file again, where it was verified: for an engine that reads the
    /// files anew on each call (the CoreML helper) instead of holding them in memory.
    pub fn verify_again(&self) -> Result<(), MlError> {
        verify_dir(&self.dir, self.entry, &|| false)
    }

    /// What the files look like now ([`stamp`]).
    pub fn stamp(&self) -> Option<Stamp> {
        stamp(&self.dir, self.entry)
    }
}

/// Each pin's length and modification time, in register order.
pub type Stamp = Vec<(u64, Option<std::time::SystemTime>)>;

/// What `e`'s files under `dir` look like now: `None` unless every pin is a regular file
/// reached through real directories. Cheap (no hashing), so **not a verification**: it
/// tells a caller that has verified the files whether they have been touched since.
pub fn stamp(dir: &Path, e: &ModelEntry) -> Option<Stamp> {
    e.files
        .iter()
        .map(|f| {
            let p = real_file(dir, &pin_path(f.name).ok()?)?;
            let m = fs::symlink_metadata(p).ok()?;
            m.file_type()
                .is_file()
                .then(|| (m.len(), m.modified().ok()))
        })
        .collect()
}

/// The model cache.
#[derive(Clone, Debug)]
pub struct ModelCache {
    root: PathBuf,
}

/// Text files a model directory may hold besides its pins (never loaded).
pub const DOC_FILES: &[&str] = &[
    "LICENSE",
    "NOTICE",
    "MODEL_CARD.md",
    "ThirdPartyNotices.txt",
];

/// Creates `dir` (and parents) owner-only (0700 on Unix; SR R-PROTO-4).
fn create_private_dir(dir: &Path) -> Result<(), MlError> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
        .map_err(|_| MlError::Load("cannot create the cache"))
}

/// The user-facing refusal for a wrong local copy (R-LOAD-2).
pub const NOT_OUR_MODEL: &str = "This file is not the model gmclip ships";

fn regular_file_len(p: &Path) -> Option<u64> {
    let m = fs::symlink_metadata(p).ok()?;
    m.file_type().is_file().then_some(m.len())
}

impl ModelCache {
    /// `root` must be absolute (R-LOAD-1: nothing loads from a relative path).
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, MlError> {
        let root = root.into();
        if !root.is_absolute() {
            return Err(MlError::Load("cache root is not absolute"));
        }
        Ok(Self { root })
    }

    pub fn default_cache() -> Result<Self, MlError> {
        Self::new(default_root().ok_or(MlError::Load("no cache directory"))?)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn dir(&self, e: &ModelEntry) -> PathBuf {
        self.root.join(e.dir)
    }

    /// Checks every file of `e`: a regular file (not a symlink), the pinned size, the
    /// pinned SHA-256.
    ///
    /// The directory may hold nothing else but licence texts ([`DOC_FILES`], at its top):
    /// a loader that picks files by name (parakeet-rs prefers `encoder-model.onnx` over
    /// the pinned `.int8.` file, and falls back to any `encoder*.onnx`) must find only
    /// pinned files. A model with nested pins is walked whole: a subdirectory must lie on
    /// the way to a pin and be a real directory (a symlinked one is refused, never
    /// followed), and every file in it must be a pin.
    pub fn verify(&self, e: &'static ModelEntry) -> Result<VerifiedModel, MlError> {
        self.verify_until(e, &|| false)
    }

    /// [`ModelCache::verify`], stopping with [`MlError::Cancelled`] when `stop` says so
    /// (checked every MiB of the hashing).
    pub fn verify_until(
        &self,
        e: &'static ModelEntry,
        stop: &dyn Fn() -> bool,
    ) -> Result<VerifiedModel, MlError> {
        let dir = self.dir(e);
        verify_dir(&dir, e, stop)?;
        Ok(VerifiedModel { entry: e, dir })
    }

    /// What `e`'s files look like now ([`stamp`]).
    pub fn stamp(&self, e: &ModelEntry) -> Option<Stamp> {
        stamp(&self.dir(e), e)
    }

    /// The pins of `e` a download has to fetch: none when the model verifies; else every
    /// pin that is not, in place, a regular file of the pinned size and hash (reached
    /// through real directories only).
    pub fn missing_files(&self, e: &'static ModelEntry) -> Vec<&'static PinnedFile> {
        if self.verify(e).is_ok() {
            return Vec::new();
        }
        let dir = self.dir(e);
        e.files
            .iter()
            .filter(|f| {
                let whole = pin_path(f.name).ok().and_then(|rel| real_file(&dir, &rel));
                !whole.is_some_and(|p| check_file(&p, f, &|| false).is_ok())
            })
            .collect()
    }

    /// Are all of `e`'s files there with their pinned sizes? A cheap look for choosing a
    /// message, **not** a verification: nothing is hashed and nothing may load on it.
    pub fn looks_installed(&self, e: &ModelEntry) -> bool {
        let dir = self.dir(e);
        e.files.iter().all(|f| {
            pin_path(f.name)
                .ok()
                .and_then(|rel| real_file(&dir, &rel))
                .is_some_and(|p| regular_file_len(&p) == Some(f.size))
        })
    }

    /// "Use a local copy" (R-LOAD-2): copies `src` in as `name` only if its hash is the
    /// pin. Written to a temp file, re-hashed, then renamed into place. A nested `name`
    /// gets its directories made (owner-only); a link or file standing where one of them
    /// belongs is removed first, never followed.
    pub fn install_local_copy(
        &self,
        e: &'static ModelEntry,
        name: &str,
        src: &Path,
    ) -> Result<PathBuf, MlError> {
        let pin = e
            .files
            .iter()
            .find(|f| f.name == name)
            .ok_or(MlError::Load("not a file of this model"))?;
        let rel = pin_path(pin.name)?;
        if regular_file_len(src) != Some(pin.size) {
            return Err(MlError::Refused(NOT_OUR_MODEL));
        }
        let (h, _) = sha256::file_hex(src).map_err(|_| MlError::Load("cannot read the copy"))?;
        if h != pin.sha256 {
            return Err(MlError::Refused(NOT_OUR_MODEL));
        }
        let dir = self.dir(e);
        create_private_dir(&dir)?;
        let mut at = dir.clone();
        for c in rel.parent().into_iter().flat_map(Path::components) {
            at.push(c);
            match fs::symlink_metadata(&at) {
                Ok(m) if m.file_type().is_dir() => continue,
                // a link (or a file) where a directory of the model belongs: the link
                // itself goes, whatever it points at is left alone
                Ok(_) => fs::remove_file(&at).map_err(|_| MlError::Load("cannot install"))?,
                Err(_) => {}
            }
            create_private_dir(&at)?;
        }
        let dst = dir.join(&rel);
        // a staging name outside the model directory (which must hold only pins), created
        // fresh: never through a link someone left at that path
        let tmp = self
            .root
            .join(format!(".{}.{}.partial", e.id, pin.name.replace('/', "_")));
        let _ = fs::remove_file(&tmp);
        {
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp)
                .map_err(|_| MlError::Load("cannot copy"))?;
            let mut inp = fs::File::open(src).map_err(|_| MlError::Load("cannot copy"))?;
            std::io::copy(&mut inp, &mut out).map_err(|_| MlError::Load("cannot copy"))?;
            out.flush().map_err(|_| MlError::Load("cannot copy"))?;
        }
        if let Err(err) = check_file(&tmp, pin, &|| false) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        if fs::rename(&tmp, &dst).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err(MlError::Load("cannot install"));
        }
        Ok(dst)
    }

    /// Installs a model archive (plain ustar, as R-ML-3's CDN will serve it) safely
    /// (R-LOAD-2): entries with an absolute path, a `..` component, a symlink or hard
    /// link, or any type but file/directory are refused; only files named in the
    /// register row are extracted (plus `LICENSE`, `NOTICE`, `MODEL_CARD.md`); the
    /// extracted total may not exceed 1.5 × `declared_size`. Everything lands in a
    /// staging directory and is hash-checked before it is moved into place. Archives are
    /// flat: a model with nested pins (the CoreML set) is not installed from one.
    pub fn install_archive(
        &self,
        e: &'static ModelEntry,
        archive: &Path,
        declared_size: u64,
    ) -> Result<VerifiedModel, MlError> {
        let dir = self.dir(e);
        let staging = self.root.join(format!(".{}.staging", e.id));
        let _ = fs::remove_dir_all(&staging);
        create_private_dir(&staging)?;
        let result = (|| {
            let f = fs::File::open(archive).map_err(|_| MlError::Load("cannot open archive"))?;
            extract_ustar(f, &staging, e, declared_size)?;
            for pin in e.files {
                check_file(&staging.join(pin.name), pin, &|| false)?;
            }
            // the directory is replaced whole: no file of an older install survives
            let _ = fs::remove_dir_all(&dir);
            create_private_dir(&dir)?;
            for entry in fs::read_dir(&staging).map_err(|_| MlError::Load("staging"))? {
                let entry = entry.map_err(|_| MlError::Load("staging"))?;
                fs::rename(entry.path(), dir.join(entry.file_name()))
                    .map_err(|_| MlError::Load("cannot install"))?;
            }
            Ok(())
        })();
        let _ = fs::remove_dir_all(&staging);
        result?;
        self.verify(e)
    }
}

/// `dir/rel` when `dir` and every directory on the way down are real directories (no
/// link is followed); the file itself is for the caller to check.
fn real_file(dir: &Path, rel: &Path) -> Option<PathBuf> {
    let is_dir = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_dir());
    let mut at = dir.to_path_buf();
    if !is_dir(&at) {
        return None;
    }
    for c in rel.parent().into_iter().flat_map(Path::components) {
        at.push(c);
        if !is_dir(&at) {
            return None;
        }
    }
    Some(dir.join(rel))
}

/// [`ModelCache::verify_until`] of the model directory `dir`.
fn verify_dir(dir: &Path, e: &ModelEntry, stop: &dyn Fn() -> bool) -> Result<(), MlError> {
    if fs::symlink_metadata(dir)
        .map(|m| !m.file_type().is_dir())
        .unwrap_or(true)
    {
        return Err(MlError::ModelMissing(e.id.to_owned()));
    }
    only_pins(dir, "", e)?;
    for f in e.files {
        check_file(&dir.join(pin_path(f.name)?), f, stop)?;
    }
    Ok(())
}

/// A pin's name as a path under its model directory. The name must already be the safe
/// relative path it stands for: `/`-separated normal components only (no root, no drive,
/// no `..`, no `.`, no empty component, no backslash).
pub fn pin_path(name: &str) -> Result<PathBuf, MlError> {
    let rel = safe_relative(name).map_err(|_| MlError::Refused("pin path"))?;
    let same = rel
        .components()
        .map(|c| c.as_os_str().to_str())
        .eq(name.split('/').map(Some));
    if !same {
        return Err(MlError::Refused("pin path"));
    }
    Ok(rel)
}

/// Refuses anything under `dir` that is not a pin of `e` (or, at the top, a licence
/// text): `rel` is `dir`'s `/`-separated path under the model directory (`""` = the top).
/// A directory is entered only if a pin lies beneath it and it is a real directory.
fn only_pins(dir: &Path, rel: &str, e: &ModelEntry) -> Result<(), MlError> {
    let unreadable = |_| MlError::Load("cannot read the model directory");
    for entry in fs::read_dir(dir).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let name = entry.file_name();
        let name = name.to_str().unwrap_or("");
        let path = if rel.is_empty() {
            name.to_owned()
        } else {
            format!("{rel}/{name}")
        };
        if e.files.iter().any(|f| f.name == path) || (rel.is_empty() && DOC_FILES.contains(&name)) {
            // a pin's own type, size and hash are checked by `check_file`
            continue;
        }
        let on_the_way = !name.is_empty()
            && e.files.iter().any(|f| {
                f.name
                    .strip_prefix(path.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
            });
        if !on_the_way {
            return Err(MlError::Refused("unpinned file in the model directory"));
        }
        // `DirEntry::file_type` does not follow links
        let kind = entry.file_type().map_err(unreadable)?;
        if kind.is_symlink() {
            return Err(MlError::Refused(
                "symlinked directory in the model directory",
            ));
        }
        if !kind.is_dir() {
            return Err(MlError::Refused("unpinned file in the model directory"));
        }
        only_pins(&entry.path(), &path, e)?;
    }
    Ok(())
}

fn check_file(p: &Path, pin: &PinnedFile, stop: &dyn Fn() -> bool) -> Result<(), MlError> {
    match regular_file_len(p) {
        None => return Err(MlError::ModelMissing(pin.name.to_owned())),
        Some(n) if n != pin.size => return Err(MlError::Refused(NOT_OUR_MODEL)),
        Some(_) => {}
    }
    let (h, _) = sha256::file_hex_until(p, stop)
        .map_err(|_| MlError::Load("cannot read a model file"))?
        .ok_or(MlError::Cancelled)?;
    if h != pin.sha256 {
        return Err(MlError::Refused(NOT_OUR_MODEL));
    }
    Ok(())
}

/// Files an archive may carry besides the pinned ones (R-ML-3).
const ARCHIVE_EXTRAS: &[&str] = DOC_FILES;

fn octal(field: &[u8]) -> Result<u64, MlError> {
    let s = field
        .iter()
        .take_while(|&&b| b != 0 && b != b' ')
        .copied()
        .collect::<Vec<u8>>();
    let s = std::str::from_utf8(&s).map_err(|_| MlError::Refused("archive header"))?;
    let s = s.trim_start_matches(' ');
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8).map_err(|_| MlError::Refused("archive header"))
}

fn cstr(field: &[u8]) -> Result<&str, MlError> {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    std::str::from_utf8(&field[..end]).map_err(|_| MlError::Refused("archive name"))
}

/// A safe relative path: no root, prefix, `..` or `.` tricks, no backslashes.
fn safe_relative(name: &str) -> Result<PathBuf, MlError> {
    if name.is_empty() || name.contains('\\') || name.contains(':') {
        return Err(MlError::Refused("archive path"));
    }
    let p = Path::new(name);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(s) => out.push(s),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(MlError::Refused("archive path"));
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(MlError::Refused("archive path"));
    }
    Ok(out)
}

fn extract_ustar(
    mut r: impl Read,
    dst: &Path,
    e: &ModelEntry,
    declared_size: u64,
) -> Result<(), MlError> {
    // 1.5 × the declared size (R-LOAD-2), and never more than the pins plus 1 MiB of
    // licence text, whatever the caller declared
    let pinned: u64 = e.files.iter().map(|f| f.size).sum();
    let cap = (declared_size.saturating_mul(3) / 2).min(pinned + (1 << 20));
    let mut total = 0u64;
    let mut header = [0u8; 512];
    let mut zero_blocks = 0;
    loop {
        if r.read_exact(&mut header).is_err() {
            return Err(MlError::Refused("archive truncated"));
        }
        if header.iter().all(|&b| b == 0) {
            zero_blocks += 1;
            if zero_blocks == 2 {
                return Ok(());
            }
            continue;
        }
        zero_blocks = 0;
        // checksum: sum of the header with the checksum field as spaces
        let want = octal(&header[148..156])?;
        let got: u64 = header
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    u64::from(b)
                }
            })
            .sum();
        if want != got {
            return Err(MlError::Refused("archive checksum"));
        }
        if &header[257..262] != b"ustar" {
            return Err(MlError::Refused("not a ustar archive"));
        }
        let name = cstr(&header[0..100])?;
        let prefix = cstr(&header[345..500])?;
        let full = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        let size = octal(&header[124..136])?;
        let kind = header[156];
        let rel = safe_relative(&full)?;
        match kind {
            b'5' => {
                // directories carry no data; nothing is created for them
                if size != 0 {
                    return Err(MlError::Refused("archive directory with data"));
                }
                continue;
            }
            b'0' | 0 => {}
            // '1' hard link, '2' symlink, and every extension header (pax, GNU long
            // names) are refused outright.
            _ => return Err(MlError::Refused("archive entry type")),
        }
        total = total.saturating_add(size);
        if total > cap {
            return Err(MlError::Refused("archive larger than declared"));
        }
        // flat model archives: allow a single leading directory, keep the file name
        let file_name = rel
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(MlError::Refused("archive path"))?
            .to_owned();
        if rel.components().count() > 2 {
            return Err(MlError::Refused("archive path"));
        }
        let pin = e.files.iter().find(|f| f.name == file_name);
        if pin.is_some_and(|p| p.size != size) {
            return Err(MlError::Refused(NOT_OUR_MODEL));
        }
        let wanted = pin.is_some() || ARCHIVE_EXTRAS.contains(&file_name.as_str());
        let padded = size.div_ceil(512) * 512;
        if !wanted {
            // skip its data
            std::io::copy(&mut (&mut r).take(padded), &mut std::io::sink())
                .map_err(|_| MlError::Refused("archive truncated"))?;
            continue;
        }
        let out_path = dst.join(&file_name);
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&out_path)
            .map_err(|_| MlError::Refused("archive repeats a file"))?;
        let copied = std::io::copy(&mut (&mut r).take(size), &mut out)
            .map_err(|_| MlError::Load("cannot extract"))?;
        if copied != size {
            return Err(MlError::Refused("archive truncated"));
        }
        out.flush().map_err(|_| MlError::Load("cannot extract"))?;
        std::io::copy(&mut (&mut r).take(padded - size), &mut std::io::sink())
            .map_err(|_| MlError::Refused("archive truncated"))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static TINY: ModelEntry = ModelEntry {
        id: "tiny",
        dir: "models/tiny",
        weights_licence: "MIT",
        code_licence: "MIT",
        source: "test",
        files: &[PinnedFile {
            name: "w.bin",
            // sha256("weights")
            sha256: "fdbd8fe5c5d9e5d5c5d2df7d2b2a0e7b5b0a7dbf2f0d2d38b8d3b70b1d6c0bd0",
            size: 7,
            upstream: "",
        }],
    };

    fn tiny() -> &'static ModelEntry {
        // the pin is computed, so the test does not depend on a hand-copied digest
        static E: std::sync::OnceLock<ModelEntry> = std::sync::OnceLock::new();
        static F: std::sync::OnceLock<[PinnedFile; 1]> = std::sync::OnceLock::new();
        let files = F.get_or_init(|| {
            let h: &'static str = Box::leak(sha256::hex(b"weights").into_boxed_str());
            [PinnedFile {
                sha256: h,
                ..TINY.files[0]
            }]
        });
        E.get_or_init(|| ModelEntry { files, ..TINY })
    }

    fn scratch(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "gmclip-ml-models-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    /// A ustar archive from `(name, typeflag, data)` entries.
    fn ustar(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, kind, data) in entries {
            let mut h = [0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            h[100..107].copy_from_slice(b"0000644");
            h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
            h[136..147].copy_from_slice(b"00000000000");
            h[156] = *kind;
            if *kind == b'2' {
                h[157..163].copy_from_slice(b"/etc/x");
            }
            h[257..263].copy_from_slice(b"ustar\0");
            h[263..265].copy_from_slice(b"00");
            h[148..156].copy_from_slice(b"        ");
            let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
            h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            out.extend_from_slice(&h);
            out.extend_from_slice(data);
            out.resize(out.len().div_ceil(512) * 512, 0);
        }
        out.extend_from_slice(&[0u8; 1024]);
        out
    }

    #[test]
    fn relative_roots_are_refused() {
        assert!(ModelCache::new("models").is_err());
    }

    #[test]
    fn local_copy_needs_the_pinned_hash() {
        let root = scratch("copy");
        let cache = ModelCache::new(&root).unwrap();
        let wrong = root.join("wrong.bin");
        fs::write(&wrong, b"weighTs").unwrap();
        assert_eq!(
            cache
                .install_local_copy(tiny(), "w.bin", &wrong)
                .unwrap_err(),
            MlError::Refused(NOT_OUR_MODEL)
        );
        assert!(cache.verify(tiny()).is_err());
        let right = root.join("right.bin");
        fs::write(&right, b"weights").unwrap();
        cache.install_local_copy(tiny(), "w.bin", &right).unwrap();
        cache.verify(tiny()).unwrap();
        // an unpinned model file beside the pins is refused (a loader might pick it)
        fs::write(cache.dir(tiny()).join("encoder-model.onnx"), b"x").unwrap();
        assert_eq!(
            cache.verify(tiny()).unwrap_err(),
            MlError::Refused("unpinned file in the model directory")
        );
        fs::remove_file(cache.dir(tiny()).join("encoder-model.onnx")).unwrap();
        fs::write(cache.dir(tiny()).join("LICENSE"), b"MIT").unwrap();
        cache.verify(tiny()).unwrap();
        // a file swapped after install is caught at load
        fs::write(cache.dir(tiny()).join("w.bin"), b"WEIGHTS").unwrap();
        assert_eq!(
            cache.verify(tiny()).unwrap_err(),
            MlError::Refused(NOT_OUR_MODEL)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_model_is_not_followed() {
        let root = scratch("link");
        let cache = ModelCache::new(&root).unwrap();
        let real = root.join("real.bin");
        fs::write(&real, b"weights").unwrap();
        fs::create_dir_all(cache.dir(tiny())).unwrap();
        std::os::unix::fs::symlink(&real, cache.dir(tiny()).join("w.bin")).unwrap();
        assert!(matches!(
            cache.verify(tiny()),
            Err(MlError::ModelMissing(_))
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn archives_install_safely() {
        let root = scratch("tar");
        let cache = ModelCache::new(&root).unwrap();
        let ok = root.join("ok.tar");
        fs::write(
            &ok,
            ustar(&[
                ("tiny/", b'5', b""),
                ("tiny/w.bin", b'0', b"weights"),
                ("tiny/LICENSE", b'0', b"MIT"),
                ("tiny/other.txt", b'0', b"skipped"),
            ]),
        )
        .unwrap();
        cache.install_archive(tiny(), &ok, 20).unwrap();
        assert!(cache.dir(tiny()).join("LICENSE").exists());
        assert!(!cache.dir(tiny()).join("other.txt").exists());

        type Entry<'a> = (&'a str, u8, &'a [u8]);
        let bad: &[(&str, Vec<Entry<'_>>, u64)] = &[
            ("traversal", vec![("../w.bin", b'0', b"weights")], 20),
            ("absolute", vec![("/tmp/w.bin", b'0', b"weights")], 20),
            (
                "nested-dotdot",
                vec![("tiny/../../w.bin", b'0', b"weights")],
                20,
            ),
            ("symlink", vec![("tiny/w.bin", b'2', b"")], 20),
            ("hardlink", vec![("tiny/w.bin", b'1', b"")], 20),
            ("pax", vec![("tiny/w.bin", b'x', b"")], 20),
            ("too-big", vec![("tiny/w.bin", b'0', b"weights")], 4),
            ("wrong-hash", vec![("tiny/w.bin", b'0', b"weighTs")], 20),
            (
                "repeat",
                vec![
                    ("tiny/w.bin", b'0', b"weights"),
                    ("w.bin", b'0', b"weights"),
                ],
                20,
            ),
        ];
        for (tag, entries, declared) in bad {
            let root2 = scratch(tag);
            let cache2 = ModelCache::new(&root2).unwrap();
            let p = root2.join("a.tar");
            fs::write(&p, ustar(entries)).unwrap();
            assert!(
                matches!(
                    cache2.install_archive(tiny(), &p, *declared),
                    Err(MlError::Refused(_))
                ),
                "{tag}"
            );
            assert!(!cache2.dir(tiny()).join("w.bin").exists(), "{tag}");
            assert!(
                !root2.join("w.bin").exists() && !root2.parent().unwrap().join("w.bin").exists(),
                "{tag}"
            );
            let _ = fs::remove_dir_all(root2);
        }
        // truncated
        let t = root.join("t.tar");
        let mut bytes = ustar(&[("tiny/w.bin", b'0', b"weights")]);
        bytes.truncate(600);
        fs::write(&t, bytes).unwrap();
        assert!(cache.install_archive(tiny(), &t, 20).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn register_rows_are_well_formed() {
        let mut ids = std::collections::BTreeSet::new();
        for e in REGISTER {
            assert!(ids.insert(e.id), "duplicate id {}", e.id);
            assert!(!e.files.is_empty());
            for f in e.files {
                assert_eq!(f.sha256.len(), 64);
                assert!(
                    f.sha256
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                );
                assert!(f.size > 0);
                pin_path(f.name).unwrap();
                assert!(f.upstream.starts_with("https://"), "{}", f.name);
            }
            // no pin is a directory another pin lies under, and none repeats
            for (i, a) in e.files.iter().enumerate() {
                for b in &e.files[i + 1..] {
                    assert_ne!(a.name, b.name);
                    assert!(!b.name.starts_with(&format!("{}/", a.name)));
                    assert!(!a.name.starts_with(&format!("{}/", b.name)));
                }
            }
        }
    }

    /// The CoreML set is the 23 files FluidAudio loads, in the folder it looks for, each
    /// from the pinned Hugging Face revision under its own path.
    #[test]
    fn the_coreml_set_is_laid_out_for_the_helper() {
        let e = &PARAKEET_TDT_V3_COREML;
        assert_eq!(e.files.len(), 23);
        assert_eq!(e.files.iter().map(|f| f.size).sum::<u64>(), 483_256_769);
        assert_eq!(
            Path::new(e.dir).file_name().and_then(|n| n.to_str()),
            Some(crate::coreml::FLUIDAUDIO_FOLDER)
        );
        for model in ["Preprocessor", "Encoder", "Decoder", "JointDecisionv3"] {
            for part in [
                "analytics/coremldata.bin",
                "coremldata.bin",
                "metadata.json",
                "model.mil",
                "weights/weight.bin",
            ] {
                let name = format!("{model}.mlmodelc/{part}");
                assert!(e.files.iter().any(|f| f.name == name), "{name}");
            }
        }
        for f in e.files {
            assert!(
                f.upstream.ends_with(&format!(
                    "/aed02740059203c4a87495924f685de3722ae9ce/{}",
                    f.name
                )),
                "{}",
                f.name
            );
        }
        assert!(REGISTER.iter().any(|r| r.id == e.id));
        // the rows older code indexes stay where they were
        assert_eq!(REGISTER[0].id, PARAKEET_TDT_V3_INT8.id);
        assert_eq!(ORT_BUILDS[1].id, ORT_1_30_0_WINDOWS_X64.id);
    }

    #[test]
    fn pin_paths_are_plain_relative_paths() {
        assert_eq!(pin_path("w.bin").unwrap(), PathBuf::from("w.bin"));
        assert_eq!(
            pin_path("a.mlmodelc/weights/weight.bin").unwrap(),
            Path::new("a.mlmodelc").join("weights").join("weight.bin")
        );
        for bad in [
            "",
            "/w.bin",
            "../w.bin",
            "a/../w.bin",
            "a/./w.bin",
            "./w.bin",
            "a//w.bin",
            "a/",
            "a\\w.bin",
            "c:/w.bin",
        ] {
            assert!(pin_path(bad).is_err(), "{bad:?}");
        }
    }

    /// A model with nested pins, hashes computed.
    fn tree() -> &'static ModelEntry {
        static E: std::sync::OnceLock<ModelEntry> = std::sync::OnceLock::new();
        static F: std::sync::OnceLock<[PinnedFile; 3]> = std::sync::OnceLock::new();
        let files = F.get_or_init(|| {
            let pin = |name: &'static str, body: &[u8]| PinnedFile {
                name,
                sha256: Box::leak(sha256::hex(body).into_boxed_str()),
                size: body.len() as u64,
                upstream: "",
            };
            [
                pin("m.mlmodelc/weights/weight.bin", b"weights"),
                pin("m.mlmodelc/model.mil", b"program"),
                pin("vocab.json", b"{}"),
            ]
        });
        E.get_or_init(|| ModelEntry {
            id: "tree",
            dir: "models/coreml/tree",
            files,
            ..TINY
        })
    }

    fn install_tree(root: &Path, cache: &ModelCache) {
        for (name, body) in [
            ("m.mlmodelc/weights/weight.bin", &b"weights"[..]),
            ("m.mlmodelc/model.mil", b"program"),
            ("vocab.json", b"{}"),
        ] {
            let src = root.join("src.bin");
            fs::write(&src, body).unwrap();
            let dst = cache.install_local_copy(tree(), name, &src).unwrap();
            assert_eq!(dst, cache.dir(tree()).join(name));
        }
    }

    #[test]
    fn nested_pins_install_and_verify() {
        let root = scratch("nested");
        let cache = ModelCache::new(&root).unwrap();
        // nothing there yet
        assert!(matches!(
            cache.verify(tree()),
            Err(MlError::ModelMissing(_))
        ));
        install_tree(&root, &cache);
        let m = cache.verify(tree()).unwrap();
        assert_eq!(
            fs::read(m.file("m.mlmodelc/weights/weight.bin")).unwrap(),
            b"weights"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(cache.dir(tree()).join("m.mlmodelc/weights"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        // nothing is staged inside the model directory or left beside it
        assert!(fs::read_dir(&root).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".partial")
        }));
        // a name that is not a pin, or that climbs out, installs nothing
        let src = root.join("src.bin");
        fs::write(&src, b"weights").unwrap();
        for bad in ["../w.bin", "m.mlmodelc/../../w.bin", "/tmp/w.bin", "other"] {
            assert!(cache.install_local_copy(tree(), bad, &src).is_err());
        }
        // a wrong copy is refused under a nested name too
        fs::write(&src, b"weighTs").unwrap();
        assert_eq!(
            cache
                .install_local_copy(tree(), "m.mlmodelc/weights/weight.bin", &src)
                .unwrap_err(),
            MlError::Refused(NOT_OUR_MODEL)
        );
        cache.verify(tree()).unwrap();

        let dir = cache.dir(tree());
        let unpinned = MlError::Refused("unpinned file in the model directory");
        // an unpinned file at any depth
        for extra in ["m.mlmodelc/extra.bin", "m.mlmodelc/weights/extra.bin"] {
            fs::write(dir.join(extra), b"x").unwrap();
            assert_eq!(cache.verify(tree()).unwrap_err(), unpinned, "{extra}");
            fs::remove_file(dir.join(extra)).unwrap();
        }
        // licence texts belong at the top only
        fs::write(dir.join("LICENSE"), b"CC-BY-4.0").unwrap();
        cache.verify(tree()).unwrap();
        fs::write(dir.join("m.mlmodelc/LICENSE"), b"x").unwrap();
        assert_eq!(cache.verify(tree()).unwrap_err(), unpinned);
        fs::remove_file(dir.join("m.mlmodelc/LICENSE")).unwrap();
        // a directory no pin lies under, even an empty one
        fs::create_dir(dir.join("other.mlmodelc")).unwrap();
        assert_eq!(cache.verify(tree()).unwrap_err(), unpinned);
        fs::remove_dir(dir.join("other.mlmodelc")).unwrap();
        fs::create_dir(dir.join("m.mlmodelc/analytics")).unwrap();
        assert_eq!(cache.verify(tree()).unwrap_err(), unpinned);
        fs::remove_dir(dir.join("m.mlmodelc/analytics")).unwrap();
        // a nested file swapped after install is caught
        fs::write(dir.join("m.mlmodelc/model.mil"), b"PROGRAM").unwrap();
        assert_eq!(
            cache.verify(tree()).unwrap_err(),
            MlError::Refused(NOT_OUR_MODEL)
        );
        // and a missing one is missing
        fs::remove_file(dir.join("m.mlmodelc/model.mil")).unwrap();
        assert_eq!(
            cache.verify(tree()).unwrap_err(),
            MlError::ModelMissing("m.mlmodelc/model.mil".into())
        );
        // which is what a download fetches: that file and no other
        assert!(!cache.looks_installed(tree()));
        let todo: Vec<&str> = cache.missing_files(tree()).iter().map(|f| f.name).collect();
        assert_eq!(todo, ["m.mlmodelc/model.mil"]);
        // a file of the right size and the wrong bytes looks installed and is still fetched
        fs::write(dir.join("m.mlmodelc/model.mil"), b"PROGRAM").unwrap();
        assert!(cache.looks_installed(tree()));
        assert_eq!(cache.missing_files(tree()).len(), 1);
        // a cancelled check stops
        fs::write(dir.join("m.mlmodelc/model.mil"), b"program").unwrap();
        assert!(cache.missing_files(tree()).is_empty());
        // a verified model can be checked again in place, and says when it was touched
        let m = cache.verify(tree()).unwrap();
        let before = m.stamp().unwrap();
        assert_eq!(cache.stamp(tree()), Some(before.clone()));
        assert_eq!(before.len(), 3);
        m.verify_again().unwrap();
        fs::write(dir.join("vocab.json"), b"{ }").unwrap();
        assert_ne!(m.stamp(), Some(before));
        assert_eq!(
            m.verify_again().unwrap_err(),
            MlError::Refused(NOT_OUR_MODEL)
        );
        fs::remove_file(dir.join("vocab.json")).unwrap();
        assert_eq!(m.stamp(), None);
        assert!(matches!(m.verify_again(), Err(MlError::ModelMissing(_))));
        assert_eq!(
            cache.verify_until(tree(), &|| true).unwrap_err(),
            MlError::Cancelled
        );
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_inside_a_nested_model_are_not_followed() {
        use std::os::unix::fs::symlink;
        let root = scratch("nested-link");
        let cache = ModelCache::new(&root).unwrap();
        install_tree(&root, &cache);
        let dir = cache.dir(tree());
        // the real files, moved out and linked back as a directory
        let outside = root.join("outside.mlmodelc");
        fs::rename(dir.join("m.mlmodelc"), &outside).unwrap();
        symlink(&outside, dir.join("m.mlmodelc")).unwrap();
        assert_eq!(
            cache.verify(tree()).unwrap_err(),
            MlError::Refused("symlinked directory in the model directory")
        );
        // what is behind the link is not installed, however right its bytes are
        assert!(!cache.looks_installed(tree()));
        assert_eq!(cache.stamp(tree()), None);
        let todo: Vec<&str> = cache.missing_files(tree()).iter().map(|f| f.name).collect();
        assert_eq!(
            todo,
            ["m.mlmodelc/weights/weight.bin", "m.mlmodelc/model.mil"]
        );
        // deeper too
        fs::remove_file(dir.join("m.mlmodelc")).unwrap();
        fs::create_dir(dir.join("m.mlmodelc")).unwrap();
        fs::copy(outside.join("model.mil"), dir.join("m.mlmodelc/model.mil")).unwrap();
        symlink(outside.join("weights"), dir.join("m.mlmodelc/weights")).unwrap();
        assert_eq!(
            cache.verify(tree()).unwrap_err(),
            MlError::Refused("symlinked directory in the model directory")
        );
        // a linked file under a pinned name is missing, as in a flat model
        fs::remove_file(dir.join("m.mlmodelc/weights")).unwrap();
        fs::create_dir(dir.join("m.mlmodelc/weights")).unwrap();
        symlink(
            outside.join("weights/weight.bin"),
            dir.join("m.mlmodelc/weights/weight.bin"),
        )
        .unwrap();
        assert!(matches!(
            cache.verify(tree()),
            Err(MlError::ModelMissing(_))
        ));
        // installing replaces a link standing where a directory belongs, and leaves
        // what it pointed at alone
        fs::remove_dir_all(dir.join("m.mlmodelc")).unwrap();
        symlink(&outside, dir.join("m.mlmodelc")).unwrap();
        fs::remove_file(outside.join("model.mil")).unwrap();
        install_tree(&root, &cache);
        cache.verify(tree()).unwrap();
        assert!(
            fs::symlink_metadata(dir.join("m.mlmodelc"))
                .unwrap()
                .file_type()
                .is_dir()
        );
        assert!(!outside.join("model.mil").exists());
        assert_eq!(
            fs::read(outside.join("weights/weight.bin")).unwrap(),
            b"weights"
        );
        // the model directory itself as a link is "not installed"
        let moved = root.join("moved");
        fs::rename(&dir, &moved).unwrap();
        symlink(&moved, &dir).unwrap();
        assert!(matches!(
            cache.verify(tree()),
            Err(MlError::ModelMissing(_))
        ));
        let _ = fs::remove_dir_all(root);
    }

    /// Of the runtimes, exactly this platform's pin; the CoreML set only where CoreML
    /// runs; every other model everywhere.
    #[test]
    fn a_machine_needs_only_its_own_runtime() {
        let here: Vec<&str> = ORT_BUILDS
            .iter()
            .filter(|e| needed_here(e))
            .map(|e| e.id)
            .collect();
        let want: Vec<&str> = crate::runtime::platform_entry()
            .map(|e| e.id)
            .into_iter()
            .collect();
        assert_eq!(here, want);
        for e in REGISTER {
            if e.id == PARAKEET_TDT_V3_COREML.id {
                assert_eq!(
                    needed_here(e),
                    cfg!(all(target_os = "macos", target_arch = "aarch64"))
                );
            } else if !ORT_BUILDS.iter().any(|o| o.id == e.id) {
                assert!(needed_here(e), "{}", e.id);
            }
        }
    }

    #[test]
    fn the_spec_register_lists_every_pin() {
        let md = include_str!("../../../spec/model-register.md");
        // the helper that loads the CoreML rows is named with its commit
        assert!(md.contains(crate::coreml::HELPER_NAME));
        assert!(md.contains(crate::coreml::FLUIDAUDIO_COMMIT));
        for e in REGISTER {
            for f in e.files {
                assert!(
                    md.contains(f.sha256),
                    "spec/model-register.md lacks {} {}",
                    e.id,
                    f.name
                );
                // a nested pin is listed under its own path, with its own size
                if f.name.contains('/') {
                    let row = format!("| `{}` | `{}` | {} |", f.name, f.sha256, f.size);
                    assert!(md.contains(&row), "spec/model-register.md lacks {row}");
                }
            }
        }
    }
}
