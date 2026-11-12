#!/bin/sh
# One-command build for OpOS (Git Bash, Linux, macOS).
# With no arguments: build build/opos.iso and run every automated test.
# Any arguments are passed on to `cargo xtask` (see `./build.sh help`).
set -e
cd "$(dirname "$0")"
command -v cargo >/dev/null 2>&1 || {
    echo "Rust (cargo) was not found. Install it from https://rustup.rs and re-run." >&2
    exit 1
}
[ $# -eq 0 ] && set -- all
exec cargo xtask "$@"
