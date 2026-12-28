#!/usr/bin/env bash
# Build from Apple Silicon with LLVM-MinGW isolated under the ignored target dir.
set -euo pipefail
cd "$(dirname "$0")/.."
triple=x86_64-pc-windows-gnullvm
tools="$PWD/target/tools"
toolchain=llvm-mingw-20261215-ucrt-macos-universal
digest=b4351e7d29b9b0a706802a29e9006b0c617e06608d8d781d521d463c783bf46c
export PATH="$tools/$toolchain/bin:$PATH"
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER=x86_64-w64-mingw32-clang
# The Legion Go is Zen 4. AVX2 helps to draw every picture in time.
# Keep the account name and absolute Cargo paths out of portable executables.
# Apply only to the Windows target, not the build script or the host tests.
export CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS="-C target-cpu=x86-64-v3 -C link-arg=-Wl,--no-insert-timestamp --remap-path-prefix=$HOME=build --remap-path-prefix=$HOME/.cargo/registry/src=crates --remap-path-prefix=$PWD=."
export CARGO_TARGET_DIR="$PWD/target"
# A build dir shared by several worktrees of this repo mixes their libraries.
export CARGO_BUILD_BUILD_DIR="${CARGO_BUILD_BUILD_DIR:-$PWD/target}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
if [[ "${1:-}" = --prepare ]]; then
    rustup target add "$triple"
    mkdir -p "$tools"
    if [[ ! -x "$tools/$toolchain/bin/x86_64-w64-mingw32-clang" ]]; then
        url="https://github.com/mstorsjo/llvm-mingw/releases/download/20261215/$toolchain.tar.xz"
        curl --fail --location --retry 2 -o "$tools/llvm-mingw.tar.xz" "$url"
        echo "$digest  $tools/llvm-mingw.tar.xz" | shasum -a 256 -c -
        tar -xf "$tools/llvm-mingw.tar.xz" -C "$tools"
    fi
    cargo fetch --locked
fi
command -v x86_64-w64-mingw32-windres >/dev/null || { echo "Run scripts/windows.sh --prepare first." >&2; exit 1; }
cargo fmt --all --check
if command -v node >/dev/null; then
    node --test tests/neo.mjs
fi
cargo test --offline --locked --all-targets
cargo clippy --offline --locked --all-targets -- -D warnings
cargo clippy --offline --locked --all-targets --target "$triple" -- -D warnings
cargo test --offline --locked --all-targets --target "$triple" --no-run
cargo build --offline --locked --target "$triple" --release
if command -v mise >/dev/null; then
    mise exec python@3.12 -- python3 -B tests/pair_neo.py
    mise exec python@3.12 -- python3 scripts/package.py "target/$triple/release/legion-panel.exe"
else
    python3 -B tests/pair_neo.py
    python3 scripts/package.py "target/$triple/release/legion-panel.exe"
fi
