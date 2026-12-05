#!/bin/sh
# Dev-only: build the CoreML speech helper (decision 0060) and install it beside gmclip's
# executables as `gmclip-asr-coreml`. The helper is FluidAudio's `fluidaudiocli`
# (Apache-2.0) at the commit pinned in crates/gmclip-ml/src/coreml.rs; gmclip starts it
# by absolute path and never downloads it.
#
#   tools/build_asr_helper.sh                 clone at the pinned commit, `swift build -c release`
#   tools/build_asr_helper.sh --from <file>   install an existing build of that commit instead
#
# The clone lives outside the repo: ${GMCLIP_ASR_HELPER_SRC:-~/Library/Caches/gmclip-build/FluidAudio}.
# Installed into app/src-tauri/target/debug (created if absent) and, where they exist,
# app/src-tauri/target/release and the root workspace's target/debug and target/release.
# app/scripts/dev-app-mac.sh and bundle-mac.sh copy it into the bundle's Contents/MacOS.
set -eu
REPO=https://github.com/FluidInference/FluidAudio
COMMIT=88d6d8166880dee1ac7c32c80f8e10cd782f8ca8
NAME=gmclip-asr-coreml
HERE=$(cd "$(dirname "$0")/.." && pwd)

[ "$(uname -s)-$(uname -m)" = "Darwin-arm64" ] || { echo "the CoreML helper is for macOS on Apple Silicon ($(uname -s)-$(uname -m) uses the ONNX engine)" >&2; exit 1; }
grep -q "FLUIDAUDIO_COMMIT: &str = \"$COMMIT\"" "$HERE/crates/gmclip-ml/src/coreml.rs" || { echo "this script's commit is not the one pinned in crates/gmclip-ml/src/coreml.rs" >&2; exit 1; }

FROM=
case "${1:-}" in
  "") ;;
  --from) [ $# -eq 2 ] || { echo "usage: $0 [--from <existing fluidaudiocli binary>]" >&2; exit 2; }; FROM=$2 ;;
  *) echo "usage: $0 [--from <existing fluidaudiocli binary>]" >&2; exit 2 ;;
esac

if [ -n "$FROM" ]; then
  [ -f "$FROM" ] && [ -x "$FROM" ] || { echo "not an executable file: $FROM" >&2; exit 1; }
  BIN=$FROM
  echo "installing an existing build (its commit is the caller's word: $COMMIT is expected)"
else
  SRC=${GMCLIP_ASR_HELPER_SRC:-$HOME/Library/Caches/gmclip-build/FluidAudio}
  if [ ! -d "$SRC/.git" ]; then
    mkdir -p "$(dirname "$SRC")"
    git clone --quiet --no-checkout "$REPO" "$SRC"
  fi
  git -C "$SRC" cat-file -e "$COMMIT^{commit}" 2>/dev/null || git -C "$SRC" fetch --quiet origin
  git -C "$SRC" checkout --quiet --detach "$COMMIT"
  [ "$(git -C "$SRC" rev-parse HEAD)" = "$COMMIT" ] || { echo "the checkout is not $COMMIT" >&2; exit 1; }
  [ -z "$(git -C "$SRC" status --porcelain --untracked-files=no)" ] || { echo "the checkout at $SRC has local changes" >&2; exit 1; }
  echo "building fluidaudiocli @ $COMMIT (release; a few minutes the first time)"
  (cd "$SRC" && swift build -c release --product fluidaudiocli)
  BIN="$(cd "$SRC" && swift build -c release --show-bin-path)/fluidaudiocli"
  [ -x "$BIN" ] || { echo "the build left no $BIN" >&2; exit 1; }
fi

SHA=$(shasum -a 256 "$BIN" | cut -d' ' -f1)
echo "sha256  $SHA  $BIN"
# only system libraries: nothing to carry beside it
if otool -L "$BIN" | tail -n +2 | grep -v -e '/usr/lib/' -e '/System/Library/' >/dev/null; then
  echo "the helper links a library outside the system:" >&2
  otool -L "$BIN" | tail -n +2 | grep -v -e '/usr/lib/' -e '/System/Library/' >&2
  exit 1
fi

install_into() { # dir
  mkdir -p "$1"
  # a fresh file, never written through a link left at that name
  rm -f "$1/$NAME"
  cp "$BIN" "$1/$NAME"
  chmod 755 "$1/$NAME"
  [ "$(shasum -a 256 "$1/$NAME" | cut -d' ' -f1)" = "$SHA" ] || { echo "copy to $1 failed" >&2; exit 1; }
  echo "installed $1/$NAME"
}
install_into "$HERE/app/src-tauri/target/debug"
for d in "$HERE/app/src-tauri/target/release" "$HERE/target/debug" "$HERE/target/release"; do
  [ -d "$d" ] && install_into "$d"
done
exit 0
