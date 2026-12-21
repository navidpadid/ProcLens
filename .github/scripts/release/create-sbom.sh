#!/usr/bin/env bash
set -euo pipefail

release_tag="${RELEASE_TAG:-}"
release_version="${RELEASE_VERSION:-}"
source_sha="${SOURCE_SHA:-}"
sbom="${SBOM_PATH:-build/procprism-sbom.cdx.json}"

if [[ -z "$release_tag" || -z "$release_version" || -z "$source_sha" ]]; then
	echo "RELEASE_TAG, RELEASE_VERSION, and SOURCE_SHA are required" >&2
	exit 1
fi
if [[ ! "$source_sha" =~ ^[0-9a-f]{40}$ ]]; then
	echo "Invalid source SHA: $source_sha" >&2
	exit 1
fi

if [[ "${SBOM_SKIP_GENERATE:-0}" != "1" ]]; then
	make sbom
fi
if [[ ! -s "$sbom" ]]; then
	echo "SBOM was not generated: $sbom" >&2
	exit 1
fi

tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT HUP INT TERM
jq \
	--arg version "$release_version" \
	--arg tag "$release_tag" \
	--arg sha "$source_sha" \
	'.metadata = (.metadata // {})
	| .metadata.component = (.metadata.component // {})
	| .metadata.component.name = "procprism"
	| .metadata.component.version = $version
	| .metadata.properties = ((.metadata.properties // []) + [
		{name: "procprism:release_tag", value: $tag},
		{name: "procprism:source_sha", value: $sha}
	])' \
	"$sbom" > "$tmp"
mv -f "$tmp" "$sbom"
trap - EXIT HUP INT TERM

echo "SBOM metadata recorded for $release_tag at $source_sha"