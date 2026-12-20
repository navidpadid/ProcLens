# Release Process

This document describes how to create new releases of the ProcPrism project.

## Overview

The project uses an automated release workflow that supports semantic versioning with three types of version bumps:

- **Major** (x.0.0): Breaking changes or major new features
- **Minor** (1.x.0): New features, backward compatible
- **Patch** (1.3.x): Bug fixes and minor improvements

## Release Methods

### Method 1: Pull Request Labels (Recommended)

When merging a pull request to `main`, add one of these labels to trigger an automatic release:

- `release:major` - Bumps major version (e.g., 1.3.0 → 2.0.0)
- `release:minor` - Bumps minor version (e.g., 1.3.0 → 1.4.0)
- `release:patch` - Bumps patch version (e.g., 1.3.0 → 1.3.1)

Use **only one** of the release labels above per PR. If more than one is present, the workflow will fail.

To explicitly skip releasing on a merged PR, add:
- `not-a-release` - Prevents release creation, even if a release label is present

The workflow will automatically:
1. Resolve one source commit and queue the run behind any in-progress release
2. Verify formatting, clippy with warnings denied, all-target tests on stable and Rust 1.75, shell syntax, and Docker E2E
3. Determine the new version number
4. Generate release notes from PR metadata (or manual dispatch context)
5. Build binaries for `amd64` and `arm64` from the verified source commit
6. Bundle artifacts and checksum into a release archive, then smoke-test its contents, checksum, native binary version, and installer validation
7. Create and push a previously unused git tag
8. Create a new GitHub release with release notes and packaged binaries

Release runs use a repository-wide concurrency group and never cancel an
in-progress release. Every job checks out the same source SHA. Existing local
or remote tags and existing GitHub releases fail the workflow instead of being
treated as success, and release assets are never overwritten.

### Method 2: Manual Workflow Dispatch

You can manually trigger a release from the GitHub Actions tab:

1. Go to **Actions** → **Release** workflow
2. Click **Run workflow**
3. Select `main` (manual releases from any other branch are rejected)
4. Choose the version bump type (major/minor/patch)
5. Click **Run workflow**

## What Happens During a Release

1. **Source Resolution and Verification**: The workflow resolves one source SHA, checks out that exact SHA in every job, and runs formatting, clippy, all-target tests on stable and Rust 1.75, shell syntax checks, and Docker E2E before building release binaries
2. **Version Calculation**: The workflow reads the latest git tag and calculates the new version based on the bump type
3. **Release Notes Generation**:
	- For PR releases, notes include a `Changelog` section with PR title/body
	- Notes include version/type metadata
	- Notes include a `Binary package includes` section summarizing packaged contents and quick-start commands
4. **Binary Builds**: Builds `procprism` binary for both `amd64` and `arm64` from the verified source SHA
5. **Packaging**: Produces a bundled archive named `procprism-vX.Y.Z-linux.tar.gz` containing `amd64/procprism`, `arm64/procprism`, `install.sh`, `uninstall.sh`, `README-QUICKSTART.md`, and `LICENSE`, plus a `.sha256` checksum file. The package script verifies required archive entries, checksum, native binary `--version`, and installer argument handling before publication. `make install` and the bundled installer write a temporary file on the destination filesystem and atomically rename it, so updates do not overwrite a running executable in place.
6. **Release Guard**: An existing GitHub release fails the workflow. Assets are never overwritten.
7. **Git Tag Creation**: Creates and pushes an annotated git tag (e.g., `v1.4.0`) only when that tag does not exist locally or on `origin`
8. **GitHub Release**: Creates a new release on GitHub using the generated release notes and uploads the archive + checksum

Build-time version normalization removes one leading `v` from
`PROCPRISM_VERSION`, so release tags remain `vX.Y.Z` while binaries report the
semantic version `X.Y.Z`.

> Note: The workflow does **not** update `README.md` and does **not** create a version commit.

## Version Numbering

The project follows [Semantic Versioning 2.0.0](https://semver.org/):

```
MAJOR.MINOR.PATCH

1.4.2
│ │ └─ Patch: Bug fixes, typos, documentation updates
│ └─── Minor: New features, backward compatible changes
└───── Major: Breaking changes, major rewrites
```

### Guidelines

**Use MAJOR version when:**
- Removing or renaming output sections/fields
- Incompatible changes to output format
- Major CLI behavior changes

**Use MINOR version when:**
- Adding new information fields to the output
- Adding new helper functions (backward compatible)
- Adding new documentation or test infrastructure

**Use PATCH version when:**
- Fixing bugs in existing functionality
- Updating documentation
- Code formatting or refactoring
- Dependency updates

## Current Version

The current version can be found by:

```bash
# Check the latest git tag
git describe --tags --abbrev=0
```

## Example Workflows

### Example 1: Bug Fix Release

```bash
# Create a PR with bug fixes
git checkout -b fix/heap-calculation
# ... make changes ...
git commit -m "fix: correct heap calculation for edge cases"
git push origin fix/heap-calculation

# Create PR and add label: release:patch
# When merged, automatically releases v1.3.1
```

### Example 2: New Feature Release

```bash
# Create a PR with new feature
git checkout -b feature/add-thread-info
# ... implement feature ...
git commit -m "feat: add thread count to process info"
git push origin feature/add-thread-info

# Create PR and add label: release:minor
# When merged, automatically releases v1.4.0
```

### Example 3: Breaking Change Release

```bash
# Create a PR with breaking changes
git checkout -b refactor/new-output-format
# ... make breaking changes ...
git commit -m "refactor!: change output format to JSON"
git push origin refactor/new-output-format

# Create PR and add label: release:major
# When merged, automatically releases v2.0.0
```

## Troubleshooting

### Release didn't trigger

**Check:**
- PR was merged to `main` branch
- PR has one of the release labels (`release:major`, `release:minor`, `release:patch`)
- GitHub Actions are enabled in repository settings

### Tag or release already exists

The workflow intentionally fails if the target tag exists locally, exists on
`origin`, or already has a GitHub release. It never treats a collision as
success and never overwrites assets. Bump from the latest available version or
remove the stale tag/release only after confirming it is safe to do so.

### Version number is wrong

The workflow uses `git describe --tags --abbrev=0` to find the latest version. If this fails:

```bash
# Check existing tags
git tag -l

# Manually create a version tag if needed
git tag -a v1.3.0 -m "Current version"
git push origin v1.3.0
```

### Permission errors

The workflow needs `contents: write` permissions. Check:
- Repository settings → Actions → General → Workflow permissions
- Ensure "Read and write permissions" is enabled

## Manual Release (Without Workflow)

If you need to create a release manually:

```bash
# Create and push tag
git tag -a v1.4.0 -m "Release v1.4.0"
git push origin main
git push origin v1.4.0

# Build a local binary
make clean && make build

# To reproduce packaging, place both architecture binaries at
# dist/artifacts/binaries-amd64/procprism and dist/artifacts/binaries-arm64/procprism,
# then run:
RELEASE_TAG=v1.4.0 RELEASE_VERSION=1.4.0 GITHUB_OUTPUT="$(mktemp)" \
  .github/scripts/release/create-bundle-package.sh

# Create GitHub release manually through web interface
# Upload bundled archive and checksum
```

## See Also

- [Semantic Versioning Specification](https://semver.org/)
- [GitHub Actions Documentation](https://docs.github.com/en/actions)
- [Conventional Commits](https://www.conventionalcommits.org/) (recommended for commit messages)
