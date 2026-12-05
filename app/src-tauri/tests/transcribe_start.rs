//! `transcribe_start` (the transcript pane's "Transcribe this video"): one video of the
//! open project heard through the app's analyzer on request. It starts a job for a video
//! without a transcript, reports a job already hearing it instead of starting another,
//! and starts again over a run that went without the speech model, whose reason stays on
//! the pane's data until then. A fake ASR host stands in for the speech model.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gmclip_app::core::{AppCore, Dirs};
use gmclip_app::ipc::{CallRequestWire, Ctx};
use gmclip_core::host::{
    AnalysisBlob, AnalysisHost, AudioSource, EdgeRule, Heard, HeardWord, HostError, MeasuredEdge,
    SpanLoudness, SweepCandidates, Transcribed,
};
use gmclip_model::Flicks;
use serde_json::{Value, json};

const SEC: i64 = 705_600_000;
/// Two windows (20 s, then the rest).
const TOTAL_S: i64 = 60;
const MISSING: &str = "the speech model is not installed";

/// A speech model that can be missing, and whose windows and analysis can be held.
#[derive(Debug, Default)]
struct Fake {
    /// No model: a transcription is refused as the real host refuses it.
    missing: AtomicBool,
    /// Each window waits while this is set (a job that stays `transcribing`).
    hold: AtomicBool,
    /// The analysis after the transcription waits while this is set (`analysing`).
    hold_analysis: AtomicBool,
    /// Jobs that reached the ASR (first windows asked for).
    jobs: AtomicUsize,
}

fn held(flag: &AtomicBool, cancel: &AtomicBool) -> Result<(), HostError> {
    while flag.load(Ordering::SeqCst) {
        if cancel.load(Ordering::Relaxed) {
            return Err(HostError::Failed("cancelled".into()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

impl AnalysisHost for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }
    fn analyze(
        &self,
        _: &AudioSource,
        cancel: &AtomicBool,
    ) -> Result<Vec<AnalysisBlob>, HostError> {
        held(&self.hold_analysis, cancel)?;
        Ok(vec![])
    }
    fn transcribe(
        &self,
        _: &AudioSource,
        span: Option<(Flicks, Flicks)>,
        cancel: &AtomicBool,
    ) -> Result<Transcribed, HostError> {
        let (a, b) = span.map_or((0, TOTAL_S * SEC), |(a, b)| (a.0, b.0));
        if a == 0 {
            self.jobs.fetch_add(1, Ordering::SeqCst);
        }
        if self.missing.load(Ordering::SeqCst) {
            return Err(HostError::Unsupported(MISSING));
        }
        held(&self.hold, cancel)?;
        let words = (0..TOTAL_S / 5)
            .map(|k| k * 5 * SEC + SEC)
            .filter(|t| *t >= a && *t + SEC / 2 <= b)
            .map(|t| HeardWord {
                text: format!("w{}", t / SEC),
                start: Flicks(t),
                end: Flicks(t + SEC / 2),
                confidence: None,
            })
            .collect();
        Ok(Transcribed {
            revision: "fake@1/span".into(),
            words,
        })
    }
    fn listen(&self, _: &AudioSource, _: Flicks, _: Flicks) -> Result<Heard, HostError> {
        Err(HostError::Unsupported("fake"))
    }
    fn loudness(&self, _: &AudioSource, _: Flicks, _: Flicks) -> Result<SpanLoudness, HostError> {
        Err(HostError::Unsupported("fake"))
    }
    fn edge(
        &self,
        _: &AudioSource,
        _: EdgeRule,
        _: (&str, Flicks, Flicks),
        _: Option<(&str, Flicks, Flicks)>,
    ) -> Result<MeasuredEdge, HostError> {
        Err(HostError::Unsupported("fake"))
    }
    fn pauses(
        &self,
        _: &AudioSource,
        _: &[(Flicks, Flicks)],
        _: Flicks,
        _: Flicks,
        _: &[HeardWord],
    ) -> Result<SweepCandidates, HostError> {
        Err(HostError::Unsupported("fake"))
    }
    fn fillers(
        &self,
        _: &AudioSource,
        _: &[(Flicks, Flicks)],
        _: &[HeardWord],
    ) -> Result<SweepCandidates, HostError> {
        Err(HostError::Unsupported("fake"))
    }
    fn blob_summary(
        &self,
        _: &str,
        _: &[u8],
        _: Flicks,
        _: Flicks,
        _: usize,
    ) -> Result<Value, HostError> {
        Err(HostError::Unsupported("fake"))
    }
}

fn wait_for(mut f: impl FnMut() -> bool, max: Duration) -> bool {
    let t = Instant::now();
    while t.elapsed() < max {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

struct World {
    root: PathBuf,
    core: Arc<AppCore>,
    ctx: Ctx,
    host: Arc<Fake>,
    pid: String,
}

impl World {
    /// An open project with no video yet, on the fake host.
    fn new(tag: &str) -> World {
        let root =
            std::env::temp_dir().join(format!("gmclip-trstart-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let host = Arc::new(Fake::default());
        let core = AppCore::with_analyzer(
            Dirs {
                app_data: root.join("app"),
                library: root.join("lib"),
                exports: root.join("exports"),
            },
            gmclip_app::analysis::Analyzer::with_host(host.clone()),
        );
        let pid = core.create_project("words").unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let ctx = Ctx::headless(core.clone(), Arc::default());
        World {
            root,
            core,
            ctx,
            host,
            pid,
        }
    }

    fn source(&self, name: &str) -> String {
        self.core
            .call(
                &self.pid,
                "source_add",
                json!({"path": format!("/m/{name}.mp4"), "fingerprint": format!("fp-{name}"),
                       "probe": {"duration": TOTAL_S * SEC, "tracks": [{"index": 0, "kind": "video", "codec": "h264", "width": 1920, "height": 1080,
                                  "fps": {"num": 30, "den": 1}, "timescale": 15360, "gop_max_s": 2.0}], "audio_tracks": []}}),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// A cut that plays the first ten seconds of `source`.
    fn cut(&self, source: &str) -> String {
        let cut = self
            .core
            .call(&self.pid, "cut_create", json!({"title": "t"}))
            .unwrap()["output"]["cut"]
            .as_str()
            .unwrap()
            .to_owned();
        self.core
            .call(
                &self.pid,
                "part_add",
                json!({"cut": cut, "media": {"source": source}, "src_in": 0, "src_out": 10 * SEC}),
            )
            .unwrap();
        cut
    }

    /// The command as the window sends it: `{ok, output}` or `{ok: false, error}`.
    fn ask(&self, args: Value) -> Value {
        gmclip_app::ipc::dispatch(
            &self.ctx,
            CallRequestWire {
                command: "transcribe_start".into(),
                args,
                project: Some(self.pid.clone()),
                request_id: None,
                gesture: None,
            },
        )
    }

    fn view(&self, cut: &str) -> Value {
        gmclip_app::transcript::transcript_view(&self.core, &self.pid, cut).unwrap()
    }

    fn phase(&self, source: &str) -> String {
        self.core
            .analysis
            .progress(&self.pid, source)
            .map(|p| p.phase)
            .unwrap_or_default()
    }

    fn jobs(&self) -> usize {
        self.host.jobs.load(Ordering::SeqCst)
    }

    fn end(self) {
        self.host.hold.store(false, Ordering::SeqCst);
        self.host.hold_analysis.store(false, Ordering::SeqCst);
        self.core.shutdown();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn it_starts_a_job_and_a_second_ask_while_it_runs_starts_no_other() {
    let w = World::new("twice");
    let src = w.source("talk");
    let cut = w.cut(&src);
    assert_eq!(w.view(&cut)["state"], "none");
    assert!(w.view(&cut)["progress"].is_null(), "nothing ran yet");

    // the pane's button: no source named, the video the cut shows
    w.host.hold.store(true, Ordering::SeqCst);
    let r = w.ask(json!({"cut": cut}));
    assert_eq!(r["ok"], true, "{r}");
    assert_eq!(r["output"]["started"], true, "{r}");
    assert_eq!(r["output"]["running"], false, "{r}");
    assert_eq!(r["output"]["source"], src.as_str(), "{r}");
    assert!(wait_for(|| w.jobs() == 1, Duration::from_secs(10)));
    assert_eq!(w.view(&cut)["progress"]["phase"], "transcribing");

    // a second click (and one naming the source): reported, not doubled
    for args in [json!({"cut": cut}), json!({"source": src})] {
        let r = w.ask(args);
        assert_eq!(r["output"]["started"], false, "{r}");
        assert_eq!(r["output"]["running"], true, "{r}");
        assert_eq!(r["output"]["phase"], "transcribing", "{r}");
    }
    // even `force` does not double a job that is hearing it
    let r = w.ask(json!({"source": src, "force": true}));
    assert_eq!(r["output"]["running"], true, "{r}");
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(w.jobs(), 1, "one job");

    // it runs to the end: the words are the pane's
    w.host.hold.store(false, Ordering::SeqCst);
    assert!(wait_for(
        || w.phase(&src) == "done",
        Duration::from_secs(20)
    ));
    let v = w.view(&cut);
    assert_eq!(v["state"], "ok", "{v}");
    assert!(v["text"].as_array().unwrap().len() >= 10, "{v}");
    assert_eq!(w.jobs(), 1);

    // a video that has its words is left alone, unless `force` asks for a new hearing
    let r = w.ask(json!({"cut": cut}));
    assert_eq!(r["output"]["started"], false, "{r}");
    assert_eq!(r["output"]["running"], false, "{r}");
    assert_eq!(r["output"]["transcript"], true, "{r}");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(w.jobs(), 1);
    let r = w.ask(json!({"cut": cut, "force": true}));
    assert_eq!(r["output"]["started"], true, "{r}");
    assert!(wait_for(
        || w.jobs() == 2 && w.phase(&src) == "done",
        Duration::from_secs(20)
    ));
    w.end();
}

#[test]
fn a_run_without_the_speech_model_keeps_its_reason_and_starts_again() {
    let w = World::new("missing");
    let src = w.source("talk");
    let cut = w.cut(&src);

    // as on open, with no model on this machine: the run ends `done` with the reason
    w.host.missing.store(true, Ordering::SeqCst);
    w.core.analysis.ensure(&w.core, &w.pid);
    assert!(wait_for(
        || w.phase(&src) == "done",
        Duration::from_secs(10)
    ));
    let v = w.view(&cut);
    assert_eq!(v["state"], "none", "{v}");
    assert_eq!(v["progress"]["phase"], "done", "{v}");
    assert_eq!(v["progress"]["asr_error"], MISSING, "the pane can say why");
    assert!(v["text"].as_array().unwrap().is_empty());
    // opening it again this session does not hear it again on its own
    w.core.analysis.ensure(&w.core, &w.pid);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(w.jobs(), 1);

    // still no model: asking again fails the same way, and says so again
    let r = w.ask(json!({"cut": cut}));
    assert_eq!(r["output"]["started"], true, "{r}");
    assert!(wait_for(
        || w.jobs() == 2 && w.phase(&src) == "done",
        Duration::from_secs(10)
    ));
    assert_eq!(w.view(&cut)["progress"]["asr_error"], MISSING);

    // the model arrives; the button starts it over, and the stale reason goes at once
    w.host.missing.store(false, Ordering::SeqCst);
    w.host.hold.store(true, Ordering::SeqCst);
    let r = w.ask(json!({"cut": cut}));
    assert_eq!(r["output"]["started"], true, "{r}");
    let v = w.view(&cut);
    assert!(v["progress"]["asr_error"].is_null(), "{v}");
    assert_ne!(v["progress"]["phase"], "done", "{v}");
    w.host.hold.store(false, Ordering::SeqCst);
    assert!(wait_for(
        || w.phase(&src) == "done",
        Duration::from_secs(20)
    ));
    let v = w.view(&cut);
    assert_eq!(v["state"], "ok", "{v}");
    assert!(v["progress"]["asr_error"].is_null(), "{v}");
    assert!(v["progress"]["error"].is_null(), "{v}");
    assert_eq!(w.jobs(), 3);
    w.end();
}

#[test]
fn a_job_still_analysing_is_replaced_and_does_not_write_over_the_new_one() {
    let w = World::new("analysing");
    let src = w.source("talk");
    let cut = w.cut(&src);

    // no model: the transcription is refused, the analysis after it is still running
    w.host.missing.store(true, Ordering::SeqCst);
    w.host.hold_analysis.store(true, Ordering::SeqCst);
    w.core.analysis.ensure(&w.core, &w.pid);
    assert!(wait_for(
        || w.phase(&src) == "analysing",
        Duration::from_secs(10)
    ));
    assert_eq!(w.view(&cut)["progress"]["asr_error"], MISSING);

    // the button now: a new job, which the stopped one's end does not mark failed
    w.host.missing.store(false, Ordering::SeqCst);
    let r = w.ask(json!({"cut": cut}));
    assert_eq!(r["output"]["started"], true, "{r}");
    assert!(wait_for(
        || w.phase(&src) == "analysing" && w.view(&cut)["state"] == "ok",
        Duration::from_secs(20)
    ));
    std::thread::sleep(Duration::from_millis(200));
    let pr = w.core.analysis.progress(&w.pid, &src).unwrap();
    assert_eq!(
        pr.phase, "analysing",
        "the first job's end is not this one's"
    );
    assert_eq!(pr.error, None);
    assert_eq!(pr.asr_error, None);
    w.host.hold_analysis.store(false, Ordering::SeqCst);
    assert!(wait_for(
        || w.phase(&src) == "done",
        Duration::from_secs(10)
    ));
    assert_eq!(w.jobs(), 2);
    w.end();
}

#[test]
fn it_names_its_video_by_source_group_member_or_cut_and_refuses_the_rest() {
    let w = World::new("args");
    w.host.hold.store(true, Ordering::SeqCst);
    let a = w.source("cam");
    let b = w.source("mic");
    let loose = w.source("other");
    let group = w
        .core
        .call(
            &w.pid,
            "sync_group_create",
            json!({"members": [{"source": a, "role": "both", "offset": 0},
                               {"source": b, "role": "audio", "offset": 0}]}),
        )
        .unwrap()["output"]["group"]
        .as_str()
        .unwrap()
        .to_owned();

    // several videos and none named: refused, nothing started
    let r = w.ask(json!({}));
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(r["error"]["code"], "Invalid", "{r}");
    // not a video of this project, and arguments of the wrong kind
    let r = w.ask(json!({"source": "01J00000000000000000000009"}));
    assert_eq!(r["error"]["code"], "NotFound", "{r}");
    for bad in [
        json!({"source": 5}),
        json!({"cut": true}),
        json!({"source": loose, "force": "yes"}),
    ] {
        let r = w.ask(bad);
        assert_eq!(r["error"]["code"], "Invalid", "{r}");
    }
    assert!(w.core.analysis.progress(&w.pid, &loose).is_none());

    // a member of a same-recording group is heard as its group (the words' owner)
    let r = w.ask(json!({"source": b}));
    assert_eq!(r["output"]["started"], true, "{r}");
    assert_eq!(r["output"]["source"], group.as_str(), "{r}");
    let r = w.ask(json!({"source": group}));
    assert_eq!(r["output"]["running"], true, "{r}");
    // another video waits its turn, and is reported as waiting
    let r = w.ask(json!({"source": loose}));
    assert_eq!(r["output"]["started"], true, "{r}");
    assert!(wait_for(
        || w.phase(&loose) == "queued",
        Duration::from_secs(10)
    ));
    let r = w.ask(json!({"source": loose}));
    assert_eq!(r["output"]["running"], true, "{r}");
    assert_eq!(r["output"]["phase"], "queued", "{r}");
    assert_eq!(w.jobs(), 1, "one at a time");
    w.end();
}
