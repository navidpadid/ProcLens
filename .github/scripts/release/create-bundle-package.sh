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

pkg_name="proclens-${release_tag}-linux"
pkg_dir="dist/${pkg_name}"
archive_path="dist/${pkg_name}.tar.gz"

mkdir -p "$pkg_dir/amd64" "$pkg_dir/arm64"

cp dist/artifacts/binaries-amd64/proclens "$pkg_dir/amd64/"
cp dist/artifacts/binaries-arm64/proclens "$pkg_dir/arm64/"
cp LICENSE "$pkg_dir/LICENSE"
chmod +x "$pkg_dir/amd64/proclens" "$pkg_dir/arm64/proclens"

cat > "$pkg_dir/install.sh" << 'SCRIPT'
#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat << 'USAGE'
Usage: sudo ./install.sh [--arch amd64|arm64]

Installs the ProcLens userspace binary to /usr/local/bin/proclens.
No kernel module or kernel headers are required.

Behavior:
  - Detects architecture automatically (x86_64 -> amd64, aarch64 -> arm64)
  - Replaces a previously installed binary (update-in-place)
USAGE
}

if [[ "${EUID}" -ne 0 ]]; then
	echo "Please run as root: sudo ./install.sh"
	exit 1
fi

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

arch=""
if [[ $# -gt 0 ]]; then
	case "$1" in
		--arch)
			arch="${2:-}"
			shift 2
			;;
		-h|--help)
			usage
			exit 0
			;;
		*)
			echo "Unknown option: $1"
			usage
			exit 1
			;;
	esac
fi

if [[ -z "$arch" ]]; then
	case "$(uname -m)" in
		x86_64) arch="amd64" ;;
		aarch64|arm64) arch="arm64" ;;
		*) echo "Unsupported architecture: $(uname -m)"; exit 1 ;;
	esac
fi

if [[ "$arch" != "amd64" && "$arch" != "arm64" ]]; then
	echo "Invalid --arch value: $arch"
	exit 1
fi

src_bin="$script_dir/$arch/proclens"
if [[ ! -f "$src_bin" ]]; then
	echo "Missing release binary for arch '$arch'"
	exit 1
fi

install -m 0755 "$src_bin" /usr/local/bin/proclens
echo "Installed /usr/local/bin/proclens ($arch)"
SCRIPT

cat > "$pkg_dir/uninstall.sh" << 'SCRIPT'
#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
	echo "Please run as root: sudo ./uninstall.sh"
	exit 1
fi

rm -f /usr/local/bin/proclens
echo "Removed /usr/local/bin/proclens"
SCRIPT

cat > "$pkg_dir/README-QUICKSTART.md" << 'DOC'
# ProcLens Quick Start

This package contains the pure userspace ProcLens binary for:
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
proclens --version
proclens <PID>     # one-shot
proclens           # live dashboard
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

echo "archive_path=$archive_path" >> "$GITHUB_OUTPUT"
echo "checksum_path=${archive_path}.sha256" >> "$GITHUB_OUTPUT"
