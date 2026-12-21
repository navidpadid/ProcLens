#!/usr/bin/env bash
set -euo pipefail

version="${VERSION:-}"
bump_type="${BUMP_TYPE:-}"
event_name="${EVENT_NAME:-}"

if [[ -z "$version" || -z "$bump_type" || -z "$event_name" ]]; then
	echo "VERSION, BUMP_TYPE, and EVENT_NAME are required"
	exit 1
fi

{
	if [[ "$event_name" == "pull_request" ]]; then
		pr_title="$(jq -r '.pull_request.title // ""' "$GITHUB_EVENT_PATH")"
		pr_body="$(jq -r '.pull_request.body // ""' "$GITHUB_EVENT_PATH")"
		printf '## Changelog\n\n'
		printf '### %s\n\n' "$pr_title"
		printf '%s\n\n' "$pr_body"
		printf '\n---\n'
	else
		printf '## Changelog\n\n'
		printf -- '- Manual release triggered via workflow dispatch.\n\n'
	fi
	printf '**Version**: %s | **Type**: %s\n\n' "$version" "$bump_type"
	printf '## Binary package includes\n\n'
	printf -- '- `amd64/procprism` (x86_64 glibc)\n'
	printf -- '- `arm64/procprism` (aarch64 glibc)\n'
	printf -- '- `amd64-musl/procprism` (x86_64 static musl)\n'
	printf -- '- `install.sh`, `uninstall.sh`, and `README-QUICKSTART.md`\n'
	printf -- '- `man/procprism.1` and shell completions\n'
	printf -- '- CycloneDX SBOM, JSON Schema, and public contract\n'
	printf -- '- Inner `SHA256SUMS`, outer `.sha256`, and signed attestations\n'
	printf -- '- Native amd64/arm64 Debian and RPM packages with package attestations\n'
	printf -- '- Source archive, rendered Homebrew formula, and Arch `PKGBUILD`/`.SRCINFO`\n\n'
	printf 'Quick Start summary:\n\n'
	printf -- '- Pure userspace binary; no kernel module, headers, or Rust toolchain required\n'
	printf -- '- Install or update: `sudo ./install.sh` (Alpine: run as root)\n'
	printf -- '- Verify: `sha256sum -c procprism-v%s-linux.tar.gz.sha256`\n' "$version"
	printf -- '- Verify provenance with `gh attestation verify` using the release bundle\n'
	printf -- '- Run user tool: `procprism <PID>` or `procprism`\n'
	printf -- '- Uninstall: `sudo ./uninstall.sh`\n'
} > /tmp/release_notes.md

cat /tmp/release_notes.md
