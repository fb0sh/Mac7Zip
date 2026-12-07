#!/usr/bin/env bash
# Build mac7zip-ffi as a macOS static library (universal arm64+x86_64 when both
# Rust targets are installed, or arm64-only otherwise) and generate Swift UniFFI
# bindings.
#
# Outputs:
#   Vendor/rust-core/lib/libmac7zip_ffi.a
#   Vendor/rust-core/include/mac7zip_ffiFFI.h
#   Vendor/rust-core/include/module.modulemap
#   Sources/ArchiveBridge/Generated/mac7zip_ffi.swift
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_LIB_DIR="$ROOT/Vendor/rust-core/lib"
OUT_INC_DIR="$ROOT/Vendor/rust-core/include"
OUT_SWIFT_DIR="$ROOT/Sources/ArchiveBridge/Generated"
WORK_GEN="$ROOT/Vendor/rust-core/generated"

PROFILE="${RUST_PROFILE:-release}"
ARCH_MODE="${RUST_ARCHS:-auto}" # auto | arm64 | universal

CARGO_PROFILE_FLAG="--release"
TARGET_SUBDIR="release"
if [ "$PROFILE" = "debug" ]; then
  CARGO_PROFILE_FLAG=""
  TARGET_SUBDIR="debug"
fi

INSTALLED_TARGETS="$(rustup target list --installed 2>/dev/null || true)"
has_target() {
  echo "$INSTALLED_TARGETS" | grep -qx "$1"
}

TARGETS=()
case "$ARCH_MODE" in
  universal)
    TARGETS=("aarch64-apple-darwin" "x86_64-apple-darwin")
    ;;
  arm64)
    TARGETS=("aarch64-apple-darwin")
    ;;
  auto)
    if has_target "aarch64-apple-darwin" && has_target "x86_64-apple-darwin"; then
      TARGETS=("aarch64-apple-darwin" "x86_64-apple-darwin")
    elif has_target "aarch64-apple-darwin"; then
      TARGETS=("aarch64-apple-darwin")
    elif has_target "x86_64-apple-darwin"; then
      TARGETS=("x86_64-apple-darwin")
    else
      echo "No macOS Rust target installed. Run: rustup target add aarch64-apple-darwin" >&2
      exit 1
    fi
    ;;
  *)
    echo "Unsupported RUST_ARCHS=$ARCH_MODE (expected auto|arm64|universal)" >&2
    exit 1
    ;;
esac

mkdir -p "$OUT_LIB_DIR" "$OUT_INC_DIR" "$OUT_SWIFT_DIR" "$WORK_GEN"

LIBS=()
for target in "${TARGETS[@]}"; do
  echo "Building mac7zip-ffi ($PROFILE, $target)..."
  # shellcheck disable=SC2086
  cargo build --manifest-path "$ROOT/Cargo.toml" \
    --package mac7zip-ffi \
    --lib \
    $CARGO_PROFILE_FLAG \
    --target "$target"
  LIBS+=("$ROOT/target/$target/$TARGET_SUBDIR/libmac7zip_ffi.a")
done

if [ "${#LIBS[@]}" -gt 1 ]; then
  echo "Creating universal static library..."
  lipo -create "${LIBS[@]}" -output "$OUT_LIB_DIR/libmac7zip_ffi.a"
else
  cp "${LIBS[0]}" "$OUT_LIB_DIR/libmac7zip_ffi.a"
fi

echo "Generating Swift UniFFI bindings..."
rm -rf "$WORK_GEN"
mkdir -p "$WORK_GEN"
cargo run --manifest-path "$ROOT/Cargo.toml" \
  --package mac7zip-ffi \
  --features bindgen \
  --bin uniffi-bindgen -- \
  generate \
  --library "${LIBS[0]}" \
  --language swift \
  --out-dir "$WORK_GEN"

cp "$WORK_GEN/mac7zip_ffiFFI.h" "$OUT_INC_DIR/mac7zip_ffiFFI.h"
cp "$WORK_GEN/mac7zip_ffiFFI.modulemap" "$OUT_INC_DIR/module.modulemap"
cp "$WORK_GEN/mac7zip_ffi.swift" "$OUT_SWIFT_DIR/mac7zip_ffi.swift"

ls -lh "$OUT_LIB_DIR/libmac7zip_ffi.a"
lipo -info "$OUT_LIB_DIR/libmac7zip_ffi.a" 2>/dev/null || true
