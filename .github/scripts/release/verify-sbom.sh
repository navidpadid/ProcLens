#!/usr/bin/env bash
set -euo pipefail

sbom="${1:-${SBOM_PATH:-build/procprism-sbom.cdx.json}}"

if [[ ! -s "$sbom" ]]; then
	echo "SBOM is missing or empty: $sbom" >&2
	exit 1
fi

jq -e '
	.bomFormat == "CycloneDX"
	and (.specVersion | startswith("1."))
	and .metadata.component.name == "procprism"
	and (.metadata.component.version | test("^[0-9]+\\.[0-9]+\\.[0-9]+$"))
	and ((.components // []) | length > 0)
	and ((.metadata.properties // []) | any(.name == "procprism:source_sha"))
	and ((.metadata.properties // []) | any(.name == "procprism:release_tag"))
' "$sbom" >/dev/null

echo "SBOM validation passed: $sbom"