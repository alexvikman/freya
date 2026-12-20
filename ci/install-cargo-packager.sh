#!/bin/sh
# Installs cargo-packager from a SHA-256-verified crates.io archive using its locked Cargo.lock.
# Works on macOS, Linux, and Windows (Git Bash). Skips work if the pinned version is already on PATH.
set -eu

version=0.11.8
sum=9aa0f5056c4191007702931dce47054c98fe78cbbebbaff8c7c39d5ebeed123d

if command -v cargo-packager >/dev/null 2>&1; then
    if cargo-packager --version 2>/dev/null | grep -Fq "$version"; then
        exit 0
    fi
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

archive="$tmp/cargo-packager-${version}.crate"
curl -fsSL -o "$archive" \
    "https://static.crates.io/crates/cargo-packager/cargo-packager-${version}.crate"

if command -v sha256sum >/dev/null 2>&1; then
    printf '%s  %s\n' "$sum" "$archive" | sha256sum -c - >/dev/null
elif command -v shasum >/dev/null 2>&1; then
    printf '%s  %s\n' "$sum" "$archive" | shasum -a 256 -c - >/dev/null
else
    echo "install-cargo-packager: neither sha256sum nor shasum found" >&2
    exit 1
fi

tar -xzf "$archive" -C "$tmp"
cargo install --locked --path "$tmp/cargo-packager-${version}"
