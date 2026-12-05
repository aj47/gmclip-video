#!/bin/sh
# Dev-only: fill the lab model cache (~/Library/Caches/gmclip) with the pinned files of
# spec/model-register.md, checking every SHA-256. Never used by the app (R-ML-3: release
# builds download from our CDN). Idempotent; a file with the wrong hash is deleted.
# On macOS arm64 the CoreML set (the default speech engine, decision 0060) comes before
# ONNX Runtime, whose upstream archive may be gone: that step alone is not fatal there.
set -eu
ROOT="${GMCLIP_CACHE:-$HOME/Library/Caches/gmclip}"
HF=https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce
SV=https://raw.githubusercontent.com/snakers4/silero-vad/v6.2.1

fetch() { # dir name url sha256 [local copy]
  f="$ROOT/$1/$2"
  mkdir -p "$(dirname "$f")"
  if [ -f "$f" ] && [ ! -L "$f" ] && [ "$(shasum -a 256 "$f" | cut -d' ' -f1)" = "$4" ]; then
    echo "ok      $1/$2"; return
  fi
  rm -f "$f"   # a wrong-hash file never stays behind, even if the fetch fails
  # a local copy is taken only when its hash is the pin (R-LOAD-2), else the pinned URL
  if [ -n "${5:-}" ] && [ -f "$5" ] && [ "$(shasum -a 256 "$5" | cut -d' ' -f1)" = "$4" ]; then
    cp "$5" "$f.partial"; how=copied
  else
    curl -fsSL -o "$f.partial" "$3"; how=fetched
  fi
  got=$(shasum -a 256 "$f.partial" | cut -d' ' -f1)
  if [ "$got" != "$4" ]; then rm -f "$f.partial"; echo "HASH MISMATCH $1/$2: $got" >&2; exit 1; fi
  mv "$f.partial" "$f"; echo "$how $1/$2"
}

P=models/parakeet-tdt-0.6b-v3-int8
fetch $P encoder-model.int8.onnx "$HF/encoder-model.int8.onnx" 6139d2fa7e1b086097b277c7149725edbab89cc7c7ae64b23c741be4055aff09
fetch $P decoder_joint-model.int8.onnx "$HF/decoder_joint-model.int8.onnx" eea7483ee3d1a30375daedc8ed83e3960c91b098812127a0d99d1c8977667a70
fetch $P vocab.txt "$HF/vocab.txt" d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d
fetch $P config.json "$HF/config.json" 666903c76b9798caf2c210afd4f6cd60b08a8dbf9800ec8d7a3bc0d2148ac466
A=models/parakeet-tdt-0.6b-v3-aligner
fetch $A nemo128.onnx "$HF/nemo128.onnx" a9fde1486ebfcc08f328d75ad4610c67835fea58c73ba57e3209a6f6cf019e9f
fetch $A decoder_joint-model.onnx "$HF/decoder_joint-model.onnx" e978ddf6688527182c10fde2eb4b83068421648985ef23f7a86be732be8706c1
fetch models/silero-vad-v6.2.1 silero_vad.onnx "$SV/src/silero_vad/data/silero_vad.onnx" 1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3
fetch models/silero-vad-v6.2.1 LICENSE "$SV/LICENSE" 2e63e9a38b6e8fc0c7bc37ce174caca1862870856c6daf5697cfb785e925520b

# all-MiniLM-L6-v2 (Apache-2.0): search by meaning (L.02).
ML=https://huggingface.co/sentence-transformers/all-MiniLM-L6-v2/resolve/1110a243fdf4706b3f48f1d95db1a4f5529b4d41
fetch models/all-minilm-l6-v2 model.onnx "$ML/onnx/model.onnx" 6fd5d72fe4589f189f8ebc006442dbb529bb7ce38f8082112682524616046452
fetch models/all-minilm-l6-v2 vocab.txt "$ML/vocab.txt" 07eced375cec144d27c900241f3e339478dec958f92fddbc551f295c992038a3

# Parakeet TDT 0.6B v3 for CoreML (decision 0060): the macOS arm64 default speech engine,
# run by the gmclip-asr-coreml helper (tools/build_asr_helper.sh). `sha256 size path`, as
# in spec/model-register.md. A file FluidAudio already downloaded is copied when its hash
# is the pin. The folder name is the one the helper looks for.
if [ "$(uname -s)-$(uname -m)" = "Darwin-arm64" ]; then
  C=models/coreml/parakeet-tdt-0.6b-v3
  CM=https://huggingface.co/FluidInference/parakeet-tdt-0.6b-v3-coreml/resolve/aed02740059203c4a87495924f685de3722ae9ce
  FA="$HOME/Library/Application Support/FluidAudio/Models/parakeet-tdt-0.6b-v3"
  COREML_PINS='4238c4e81ecd0dc94bd7dfbb60f7e2cc824107c1ffe0387b8607b72833dba350 243 Decoder.mlmodelc/analytics/coremldata.bin
18647af085d87bd8f3121c8a9b4d4564c1ede038dab63d295b4e745cf2d7fb99 554 Decoder.mlmodelc/coremldata.bin
a39e93cd8371b8ded92635c7804fcd0590f0d1dd9415c6d19a0484be073077d9 3427 Decoder.mlmodelc/metadata.json
ef2a0a281695398a62fde86ac269c68f73d5b578d7ed3b31f2ba91a2d1ea1f35 13110 Decoder.mlmodelc/model.mil
48adf0f0d47c406c8253d4f7fef967436a39da14f5a65e66d5a4b407be355d41 23604992 Decoder.mlmodelc/weights/weight.bin
42e638870d73f26b332918a3496ce36793fbb413a81cbd3d16ba01328637a105 243 Encoder.mlmodelc/analytics/coremldata.bin
d48034a167a82e88fc3df64f60af963ab3983538271175b8319e7d5720a0fb86 485 Encoder.mlmodelc/coremldata.bin
da24da9cca943fb29d7fa8e376d57fca7cb3aa08ca51b956b0b0e56813f087e9 2921 Encoder.mlmodelc/metadata.json
ed7b19156ca29fa7dfd6891deb9fda4b0e8893f68597c985d135736546a43808 959769 Encoder.mlmodelc/model.mil
e2020f323703477a5b21d7c2d282c403e371afb5962e79877e3033e73ba6f421 445187200 Encoder.mlmodelc/weights/weight.bin
26def4bf73dd56d29dee21c8ef97cb8969e62f6120ed1adc91e46828e2737b6c 243 JointDecisionv3.mlmodelc/analytics/coremldata.bin
f5fc08b741400f0088492c9e839418b1e18522f19cba28d361dd030c5f398342 521 JointDecisionv3.mlmodelc/coremldata.bin
d9307211b9a37e0f0ac260c7660b1571a3de25841035cfdf9b58fd40425f890f 3453 JointDecisionv3.mlmodelc/metadata.json
be60732943389a047175111a83f8839f3eb39d4803adafa828a0871b2f39818d 11775 JointDecisionv3.mlmodelc/model.mil
4e0e63d840032f7f07ddb1d64446051166281e5491bf22da8a945c41f6eedb3e 12642764 JointDecisionv3.mlmodelc/weights/weight.bin
c9beeb989c8d66f8be11df59bc6df277ec76cee404f6865b46243835ef562f6d 243 Preprocessor.mlmodelc/analytics/coremldata.bin
dbde3f2300842c1fd51ef3ff948a0bcffe65ffd2dca10707f2509f32c1d65b1d 486 Preprocessor.mlmodelc/coremldata.bin
2a98699e22d279dd37fa1d238aeb1c6db1df0d6fad687775324157689d8f3acf 2841 Preprocessor.mlmodelc/metadata.json
4b8518a956450fec57f06c2a21bdffc26973f7f1fa6842fb38fe917f896b6b93 28181 Preprocessor.mlmodelc/model.mil
129b76e3aeafa8afa3ea76d995b964b145fe83700d579f6ff42c4c38fa0968ea 491072 Preprocessor.mlmodelc/weights/weight.bin
44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a 2 config.json
7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735 151122 parakeet_v3_vocab.json
7ec60e05f1b24480736ec0eed40900f4626bce1fa9a60fd700ec7e2a59198735 151122 parakeet_vocab.json'
  printf '%s\n' "$COREML_PINS" | while read -r sha size path; do
    fetch $C "$path" "$CM/$path" "$sha" "$FA/$path"
    [ "$(wc -c < "$ROOT/$C/$path" | tr -d ' ')" = "$size" ] || { echo "SIZE MISMATCH $C/$path" >&2; exit 1; }
  done
  # the model directory may hold nothing but its pins (ModelCache::verify refuses it)
  extra=$( (cd "$ROOT/$C" && find . ! -type d | sed 's|^\./||') | grep -Fvx "$(printf '%s\n' "$COREML_PINS" | cut -d' ' -f3)" || true)
  [ -z "$extra" ] || { echo "unpinned files under $C (remove them):" >&2; echo "$extra" >&2; exit 1; }
fi

# ONNX Runtime 1.30.0 (macOS arm64): the dylib only, from Microsoft's release archive.
# The Mac's ONNX fallback engine, the VAD, the arbiter and search by meaning run on it; the
# CoreML engine above does not. github.com/microsoft/onnxruntime has answered 404 for the
# release since 2026-11-18 and no mirror carries this dylib, so on macOS an HTTP error
# here is reported and the script goes on.
D="$ROOT/models/onnxruntime-1.30.0"; LIB=libonnxruntime.1.30.0.dylib
LIBSHA=bcc9110f9d638a119de2db7afb3ba9a1da8085f0cb3401e1c48ae1caf450b6fa
if [ -f "$D/$LIB" ] && [ "$(shasum -a 256 "$D/$LIB" | cut -d' ' -f1)" = "$LIBSHA" ]; then
  echo "ok      models/onnxruntime-1.30.0/$LIB"
else
  [ "$(uname -s)-$(uname -m)" = "Darwin-arm64" ] || { echo "no ORT pinned for $(uname -s)-$(uname -m)" >&2; exit 1; }
  tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
  # the HTTP status, not curl's exit code: under -f, curl 8.7 (macOS 26) exits 56 on this
  # 404, not 22
  rc=0
  code=$(curl -fsSL -o "$tmp/ort.tgz" -w '%{http_code}' https://github.com/microsoft/onnxruntime/releases/download/v1.30.0/onnxruntime-osx-arm64-1.30.0.tgz 2>/dev/null) || rc=$?
  if [ "$rc" -ne 0 ] && [ "${code:-000}" -ge 400 ]; then
    echo "UNAVAILABLE models/onnxruntime-1.30.0/$LIB: the release archive answered HTTP $code."
    echo "            The ONNX fallback engine, the VAD, the word-edge arbiter and search by meaning are unavailable; CoreML transcription is not affected."
  elif [ "$rc" -ne 0 ]; then
    echo "ONNX Runtime download failed (curl exit $rc)" >&2; exit 1
  else
    [ "$(shasum -a 256 "$tmp/ort.tgz" | cut -d' ' -f1)" = 6ebb5062a934537c352937821f9fe9718e7de1a2db1122a93dd363ffd53a7012 ] || { echo "ORT archive hash mismatch" >&2; exit 1; }
    tar -xzf "$tmp/ort.tgz" -C "$tmp" "./onnxruntime-osx-arm64-1.30.0/lib/$LIB" ./onnxruntime-osx-arm64-1.30.0/LICENSE ./onnxruntime-osx-arm64-1.30.0/ThirdPartyNotices.txt
    mkdir -p "$D"
    [ "$(shasum -a 256 "$tmp/onnxruntime-osx-arm64-1.30.0/lib/$LIB" | cut -d' ' -f1)" = "$LIBSHA" ] || { echo "ORT dylib hash mismatch" >&2; exit 1; }
    mv "$tmp/onnxruntime-osx-arm64-1.30.0/lib/$LIB" "$D/$LIB"
    mv "$tmp/onnxruntime-osx-arm64-1.30.0/LICENSE" "$tmp/onnxruntime-osx-arm64-1.30.0/ThirdPartyNotices.txt" "$D/"
    echo "fetched models/onnxruntime-1.30.0/$LIB"
  fi
fi
du -sh "$ROOT"
