#!/usr/bin/env bash
set -euo pipefail

release_tag="${RELEASE_TAG:-}"
release_version="${RELEASE_VERSION:-}"

if [[ -z "${GITHUB_OUTPUT:-}" ]]; then
	echo "GITHUB_OUTPUT is required"
	exit 1
fi

if [[ -z "$release_tag" || -z "$release_version" ]]; then
	echo "RELEASE_TAG and RELEASE_VERSION are required"
	exit 1
fi

pkg_name="procprism-${release_tag}-linux"
pkg_dir="dist/${pkg_name}"
archive_path="dist/${pkg_name}.tar.gz"
checksum_path="${archive_path}.sha256"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"

if [[ -e "$pkg_dir" || -e "$archive_path" || -e "$checksum_path" ]]; then
	echo "Refusing to overwrite existing package output: $pkg_name" >&2
	exit 1
fi

mkdir -p "$pkg_dir/amd64" "$pkg_dir/arm64" "$pkg_dir/amd64-musl" \
	"$pkg_dir/completions" "$pkg_dir/man" "$pkg_dir/schemas" \
	"$pkg_dir/docs" "$pkg_dir/sbom"

for arch in amd64 arm64 amd64-musl; do
	source_bin="dist/artifacts/binaries-${arch}/procprism"
	if [[ ! -f "$source_bin" || ! -x "$source_bin" ]]; then
		echo "Missing executable release binary: $source_bin" >&2
		exit 1
	fi
	install -m 0755 "$source_bin" "$pkg_dir/$arch/procprism"
done

for asset in procprism.bash _procprism procprism.fish procprism.elv _procprism.ps1; do
	if [[ ! -s "dist/artifacts/assets/$asset" ]]; then
		echo "Missing generated completion: $asset" >&2
		exit 1
	fi
	cp "dist/artifacts/assets/$asset" "$pkg_dir/completions/"
done
if [[ ! -s dist/artifacts/assets/man/procprism.1 ]]; then
	echo "Missing generated man page" >&2
	exit 1
fi
cp dist/artifacts/assets/man/procprism.1 "$pkg_dir/man/procprism.1"

sbom="dist/artifacts/sbom/procprism-sbom.cdx.json"
if [[ ! -s "$sbom" ]]; then
	echo "Missing SBOM: $sbom" >&2
	exit 1
fi
cp "$sbom" "$pkg_dir/sbom/procprism.cdx.json"
"$root/.github/scripts/release/verify-sbom.sh" "$pkg_dir/sbom/procprism.cdx.json"

cp LICENSE "$pkg_dir/LICENSE"
cp schemas/procprism-v1.schema.json "$pkg_dir/schemas/"
cp docs/CONTRACTS.md "$pkg_dir/docs/"

cat > "$pkg_dir/install.sh" << 'SCRIPT'
#!/bin/sh
set -eu

usage() {
	cat << 'USAGE'
Usage: sudo ./install.sh [--arch amd64|arm64|amd64-musl] [--prefix DIR]

Installs ProcPrism to /usr/local/bin/procprism, its man page, and shell
completions. No kernel module, kernel headers, or Rust toolchain is required.

Options:
  --arch ARCH    Override native architecture detection
  --prefix DIR   Install under DIR instead of /usr/local
USAGE
}

arch=""
prefix="/usr/local"
while [ "$#" -gt 0 ]; do
	case "$1" in
		--arch)
			if [ "$#" -lt 2 ] || [ -z "${2:-}" ]; then
				echo "Error: --arch requires a value (amd64, arm64, or amd64-musl)" >&2
				exit 1
			fi
			arch="$2"
			shift 2
			;;
		--prefix)
			if [ "$#" -lt 2 ] || [ -z "${2:-}" ]; then
				echo "Error: --prefix requires a directory" >&2
				exit 1
			fi
			prefix="$2"
			shift 2
			;;
		-h|--help)
			usage
			exit 0
			;;
		*)
			echo "Unknown option: $1" >&2
			usage
			exit 1
			;;
	esac
done

if [ -z "$arch" ]; then
	case "$(uname -m)" in
		x86_64)
			if [ -f /etc/alpine-release ] || ldd --version 2>&1 | grep -qi musl; then
				arch="amd64-musl"
			else
				arch="amd64"
			fi
			;;
		aarch64|arm64)
			if [ -f /etc/alpine-release ] || ldd --version 2>&1 | grep -qi musl; then
				echo "An ARM64 musl artifact is not provided; build from source on this host" >&2
				exit 1
			fi
			arch="arm64"
			;;
		*) echo "Unsupported architecture: $(uname -m)"; exit 1 ;;
	esac
fi

case "$arch" in
	amd64|arm64|amd64-musl) ;;
	*) echo "Invalid --arch value: $arch" >&2; exit 1 ;;
esac

script_dir="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
src_bin="$script_dir/$arch/procprism"
if [ ! -f "$src_bin" ]; then
	echo "Missing release binary for arch '$arch'" >&2
	exit 1
fi

if [ "$(id -u)" -ne 0 ]; then
	echo "Please run as root: sudo ./install.sh"
	exit 1
fi

bin_dir="$prefix/bin"
share_dir="$prefix/share"
mkdir -p "$bin_dir" "$share_dir/man/man1" \
	"$share_dir/bash-completion/completions" \
	"$share_dir/zsh/site-functions" \
	"$share_dir/fish/vendor_completions.d" \
	"$share_dir/procprism/schemas" \
	"$share_dir/doc/procprism"

if [ "$prefix" = "/usr/local" ]; then
	tmp="$(mktemp /usr/local/bin/.procprism.XXXXXX)"
else
	tmp="$(mktemp "$bin_dir/.procprism.XXXXXX")"
fi
trap 'rm -f -- "$tmp"' EXIT HUP INT TERM
install -m 0755 "$src_bin" "$tmp"
mv -f "$tmp" "$bin_dir/procprism"
trap - EXIT HUP INT TERM

install -m 0644 "$script_dir/man/procprism.1" "$share_dir/man/man1/procprism.1"
install -m 0644 "$script_dir/completions/procprism.bash" \
	"$share_dir/bash-completion/completions/procprism"
install -m 0644 "$script_dir/completions/_procprism" \
	"$share_dir/zsh/site-functions/_procprism"
install -m 0644 "$script_dir/completions/procprism.fish" \
	"$share_dir/fish/vendor_completions.d/procprism.fish"
install -m 0644 "$script_dir/schemas/procprism-v1.schema.json" \
	"$share_dir/procprism/schemas/procprism-v1.schema.json"
install -m 0644 "$script_dir/docs/CONTRACTS.md" \
	"$share_dir/doc/procprism/CONTRACTS.md"

echo "Installed $bin_dir/procprism ($arch)"
SCRIPT

cat > "$pkg_dir/uninstall.sh" << 'SCRIPT'
#!/bin/sh
set -eu

prefix="/usr/local"
while [ "$#" -gt 0 ]; do
	case "$1" in
		--prefix)
			if [ "$#" -lt 2 ] || [ -z "${2:-}" ]; then
				echo "Error: --prefix requires a directory" >&2
				exit 1
			fi
			prefix="$2"
			shift 2
			;;
		-h|--help)
			echo "Usage: sudo ./uninstall.sh [--prefix DIR]"
			exit 0
			;;
		*)
			echo "Unknown option: $1" >&2
			exit 1
			;;
	esac
done

if [ "$(id -u)" -ne 0 ]; then
	echo "Please run as root: sudo ./uninstall.sh"
	exit 1
fi

rm -f "$prefix/bin/procprism" \
	"$prefix/share/man/man1/procprism.1" \
	"$prefix/share/bash-completion/completions/procprism" \
	"$prefix/share/zsh/site-functions/_procprism" \
	"$prefix/share/fish/vendor_completions.d/procprism.fish" \
	"$prefix/share/procprism/schemas/procprism-v1.schema.json" \
	"$prefix/share/doc/procprism/CONTRACTS.md"
echo "Removed ProcPrism from $prefix"
SCRIPT

cat > "$pkg_dir/README-QUICKSTART.md" << 'DOC'
# ProcPrism Quick Start

This package contains pure userspace ProcPrism binaries for:
- `amd64` (`x86_64` glibc)
- `arm64` (`aarch64` glibc)
- `amd64-musl` (`x86_64` static musl)

Version: __RELEASE_VERSION__

No kernel module, kernel headers, root-for-load, or Rust toolchain is required.
The archive also contains a CycloneDX SBOM, JSON Schema, man page, and shell
completions.

## 1) Verify the download

```sh
sha256sum -c procprism-v__RELEASE_VERSION__-linux.tar.gz.sha256
```

## 2) Install or update

```sh
sudo ./install.sh
```

On x86_64 Alpine, run `./install.sh` as root; the installer detects musl. Use
`--arch amd64-musl` or `--prefix DIR` when needed. ARM64 musl hosts must build
from source because the archive does not contain an ARM64 musl binary.

## 3) Run

```sh
procprism --version
procprism <PID>     # one-shot
procprism           # live dashboard
```

## 4) Verify installation

```sh
procprism --version
man procprism
```

## 5) Uninstall

```sh
sudo ./uninstall.sh
```

Source-based installations use the package manager, Nix, Homebrew, or
`sudo make uninstall` instead of this script.
DOC

sed -i.bak -e "s/__RELEASE_VERSION__/${release_version}/g" "$pkg_dir/README-QUICKSTART.md"
rm -f "$pkg_dir/README-QUICKSTART.md.bak"
chmod +x "$pkg_dir/install.sh" "$pkg_dir/uninstall.sh"

(
	cd "$pkg_dir"
	checksum_tmp="$(mktemp)"
	find . -type f ! -name SHA256SUMS -print | LC_ALL=C sort | while IFS= read -r file; do
		sha256sum "$file"
	done > "$checksum_tmp"
	mv -f "$checksum_tmp" SHA256SUMS
)

tar -czf "$archive_path" -C dist "$pkg_name"
(
	cd dist
	sha256sum "${pkg_name}.tar.gz" > "${pkg_name}.tar.gz.sha256"
)

required_entries=(
	"$pkg_name/amd64/procprism"
	"$pkg_name/arm64/procprism"
	"$pkg_name/amd64-musl/procprism"
	"$pkg_name/completions/procprism.bash"
	"$pkg_name/completions/_procprism"
	"$pkg_name/completions/procprism.fish"
	"$pkg_name/man/procprism.1"
	"$pkg_name/schemas/procprism-v1.schema.json"
	"$pkg_name/docs/CONTRACTS.md"
	"$pkg_name/sbom/procprism.cdx.json"
	"$pkg_name/install.sh"
	"$pkg_name/uninstall.sh"
	"$pkg_name/README-QUICKSTART.md"
	"$pkg_name/LICENSE"
	"$pkg_name/SHA256SUMS"
)
archive_entries="$(tar -tzf "$archive_path")"
if grep -Eq '(^/|(^|/)\.\.(/|$))' <<<"$archive_entries"; then
	echo "Archive contains an unsafe path" >&2
	exit 1
fi
if tar -tvzf "$archive_path" | awk '{print $1}' | grep -q '^l'; then
	echo "Archive contains an unexpected symbolic link" >&2
	exit 1
fi
for entry in "${required_entries[@]}"; do
	if ! grep -Fxq "$entry" <<<"$archive_entries"; then
		echo "Archive is missing required entry: $entry" >&2
		exit 1
	fi
done
(
	cd dist
	sha256sum -c "${pkg_name}.tar.gz.sha256"
)

smoke_dir="$(mktemp -d)"
trap 'rm -rf "$smoke_dir"' EXIT HUP INT TERM
tar -xzf "$archive_path" -C "$smoke_dir"
(
	cd "$smoke_dir/$pkg_name"
	sha256sum -c SHA256SUMS >/dev/null
)

case "$(uname -m)" in
	x86_64) native_arch="amd64" ;;
	aarch64|arm64) native_arch="arm64" ;;
	*) echo "Unsupported native architecture: $(uname -m)" >&2; exit 1 ;;
esac

version_output="$("$smoke_dir/$pkg_name/$native_arch/procprism" --version)"
if [[ "$version_output" != *"$release_version"* ]]; then
	echo "Native binary version mismatch: $version_output" >&2
	exit 1
fi

set +e
missing_arch_output="$(sh "$smoke_dir/$pkg_name/install.sh" --arch 2>&1)"
missing_arch_status=$?
set -e
if [[ $missing_arch_status -eq 0 ]] || [[ "$missing_arch_output" != *"--arch requires a value"* ]]; then
	echo "Installer --arch validation failed: $missing_arch_output" >&2
	exit 1
fi
sh "$smoke_dir/$pkg_name/install.sh" --arch "$native_arch" --help >/dev/null

echo "Archive smoke test passed: contents, checksums, SBOM, native binary, installer"
echo "archive_path=$archive_path" >> "$GITHUB_OUTPUT"
echo "checksum_path=$checksum_path" >> "$GITHUB_OUTPUT"