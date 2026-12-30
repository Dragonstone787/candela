#!/bin/sh
# Builds hub.wasm. Once before: rustup target add wasm32-unknown-unknown
set -e
cd "$(dirname "$0")"
RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=." cargo build --release --target wasm32-unknown-unknown --target-dir "${TARGET:-target}"
cp "${TARGET:-target}/wasm32-unknown-unknown/release/example_hub.wasm" hub.wasm
ls -l hub.wasm
