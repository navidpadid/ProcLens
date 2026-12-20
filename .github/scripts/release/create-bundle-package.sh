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

mkdir -p "$pkg_dir/amd64" "$pkg_dir/arm64"

cp dist/artifacts/binaries-amd64/procprism "$pkg_dir/amd64/"
cp dist/artifacts/binaries-arm64/procprism "$pkg_dir/arm64/"
cp LICENSE "$pkg_dir/LICENSE"
chmod +x "$pkg_dir/amd64/procprism" "$pkg_dir/arm64/procprism"

cat > "$pkg_dir/install.sh" << 'SCRIPT'
#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat << 'USAGE'
Usage: sudo ./install.sh [--arch amd64|arm64]

Installs the ProcPrism userspace binary to /usr/local/bin/procprism.
No kernel module or kernel headers are required.

Behavior:
  - Detects architecture automatically (x86_64 -> amd64, aarch64 -> arm64)
  - Atomically replaces a previously installed binary
USAGE
}

arch=""
while [[ $# -gt 0 ]]; do
	case "$1" in
		--arch)
			if [[ $# -lt 2 || -z "${2:-}" ]]; then
				echo "Error: --arch requires a value (amd64 or arm64)" >&2
				exit 1
			fi
			arch="$2"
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

if [[ -z "$arch" ]]; then
	case "$(uname -m)" in
		x86_64) arch="amd64" ;;
		aarch64|arm64) arch="arm64" ;;
		*) echo "Unsupported architecture: $(uname -m)"; exit 1 ;;
	esac
fi

if [[ "$arch" != "amd64" && "$arch" != "arm64" ]]; then
	echo "Invalid --arch value: $arch" >&2
	exit 1
fi

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
src_bin="$script_dir/$arch/procprism"
if [[ ! -f "$src_bin" ]]; then
	echo "Missing release binary for arch '$arch'" >&2
	exit 1
fi

if [[ "${EUID}" -ne 0 ]]; then
	echo "Please run as root: sudo ./install.sh"
	exit 1
fi

tmp="$(mktemp /usr/local/bin/.procprism.XXXXXX)"
trap 'rm -f -- "$tmp"' EXIT HUP INT TERM
install -m 0755 "$src_bin" "$tmp"
mv -f "$tmp" /usr/local/bin/procprism
trap - EXIT HUP INT TERM
echo "Installed /usr/local/bin/procprism ($arch)"
SCRIPT

cat > "$pkg_dir/uninstall.sh" << 'SCRIPT'
#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
	echo "Please run as root: sudo ./uninstall.sh"
	exit 1
fi

rm -f /usr/local/bin/procprism
echo "Removed /usr/local/bin/procprism"
SCRIPT

cat > "$pkg_dir/README-QUICKSTART.md" << 'DOC'
# ProcPrism Quick Start

This package contains the pure userspace ProcPrism binary for:
- amd64 (x86_64)
- arm64 (aarch64)

Version: __RELEASE_VERSION__

No kernel module, kernel headers, or root-for-load are required.

## 1) Choose architecture

```bash
uname -m
```

Use `amd64/` for `x86_64`, `arm64/` for `aarch64`.

## 2) Install or update

```bash
sudo ./install.sh
```

Optional architecture override:

```bash
sudo ./install.sh --arch amd64
```

## 3) Run

```bash
procprism --version
procprism <PID>     # one-shot
procprism           # live dashboard
```

## 4) Uninstall

```bash
sudo ./uninstall.sh
```
DOC

sed -i.bak -e "s/__RELEASE_VERSION__/${release_version}/g" "$pkg_dir/README-QUICKSTART.md"
rm -f "$pkg_dir/README-QUICKSTART.md.bak"
chmod +x "$pkg_dir/install.sh" "$pkg_dir/uninstall.sh"

tar -czf "$archive_path" -C dist "$pkg_name"
(cd dist && sha256sum "${pkg_name}.tar.gz") > "${archive_path}.sha256"

required_entries=(
	"$pkg_name/amd64/procprism"
	"$pkg_name/arm64/procprism"
	"$pkg_name/install.sh"
	"$pkg_name/uninstall.sh"
	"$pkg_name/README-QUICKSTART.md"
	"$pkg_name/LICENSE"
)
archive_entries="$(tar -tzf "$archive_path")"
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
trap 'rm -rf "$smoke_dir"' EXIT
tar -xzf "$archive_path" -C "$smoke_dir"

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
missing_arch_output="$(bash "$smoke_dir/$pkg_name/install.sh" --arch 2>&1)"
missing_arch_status=$?
set -e
if [[ $missing_arch_status -eq 0 ]] || [[ "$missing_arch_output" != *"--arch requires a value"* ]]; then
	echo "Installer --arch validation failed: $missing_arch_output" >&2
	exit 1
fi
bash "$smoke_dir/$pkg_name/install.sh" --arch "$native_arch" --help >/dev/null

echo "Archive smoke test passed: contents, checksum, native binary, installer"
echo "archive_path=$archive_path" >> "$GITHUB_OUTPUT"
echo "checksum_path=${archive_path}.sha256" >> "$GITHUB_OUTPUT"
