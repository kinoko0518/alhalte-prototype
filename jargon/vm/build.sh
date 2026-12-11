#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BUILD_DIR="${SCRIPT_DIR}/build"
DIST_DIR="${SCRIPT_DIR}/dist"

if [ -z "${LUAU_SRC:-}" ]; then
  echo "Error: LUAU_SRC is not set. Run inside 'nix develop'." >&2
  exit 1
fi

# Nix Emscripten uses a read-only cache dir unless EM_CACHE is writable
if [ -z "${EM_CACHE:-}" ] || [ ! -w "${EM_CACHE:-/nonexistent}" ]; then
  export EM_CACHE="${BUILD_DIR}/.em_cache"
fi
mkdir -p "${BUILD_DIR}" "${DIST_DIR}" "${EM_CACHE}"

emcmake cmake -S "${SCRIPT_DIR}" -B "${BUILD_DIR}" -G Ninja \
  -DCMAKE_BUILD_TYPE=Release \
  -DLUAU_SRC="${LUAU_SRC}"

cmake --build "${BUILD_DIR}"

ls -lh "${DIST_DIR}/jargon.js" "${DIST_DIR}/jargon.wasm"
