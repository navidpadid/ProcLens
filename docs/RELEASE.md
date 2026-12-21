# Release Process

This document describes how ProcPrism releases are versioned, built, verified,
installed, upgraded, and rolled back. The workflow is the canonical release
path because it creates the SBOM and signed build-provenance attestations.

## Overview

Releases follow Semantic Versioning:

- **Major** (`X.0.0`): incompatible CLI, JSON, scope, or output changes
- **Minor** (`0.X.0` before 1.0, then `X.Y.0`): backward-compatible features
- **Patch** (`X.Y.Z`): backward-compatible fixes

Merge a pull request to `main` with exactly one of these labels:

- `release:major`
- `release:minor`
- `release:patch`
- `not-a-release` to skip release creation, even if a release label is present

Multiple release labels fail the workflow. Manual dispatch from `main` is also
supported through **Actions → Release → Run workflow**.

## Source Version Requirement

Release automation refuses a mismatch between the tag being created and the
Cargo package version in the source commit. Update `Cargo.toml` (and
`Cargo.lock`) in the release PR to the version that the selected bump will
produce.

The historical `v3.0.1` tag belongs to the legacy ProcLens kernel module.
`.github/scripts/release/get-current-version.sh` ignores tags whose `Cargo.toml`
does not describe the `procprism` package. Before the first ProcPrism tag, the
current version is therefore treated as `0.0.0`.

The initial ProcPrism source version is `0.1.0`, so the first release from that
source line must use `release:minor`, producing `v0.1.0`. A `release:patch`
from the same source would calculate `0.0.1` and fail the Cargo version check.

## What the Workflow Does

1. Resolve one source SHA, verify it is reachable from `origin/main`, and
   serialize the release with the repository-wide release concurrency group.
   Existing tags/releases fail rather than being overwritten.
2. Validate release labels, the current ProcPrism tag, the new version, and the
   source Cargo version. Generate release notes from PR metadata.
3. Run formatting, clippy with warnings denied, stable and Rust 1.75 tests,
   JSON Schema validation, crate package checks, shell syntax checks, and
   Docker E2E.
4. Run the reusable packaging workflow:
   - Build the crates.io package, install it into a temporary root, and verify
     that only the `procprism` executable is installed.
   - Generate and validate Bash, Zsh, Fish, Elvish, PowerShell, and man-page
     assets.
   - Build native Debian and RPM packages for amd64 and arm64 and install them
     in clean Debian 12 and Fedora 40 containers.
   - Build and check the Nix flake.
   - Build/install the rendered Homebrew formula and Arch `PKGBUILD` in clean
     environments.
5. Build glibc binaries on Ubuntu 22.04 for amd64 and arm64, plus a static
   x86_64 musl binary. Smoke-test musl in Alpine.
6. Generate a CycloneDX SBOM and record the release tag and source SHA in its
   metadata.
7. Build the release archive with all three binaries, completions, man page,
   schema, contract, SBOM, installer, uninstaller, and checksums. Verify its
   entries, inner/outer checksums, native binary version, SBOM structure, and
   installer argument handling.
8. Create a source archive from the same source SHA and render the Homebrew
   formula and Arch `PKGBUILD`/`.SRCINFO` with that exact source checksum.
9. Create GitHub artifact attestations for archive provenance, the SBOM, the
   source archive, and the Debian/RPM packages. Verify the attestations and
   checksums before publishing.
10. Create the previously unused annotated tag and a GitHub release containing
    the binary archive, checksums, attestations, SBOM, source archive, Debian
    and RPM packages, Homebrew formula, and AUR recipes.

Release jobs use the same source SHA. Build-time normalization removes one
leading `v`, so tag `vX.Y.Z` produces binary version `X.Y.Z`.

## Release Artifacts

For release `vX.Y.Z`, expect:

| Artifact | Purpose |
|----------|---------|
| `procprism-vX.Y.Z-linux.tar.gz` | Binary archive for amd64, arm64, and static x86_64 musl |
| `procprism-vX.Y.Z-linux.tar.gz.sha256` | Outer archive checksum |
| `procprism-vX.Y.Z-source.tar.gz` | Source archive used by package recipes |
| `procprism-vX.Y.Z-linux.sbom.cdx.json` | CycloneDX SBOM with release/source metadata |
| `*.deb`, `*.rpm` | Native amd64 and arm64 packages |
| `procprism.rb` | Rendered Homebrew formula |
| `PKGBUILD`, `procprism.SRCINFO` | Rendered Arch recipe and metadata |
| `*.sigstore.json` | GitHub attestation bundles for provenance, SBOM, source, and packages |

The binary archive also contains an inner `SHA256SUMS` manifest.

## Verify and Install

Download artifacts from the
[GitHub Releases page](https://github.com/navidpadid/ProcLens/releases). Do not
use historical ProcLens kernel-module assets as ProcPrism packages.

### Binary Archive

```bash
tar -xzf procprism-vX.Y.Z-linux.tar.gz
sha256sum -c procprism-vX.Y.Z-linux.tar.gz.sha256

gh attestation verify procprism-vX.Y.Z-linux.tar.gz \
  --repo navidpadid/ProcLens \
  --bundle procprism-vX.Y.Z-linux.tar.gz.provenance.sigstore.json

gh attestation verify procprism-vX.Y.Z-linux.tar.gz \
  --repo navidpadid/ProcLens \
  --bundle procprism-vX.Y.Z-linux.tar.gz.sbom.sigstore.json \
  --predicate-type https://cyclonedx.org/bom

cd procprism-vX.Y.Z-linux
sha256sum -c SHA256SUMS
sudo ./install.sh
procprism --version
```

Use `./install.sh --arch amd64|arm64|amd64-musl` to override detection or
`--prefix DIR` for a non-default install root. `uninstall.sh` accepts the same
`--prefix` option. The installer detects Alpine x86_64 and selects the static
binary. ARM64 musl currently requires a source build.

### Debian and RPM

```bash
# Debian/Ubuntu, choosing the package for the host architecture
sudo apt install ./procprism_X.Y.Z-1_amd64.deb

# Fedora/RHEL-compatible systems
sudo dnf install ./procprism-X.Y.Z-1.x86_64.rpm
```

The release also contains arm64 packages with the corresponding package
architecture suffix. Verify a downloaded package against the source/package
attestation bundle:

```bash
gh attestation verify ./procprism_X.Y.Z-1_amd64.deb \
  --repo navidpadid/ProcLens \
  --bundle procprism-vX.Y.Z-linux.tar.gz.packages.sigstore.json
```

### Homebrew

Download `procprism.rb` from the release, then:

```bash
brew install --build-from-source ./procprism.rb
brew test procprism
```

The formula downloads the checksummed source archive attached to that release.
A dedicated tap can reuse the same rendered formula without changing its
contents.

### Arch Linux / AUR

Download `PKGBUILD` and rename `procprism.SRCINFO` to `.SRCINFO` in an empty
build directory, then run:

```bash
makepkg -si
```

These files are the recipes used by the clean Arch build check. They can also
be copied to the ProcPrism AUR package repository when that channel is enabled.

### Nix

```bash
nix profile install github:navidpadid/ProcLens/vX.Y.Z
```

For a local checkout, use `nix profile install .#` from the repository root.

### crates.io

When the release includes a published crate:

```bash
cargo install procprism --locked
```

crates.io publication is controlled by the repository's `CRATES_IO_PUBLISH`
variable and `CARGO_REGISTRY_TOKEN` secret. Source-based installation requires
Rust 1.75 or newer.

## Upgrade and Rollback

- Binary archive: download the new release, verify it, and run
  `sudo ./install.sh`. The installer writes a temporary file and atomically
  renames the executable, so an update never overwrites a running executable in
  place.
- Debian/RPM: install the new package with `apt` or `dnf`; package-manager
  replacement is the upgrade operation.
- Homebrew/Arch: rebuild or reinstall from the new release recipe.
- Nix: install the new tag with `nix profile install`, or upgrade the profile
  entry when tracking the default branch.
- crates.io: `cargo install procprism --locked --force` when intentionally
  replacing the installed crate.

Rollback means downloading and verifying an older release and reinstalling it
with the same channel. There is no automatic downgrade service and release
assets are never overwritten. Review `CHANGELOG.md`, the JSON schema version,
and configuration compatibility before moving backward or forward across a
major release.

## Uninstall

Use the matching channel:

```bash
sudo ./uninstall.sh                 # binary archive, default prefix
sudo make uninstall                  # source install, /usr/local
sudo apt remove procprism            # Debian/Ubuntu
sudo dnf remove procprism             # Fedora/RHEL
cargo uninstall procprism             # crates.io
brew uninstall procprism              # Homebrew
sudo pacman -R procprism              # Arch
nix profile remove procprism          # Nix profile entry
```

## Version Numbering Checks

```bash
# Inspect ProcPrism-aware current version metadata
out="$(mktemp)"
GITHUB_OUTPUT="$out" bash .github/scripts/release/get-current-version.sh
cat "$out"

# Calculate a version for a selected bump
CURRENT_VERSION=0.1.0 VERSION_TYPE=patch \
  GITHUB_OUTPUT="$out" bash .github/scripts/release/calculate-new-version.sh

# Verify that the source Cargo version matches a planned release
RELEASE_VERSION=0.1.0 bash .github/scripts/release/validate-release-version.sh
```

Do not use `git describe --tags --abbrev=0` alone: it can select historical
ProcLens kernel-module tags.

## Troubleshooting

### Release did not trigger

- Confirm the PR merged into `main`.
- Confirm exactly one release label is present and `not-a-release` is absent.
- Confirm GitHub Actions are enabled.

### Version mismatch or collision

The workflow intentionally fails when the source Cargo version differs from the
calculated release, when the target tag exists locally or on `origin`, or when
a GitHub release already exists. Update the source version in the release PR
or choose a new version; never move or overwrite an existing release asset.

### Permission errors

`prepare_release` needs `contents: write`; publishing needs `contents: write`,
`id-token: write`, `attestations: write`, and `artifact-metadata: write`. Check
repository Actions permissions and organization policy. crates.io publication
requires `CARGO_REGISTRY_TOKEN` only when `CRATES_IO_PUBLISH=true`.

## Manual Recovery

Prefer **workflow dispatch**. Hand-assembling a release must reproduce the full
artifact set, checksums, SBOM metadata, source archive, recipes, and signed
attestations; uploading only a binary does not satisfy the release contract.
Use the scripts under `.github/scripts/release/` and `packaging/scripts/` as the
source of truth. Existing tags and releases must not be moved or overwritten.

## See Also

- [Semantic Versioning](https://semver.org/)
- [GitHub Actions documentation](https://github.com/actions)
- [GitHub artifact attestations](https://docs.github.com/en/actions/security-guides/using-artifact-attestations-to-establish-provenance-for-builds)
- [SUPPORT.md](SUPPORT.md), [CONTRACTS.md](CONTRACTS.md), and
  [../CHANGELOG.md](../CHANGELOG.md)