//! Which speech engine a machine uses (decision 0060).
//!
//! macOS on Apple Silicon hears with CoreML ([`crate::coreml`]); every other platform
//! with parakeet-rs on ONNX Runtime ([`crate::parakeet`]). A Mac whose CoreML engine is
//! not ready (no helper, or its model set does not verify) falls back to the ONNX engine
//! when that one is whole. [`ENGINE_ENV`] names one engine and turns the fallback off.
//!
//! The choice is pure ([`plan`], [`Plan::choose`]): the hosts say what is ready.

use crate::MlError;
use crate::models::{ModelEntry, PARAKEET_TDT_V3_COREML, PARAKEET_TDT_V3_INT8};

/// `GMCLIP_ASR_ENGINE=coreml|onnx`: use this engine or fail, never the other.
pub const ENGINE_ENV: &str = "GMCLIP_ASR_ENGINE";

/// A speech engine.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Engine {
    /// Parakeet TDT on CoreML in the FluidAudio helper process.
    Coreml,
    /// Parakeet TDT (int8) on ONNX Runtime, in process, via parakeet-rs.
    Onnx,
}

impl Engine {
    /// The name [`ENGINE_ENV`] and the model status use.
    pub fn name(self) -> &'static str {
        match self {
            Engine::Coreml => "coreml",
            Engine::Onnx => "onnx",
        }
    }

    pub fn parse(s: &str) -> Option<Engine> {
        match s.trim().to_ascii_lowercase().as_str() {
            "coreml" => Some(Engine::Coreml),
            "onnx" => Some(Engine::Onnx),
            _ => None,
        }
    }

    /// This platform's default engine.
    pub fn platform_default() -> Engine {
        if crate::coreml::supported_here() {
            Engine::Coreml
        } else {
            Engine::Onnx
        }
    }

    /// The register rows this engine cannot run without, on this platform: the CoreML
    /// model set; or the int8 ONNX set and this platform's ONNX Runtime (none is pinned
    /// for some platforms yet, [`crate::runtime::platform_entry`]).
    pub fn requires(self) -> Vec<&'static ModelEntry> {
        match self {
            Engine::Coreml => vec![&PARAKEET_TDT_V3_COREML],
            Engine::Onnx => std::iter::once(&PARAKEET_TDT_V3_INT8)
                .chain(crate::runtime::platform_entry())
                .collect(),
        }
    }
}

/// The engine [`ENGINE_ENV`] names (`None`: unset or empty).
pub fn forced() -> Result<Option<Engine>, MlError> {
    let v = std::env::var_os(ENGINE_ENV);
    forced_from(v.as_deref().map(|s| s.to_string_lossy()).as_deref())
}

/// [`forced`] for a given value of the variable.
pub fn forced_from(value: Option<&str>) -> Result<Option<Engine>, MlError> {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => Engine::parse(v)
            .map(Some)
            .ok_or(MlError::Invalid("GMCLIP_ASR_ENGINE must be coreml or onnx")),
    }
}

/// The engine to use and the one that may stand in for it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub first: Engine,
    pub fallback: Option<Engine>,
}

/// This platform's plan under an override.
pub fn plan(forced: Option<Engine>) -> Plan {
    plan_for(forced, Engine::platform_default())
}

/// [`plan`] for a platform whose default engine is `default`: a named engine stands
/// alone; CoreML by default falls back to ONNX; ONNX by default has no fallback.
pub fn plan_for(forced: Option<Engine>, default: Engine) -> Plan {
    match (forced, default) {
        (Some(e), _) => Plan {
            first: e,
            fallback: None,
        },
        (None, Engine::Coreml) => Plan {
            first: Engine::Coreml,
            fallback: Some(Engine::Onnx),
        },
        (None, Engine::Onnx) => Plan {
            first: Engine::Onnx,
            fallback: None,
        },
    }
}

impl Plan {
    /// The engine that runs, given which are ready: the first when it is, else the
    /// fallback when that is. `Err(first)`: nothing is ready, and the first engine is the
    /// one whose missing piece the user is told about.
    pub fn choose(self, ready: impl Fn(Engine) -> bool) -> Result<Engine, Engine> {
        if ready(self.first) {
            return Ok(self.first);
        }
        match self.fallback {
            Some(f) if ready(f) => Ok(f),
            _ => Err(self.first),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_override_names_one_engine_or_is_refused() {
        assert_eq!(forced_from(None), Ok(None));
        assert_eq!(forced_from(Some("")), Ok(None));
        assert_eq!(forced_from(Some("  ")), Ok(None));
        assert_eq!(forced_from(Some("coreml")), Ok(Some(Engine::Coreml)));
        assert_eq!(forced_from(Some("onnx")), Ok(Some(Engine::Onnx)));
        assert_eq!(forced_from(Some(" CoreML\n")), Ok(Some(Engine::Coreml)));
        for bad in ["whisper", "coreml,onnx", "1"] {
            assert_eq!(
                forced_from(Some(bad)),
                Err(MlError::Invalid("GMCLIP_ASR_ENGINE must be coreml or onnx"))
            );
        }
        for e in [Engine::Coreml, Engine::Onnx] {
            assert_eq!(Engine::parse(e.name()), Some(e));
        }
    }

    #[test]
    fn coreml_is_the_default_on_apple_silicon_and_onnx_elsewhere() {
        let mac = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        assert_eq!(
            Engine::platform_default(),
            if mac { Engine::Coreml } else { Engine::Onnx }
        );
        assert_eq!(plan(None).first, Engine::platform_default());
        assert_eq!(plan(Some(Engine::Onnx)).first, Engine::Onnx);
        assert_eq!(plan(Some(Engine::Onnx)).fallback, None);
    }

    #[test]
    fn a_mac_falls_back_to_onnx_and_an_override_never_falls_back() {
        let only = |e: Engine| move |x: Engine| x == e;
        let (coreml, onnx) = (Engine::Coreml, Engine::Onnx);
        // a Mac by default
        let mac = plan_for(None, coreml);
        assert_eq!(mac.choose(|_| true), Ok(coreml));
        assert_eq!(mac.choose(only(coreml)), Ok(coreml));
        assert_eq!(mac.choose(only(onnx)), Ok(onnx));
        // nothing ready: the CoreML engine's missing piece is what is reported
        assert_eq!(mac.choose(|_| false), Err(coreml));
        // elsewhere ONNX stands alone
        let win = plan_for(None, onnx);
        assert_eq!(win.choose(|_| true), Ok(onnx));
        assert_eq!(win.choose(only(coreml)), Err(onnx));
        // a named engine is used or fails, on either platform
        for default in [coreml, onnx] {
            let p = plan_for(Some(onnx), default);
            assert_eq!(p.choose(|_| true), Ok(onnx));
            assert_eq!(p.choose(only(coreml)), Err(onnx));
            let p = plan_for(Some(coreml), default);
            assert_eq!(p.choose(|_| true), Ok(coreml));
            assert_eq!(p.choose(only(onnx)), Err(coreml));
        }
    }

    #[test]
    fn each_engine_requires_its_own_files() {
        assert_eq!(
            Engine::Coreml
                .requires()
                .iter()
                .map(|e| e.id)
                .collect::<Vec<_>>(),
            ["parakeet-tdt-0.6b-v3-coreml"]
        );
        let onnx: Vec<&str> = Engine::Onnx.requires().iter().map(|e| e.id).collect();
        assert_eq!(onnx[0], "parakeet-tdt-0.6b-v3-int8");
        assert_eq!(
            onnx.get(1).copied(),
            crate::runtime::platform_entry().map(|e| e.id)
        );
        assert!(onnx.len() <= 2);
    }
}
