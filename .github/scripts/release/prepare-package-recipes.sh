#!/usr/bin/env bash
set -euo pipefail

: "${RELEASE_TAG:?RELEASE_TAG is required}"
: "${RELEASE_VERSION:?RELEASE_VERSION is required}"
: "${SOURCE_SHA:?SOURCE_SHA is required}"

output_dir="${1:-dist}"
source_archive="${output_dir}/procprism-${RELEASE_TAG}-source.tar.gz"
recipe_dir="${output_dir}/package-recipes"

if [[ -e "$source_archive" || -e "$recipe_dir" ]]; then
	echo "Refusing to overwrite existing source/recipe output in $output_dir" >&2
	exit 1
fi

mkdir -p "$output_dir"
git archive --format=tar.gz \
	--prefix="ProcLens-${RELEASE_VERSION}/" \
	--output="$source_archive" "$SOURCE_SHA"
source_sha256="$(sha256sum "$source_archive" | awk '{print $1}')"
source_url="https://github.com/${GITHUB_REPOSITORY:-navidpadid/ProcLens}/releases/download/${RELEASE_TAG}/procprism-${RELEASE_TAG}-source.tar.gz"

bash packaging/scripts/render.sh "$RELEASE_VERSION" "$source_url" \
	"$source_sha256" "$recipe_dir"
cp "$recipe_dir/aur/.SRCINFO" "$recipe_dir/aur/procprism.SRCINFO"

for artifact in \
	"$source_archive" \
	"$recipe_dir/homebrew/procprism.rb" \
	"$recipe_dir/aur/PKGBUILD" \
	"$recipe_dir/aur/procprism.SRCINFO"; do
	if [[ ! -s "$artifact" ]]; then
		echo "Missing generated release artifact: $artifact" >&2
		exit 1
	fi
done

if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
	echo "source_archive=$source_archive" >> "$GITHUB_OUTPUT"
fi

echo "Created $source_archive and package recipes in $recipe_dir"