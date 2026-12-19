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
	printf -- '- `amd64/procprism`\n'
	printf -- '- `arm64/procprism`\n'
	printf -- '- `install.sh`\n'
	printf -- '- `uninstall.sh`\n'
	printf -- '- `README-QUICKSTART.md`\n'
	printf -- '- `LICENSE`\n\n'
	printf 'Quick Start summary:\n\n'
	printf -- '- Pure userspace binary; no kernel module or headers required\n'
	printf -- '- Includes binaries for `amd64` (`x86_64`) and `arm64` (`aarch64`)\n'
	printf -- '- Install or update: `sudo ./install.sh`\n'
	printf -- '- Run user tool: `procprism <PID>` or `procprism`\n'
	printf -- '- Uninstall: `sudo ./uninstall.sh`\n'
} > /tmp/release_notes.md

cat /tmp/release_notes.md
