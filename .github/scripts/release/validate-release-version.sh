#!/usr/bin/env bash
set -euo pipefail

release_version="${RELEASE_VERSION:-}"
if [[ ! "$release_version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
	echo "Invalid release version: $release_version" >&2
	exit 1
fi

cargo_version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)"
if [[ -z "$cargo_version" ]]; then
	echo "Unable to read the Cargo package version" >&2
	exit 1
fi

if [[ "$cargo_version" != "$release_version" ]]; then
	echo "Release version $release_version does not match Cargo.toml version $cargo_version" >&2
	echo "Set Cargo.toml to $release_version in the release source commit before merging." >&2
	exit 1
fi

echo "Release version matches Cargo.toml: $release_version"
