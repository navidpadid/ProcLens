#!/usr/bin/env bash
set -euo pipefail

tag="${TAG:-}"

if [[ -z "$tag" ]]; then
	echo "TAG is required" >&2
	exit 1
fi

if git rev-parse --verify --quiet "refs/tags/$tag" >/dev/null; then
	echo "Tag $tag already exists locally" >&2
	exit 1
fi

remote_tag="$(git ls-remote --tags origin "refs/tags/$tag")"
if [[ -n "$remote_tag" ]]; then
	echo "Tag $tag already exists on origin" >&2
	exit 1
fi

git tag -a "$tag" -m "Release $tag"
git push origin "refs/tags/$tag"
