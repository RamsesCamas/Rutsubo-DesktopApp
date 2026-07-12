#!/usr/bin/env bash
# Compila el daemon del repo hermano (../Rutsubo) en release y lo copia como
# sidecar con el sufijo de target-triple que Tauri exige para externalBin.
# Registra el commit del core usado (CORE_REV) para reproducibilidad.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
core="$here/../Rutsubo"
if [ ! -d "$core" ]; then
  echo "build-sidecar: no existe $core (clona el core como repo hermano)" >&2
  exit 1
fi

triple="$(rustc -vV | sed -n 's/host: //p')"
ext=""
case "$triple" in *windows*) ext=".exe" ;; esac

echo "build-sidecar: compilando rutsubo-daemon (release) para $triple…"
cargo build --release -p rutsubo-daemon --manifest-path "$core/Cargo.toml"

mkdir -p "$here/src-tauri/binaries"
cp "$core/target/release/rutsubo-daemon$ext" \
   "$here/src-tauri/binaries/daemon-$triple$ext"
git -C "$core" rev-parse HEAD > "$here/src-tauri/binaries/CORE_REV"

echo "build-sidecar: daemon-$triple$ext listo (core $(cat "$here/src-tauri/binaries/CORE_REV"))"
