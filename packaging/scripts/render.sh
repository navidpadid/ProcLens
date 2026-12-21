#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 4 ]]; then
  echo "usage: render.sh VERSION SOURCE_URL SHA256 OUTPUT_DIR" >&2
  exit 2
fi

version="$1"
source_url="$2"
sha256="$3"
output_dir="$4"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

if [[ ! "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "invalid package version: $version" >&2
  exit 1
fi
if [[ ! "$sha256" =~ ^[0-9a-f]{64}$ ]]; then
  echo "invalid source SHA-256: $sha256" >&2
  exit 1
fi

mkdir -p "$output_dir/homebrew" "$output_dir/aur"
render() {
  local source="$1"
  local destination="$2"
  sed \
    -e "s|@VERSION@|$version|g" \
    -e "s|@SOURCE_URL@|$source_url|g" \
    -e "s|@SHA256@|$sha256|g" \
    "$source" > "$destination"
}

render "$root/packaging/homebrew/procprism.rb.in" "$output_dir/homebrew/procprism.rb"
render "$root/packaging/aur/PKGBUILD.in" "$output_dir/aur/PKGBUILD"
render "$root/packaging/aur/.SRCINFO.in" "$output_dir/aur/.SRCINFO"

echo "Rendered Homebrew and AUR packaging for $version in $output_dir"