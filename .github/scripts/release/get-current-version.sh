#!/usr/bin/env bash
set -euo pipefail

if [[ -z "${GITHUB_OUTPUT:-}" ]]; then
	echo "GITHUB_OUTPUT is required"
	exit 1
fi

latest_tag=""
while IFS= read -r tag; do
	[[ -n "$tag" ]] || continue
	if git show "$tag:Cargo.toml" 2>/dev/null | grep -q '^name = "procprism"$'; then
		latest_tag="$tag"
		break
	fi
done < <(git tag --sort=-version:refname 2>/dev/null || true)

if [[ -z "$latest_tag" ]]; then
	latest_tag="v0.0.0"
fi
version="${latest_tag#v}"

echo "tag=$latest_tag" >> "$GITHUB_OUTPUT"
echo "version=$version" >> "$GITHUB_OUTPUT"
echo "Current ProcPrism version: $version"
