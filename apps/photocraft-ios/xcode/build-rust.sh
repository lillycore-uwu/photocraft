#!/usr/bin/env bash
# Xcode "Build Rust" phase: builds this crate as a static library for the SDK Xcode builds for
# and puts it where the target links it from (xcode/lib/<platform>/<configuration>/).
#
# PHOTOCRAFT_PREBUILT=1 skips cargo and links xcode/prebuilt/<rust target>/<profile>/ instead
# (CI builds the library in an earlier job).
set -euo pipefail

case "${PLATFORM_NAME:?}" in
  iphoneos) target=aarch64-apple-ios ;;
  iphonesimulator) target=aarch64-apple-ios-sim ;;
  *) echo "error: unsupported platform ${PLATFORM_NAME}" >&2; exit 1 ;;
esac
case "${CONFIGURATION:?}" in
  Release) profile=release; flag=--release ;;
  *) profile=debug; flag= ;;
esac

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
out="${here}/lib/${PLATFORM_NAME}/${CONFIGURATION}"
mkdir -p "${out}"

if [[ "${PHOTOCRAFT_PREBUILT:-}" == 1 ]]; then
  lib="${here}/prebuilt/${target}/${profile}/libphotocraft_ios.a"
else
  # Xcode runs build phases with a minimal PATH; cargo is usually in ~/.cargo/bin.
  export PATH="${HOME}/.cargo/bin:${PATH}"
  # Xcode's own variables would steer the C build scripts (cc-rs) to the wrong SDK or arch.
  unset SDKROOT ARCHS
  workspace="$(cd "${here}/../../.." && pwd)"
  (cd "${workspace}" && cargo build -p photocraft-ios --target "${target}" ${flag})
  lib="${CARGO_TARGET_DIR:-${workspace}/target}/${target}/${profile}/libphotocraft_ios.a"
fi

if [[ ! -f "${lib}" ]]; then
  echo "error: ${lib} was not built" >&2
  exit 1
fi
cp -f "${lib}" "${out}/libphotocraft_ios.a"
