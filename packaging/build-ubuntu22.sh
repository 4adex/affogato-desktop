#!/usr/bin/env bash
# Release build for Ubuntu 22.04 (glibc 2.35) in a container. Output: dist/affogato-gpui
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
image=affogato-gpui-build:ubuntu22
docker image inspect "$image" >/dev/null 2>&1 ||
  docker build -t "$image" -f packaging/Dockerfile.ubuntu22 packaging
mkdir -p target-ubuntu22/cargo-home dist
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/src" -w /src \
  -e HOME=/tmp -e CARGO_HOME=/src/target-ubuntu22/cargo-home \
  -e CARGO_TARGET_DIR=/src/target-ubuntu22 \
  "$image" cargo build --release --locked
install -m 755 target-ubuntu22/release/affogato-gpui dist/affogato-gpui
