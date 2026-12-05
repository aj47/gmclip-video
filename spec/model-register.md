# Model register (SPEC §15.3)

One row per runtime file gmclip loads (a file of a model that is a directory tree is named
by its path under the model directory). The SHA-256 and size of every file are pinned in
`crates/gmclip-ml/src/models.rs` (`REGISTER`); a test (`the_spec_register_lists_every_pin`)
fails if a pin there is missing here. Models are **never committed to git**: the lab cache
(`~/Library/Caches/gmclip/`) is filled by `tools/fetch_models.sh`, which checks every hash;
release builds will download from our CDN (R-ML-3, B13) with the same pins.

Counsel sign-off is an M3 item (§15.3); the "Sign-off" column stays empty until then.

| Model | File | SHA-256 | Size (bytes) | Weights licence | Code licence | Training data and terms | Commercial use of derived weights | Source (URL + commit) | Export script | Sign-off |
|---|---|---|---|---|---|---|---|---|---|---|
| Parakeet TDT 0.6B v3, int8 | `encoder-model.int8.onnx` | `6139d2fa7e1b086097b277c7149725edbab89cc7c7ae64b23c741be4055aff09` | 652183999 | CC-BY-4.0 (NVIDIA) | parakeet-rs 0.4.1: MIT OR Apache-2.0 | NVIDIA Granary (per the nvidia/parakeet-tdt-0.6b-v3 model card: ~670k h incl. YTC, YODAS, LibriLight and others; per-dataset terms to be listed for counsel) | Yes under CC-BY-4.0 with attribution (to confirm with counsel, Q-list) | huggingface.co/nvidia/parakeet-tdt-0.6b-v3; ONNX export huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx @ `8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce` | istupakov's (onnx-asr); ours replaces it when the CDN lands (R-ML-3 NOTICE) | — |
| | `decoder_joint-model.int8.onnx` | `eea7483ee3d1a30375daedc8ed83e3960c91b098812127a0d99d1c8977667a70` | 18202004 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `vocab.txt` | `d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d` | 93939 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `config.json` | `666903c76b9798caf2c210afd4f6cd60b08a8dbf9800ec8d7a3bc0d2148ac466` | 97 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| Parakeet TDT 0.6B v3, aligner (decision 0006) | `nemo128.onnx` (NeMo preprocessor) | `a9fde1486ebfcc08f328d75ad4610c67835fea58c73ba57e3209a6f6cf019e9f` | 139764 | CC-BY-4.0 | gmclip (own TDT forward algorithm) | as above | as above | istupakov/parakeet-tdt-0.6b-v3-onnx @ `8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce` | istupakov's | — |
| | `decoder_joint-model.onnx` (fp32) | `e978ddf6688527182c10fde2eb4b83068421648985ef23f7a86be732be8706c1` | 72520893 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| Silero VAD v6.2.1 | `silero_vad.onnx` | `1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3` | 2327524 | MIT | MIT | Silero's own corpora (not itemised upstream; ask) | Yes (MIT) | github.com/snakers4/silero-vad tag `v6.2.1`, `src/silero_vad/data/silero_vad.onnx` | upstream ONNX, unmodified | — |
| | `LICENSE` | `2e63e9a38b6e8fc0c7bc37ce174caca1862870856c6daf5697cfb785e925520b` | 1075 | — | — | — | — | 〃 `LICENSE` | — | — |
| ONNX Runtime 1.30.0 (macOS arm64) | `libonnxruntime.1.30.0.dylib` | `bcc9110f9d638a119de2db7afb3ba9a1da8085f0cb3401e1c48ae1caf450b6fa` | 43879424 | n/a | MIT (+ `ThirdPartyNotices.txt`) | n/a | n/a | github.com/microsoft/onnxruntime release `v1.30.0` (commit `f2c39fe2f838cf35ce7da92824f5a5e3ee6e88a7`), `onnxruntime-osx-arm64-1.30.0.tgz` sha256 `6ebb5062a934537c352937821f9fe9718e7de1a2db1122a93dd363ffd53a7012` | Microsoft's release build; must be re-signed with ours inside the bundle (R-LOAD-1) | — |
| ONNX Runtime 1.30.0 (Windows x64, CPU) | `onnxruntime.dll` | `7e39e2bdbba836d98071ef28620735ba36a47c554cf794585269aecc50fab0da` | 16462648 | n/a | MIT (+ `ThirdPartyNotices.txt`) | n/a | n/a | github.com/microsoft/onnxruntime release `v1.30.0` (commit `f2c39fe2f838cf35ce7da92824f5a5e3ee6e88a7`), `onnxruntime-win-x64-1.30.0.zip` sha256 `c6ba983baf5681af108599675d2a89c2d145512d02de28aed0bff177cd0ba949` | Microsoft's release build, Authenticode-signed by Microsoft Corporation (checked when pinned, 2026-10-16) | — |
| all-MiniLM-L6-v2 (search by meaning, L.02) | `model.onnx` (fp32) | `6fd5d72fe4589f189f8ebc006442dbb529bb7ce38f8082112682524616046452` | 90405214 | Apache-2.0 (sentence-transformers) | gmclip (own WordPiece tokenizer, mean pooling) | ~1B sentence pairs per the model card: Reddit comments 2015–18, S2ORC, WikiAnswers, PAQ, Stack Exchange, MS MARCO, GooAQ, Yahoo Answers, CodeSearchNet, SearchQA, ELI5, SNLI + MultiNLI, WikiHow, Natural Questions, TriviaQA, Flickr 30k, QQP, SPECTER, AltLex, Simple Wiki, sentence compression; base `nreimers/MiniLM-L6-H384-uncased` (Microsoft MiniLM, MIT); per-dataset terms to be listed for counsel | Yes under Apache-2.0 (dataset terms to confirm with counsel, Q-list) | huggingface.co/sentence-transformers/all-MiniLM-L6-v2 @ `1110a243fdf4706b3f48f1d95db1a4f5529b4d41` (`onnx/model.onnx`, sha256 = the repo's LFS oid) | upstream ONNX, unmodified | — |
| | `vocab.txt` | `07eced375cec144d27c900241f3e339478dec958f92fddbc551f295c992038a3` | 231508 | Apache-2.0 | 〃 | 〃 | 〃 | 〃 (git blob `fb140275c155a9c7c5a3b3e0e77a9e839594a938`) | — | — |
| Parakeet TDT 0.6B v3, CoreML (macOS arm64 default engine, decision 0060) | `Decoder.mlmodelc/analytics/coremldata.bin` | `4238c4e81ecd0dc94bd7dfbb60f7e2cc824107c1ffe0387b8607b72833dba350` | 243 | CC-BY-4.0 (NVIDIA) | FluidAudio @ `88d6d8166880dee1ac7c32c80f8e10cd782f8ca8`: Apache-2.0 (the `gmclip-asr-coreml` helper process, see below) | as the int8 row | as the int8 row | huggingface.co/nvidia/parakeet-tdt-0.6b-v3; CoreML conversion huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml @ `aed02740059203c4a87495924f685de3722ae9ce` (each file at `resolve/<rev>/<File>`) | FluidInference's (compiled `.mlmodelc`, int8 encoder); unmodified | — |
| | `Decoder.mlmodelc/coremldata.bin` | `18647af085d87bd8f3121c8a9b4d4564c1ede038dab63d295b4e745cf2d7fb99` | 554 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Decoder.mlmodelc/metadata.json` | `a39e93cd8371b8ded92635c7804fcd0590f0d1dd9415c6d19a0484be073077d9` | 3427 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Decoder.mlmodelc/model.mil` | `ef2a0a281695398a62fde86ac269c68f73d5b578d7ed3b31f2ba91a2d1ea1f35` | 13110 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Decoder.mlmodelc/weights/weight.bin` | `48adf0f0d47c406c8253d4f7fef967436a39da14f5a65e66d5a4b407be355d41` | 23604992 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Encoder.mlmodelc/analytics/coremldata.bin` | `42e638870d73f26b332918a3496ce36793fbb413a81cbd3d16ba01328637a105` | 243 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Encoder.mlmodelc/coremldata.bin` | `d48034a167a82e88fc3df64f60af963ab3983538271175b8319e7d5720a0fb86` | 485 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Encoder.mlmodelc/metadata.json` | `da24da9cca943fb29d7fa8e376d57fca7cb3aa08ca51b956b0b0e56813f087e9` | 2921 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Encoder.mlmodelc/model.mil` | `ed7b19156ca29fa7dfd6891deb9fda4b0e8893f68597c985d135736546a43808` | 959769 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Encoder.mlmodelc/weights/weight.bin` | `e2020f323703477a5b21d7c2d282c403e371afb5962e79877e3033e73ba6f421` | 445187200 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `JointDecisionv3.mlmodelc/analytics/coremldata.bin` | `26def4bf73dd56d29dee21c8ef97cb8969e62f6120ed1adc91e46828e2737b6c` | 243 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `JointDecisionv3.mlmodelc/coremldata.bin` | `f5fc08b741400f0088492c9e839418b1e18522f19cba28d361dd030c5f398342` | 521 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `JointDecisionv3.mlmodelc/metadata.json` | `d9307211b9a37e0f0ac260c7660b1571a3de25841035cfdf9b58fd40425f890f` | 3453 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `JointDecisionv3.mlmodelc/model.mil` | `be60732943389a047175111a83f8839f3eb39d4803adafa828a0871b2f39818d` | 11775 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `JointDecisionv3.mlmodelc/weights/weight.bin` | `4e0e63d840032f7f07ddb1d64446051166281e5491bf22da8a945c41f6eedb3e` | 12642764 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Preprocessor.mlmodelc/analytics/coremldata.bin` | `c9beeb989c8d66f8be11df59bc6df277ec76cee404f6865b46243835ef562f6d` | 243 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Preprocessor.mlmodelc/coremldata.bin` | `dbde3f2300842c1fd51ef3ff948a0bcffe65ffd2dca10707f2509f32c1d65b1d` | 486 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Preprocessor.mlmodelc/metadata.json` | `2a98699e22d279dd37fa1d238aeb1c6db1df0d6fad687775324157689d8f3acf` | 2841 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Preprocessor.mlmodelc/model.mil` | `4b8518a956450fec57f06c2a21bdffc26973f7f1fa6842fb38fe917f896b6b93` | 28181 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `Preprocessor.mlmodelc/weights/weight.bin` | `129b76e3aeafa8afa3ea76d995b964b145fe83700d579f6ff42c4c38fa0968ea` | 491072 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `config.json` | `44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a` | 2 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `parakeet_v3_vocab.json` | `7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735` | 151122 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |
| | `parakeet_vocab.json` | `7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735` | 151122 | CC-BY-4.0 | 〃 | 〃 | 〃 | 〃 | 〃 | — |

## The CoreML helper (decision 0060)

The CoreML rows above are loaded by a helper process, not by gmclip itself:

| Helper | Installed as | Source (URL + commit) | Licence | Built by | Pinned how |
|---|---|---|---|---|---|
| FluidAudio `fluidaudiocli` | `gmclip-asr-coreml` beside the gmclip executable (in the app bundle: `Contents/MacOS/`, under the bundle's signature) | github.com/FluidInference/FluidAudio @ `88d6d8166880dee1ac7c32c80f8e10cd782f8ca8` | Apache-2.0 | `tools/build_asr_helper.sh` (`swift build -c release` at that commit; links system frameworks only) | by commit, checked by the build script. The binary is built locally and is not reproducible, so it has no SHA-256 pin; gmclip never downloads it. A CI-built, signed helper is not done yet (decision 0060) |
| ↳ `NemoTextProcessing.xcframework` (inverse text normalisation, linked into the helper) | inside `gmclip-asr-coreml` | github.com/FluidInference/text-processing-rs release `v0.3.0`, a **prebuilt binary** SwiftPM downloads during the helper's build | Apache-2.0 (as GitHub reports the repository; not read by counsel) | FluidInference (not built by gmclip) | by FluidAudio's `Package.swift` at the pinned commit: checksum `76d0ee9a32b1ee2193231299180ca9bc4fc7e98794e771b3d55d66498352d85f` |

The 23 CoreML files were checked against the Hugging Face revision by size and SHA-256 on
2026-12-05. `tools/fetch_models.sh` and the app's download take a file from FluidAudio's
own folder (`~/Library/Application Support/FluidAudio/Models/parakeet-tdt-0.6b-v3/`) when
its size and hash are the pin, and from the pinned revision otherwise.

Pending rows: ORT for x86_64 macOS, Windows arm64 and Linux (built from source in CI
where no official binary exists, SPEC §9); Whisper (after M5); MediaPipe selfie, BlazeFace
(M2+).
