# Changelog

Notable ProcPrism changes are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) conventions, and
release versions follow Semantic Versioning. The release workflow assigns the
version; entries must not invent one.

## [Unreleased]

### Added

- Versioned JSON Schema and documented CLI/JSON/exit-code/configuration
  contracts, including explicit process, cgroup, network-namespace, and host
  scope labels.
- Target-process cgroup v2 discovery for memory, CPU, PID, and pressure data
  with deterministic fake-cgroup coverage and explicit unavailable states.
- Bounded cgroup/network readers, parser fuzz targets, large-count stress
  tests, live soak coverage, and capture/JSON performance budgets.
- Generated shell completions and man page, plus crate, Debian/RPM, Nix,
  Homebrew, AUR, and static musl distribution paths.
- CycloneDX SBOM generation, source/version provenance, checksummed release
  archives, and signed attestations for release artifacts.
- P0-5 project-trust documentation: contribution guidelines, Code of Conduct,
  governance, security policy and private reporting, threat model, local-only
  privacy policy, ProcLens-to-ProcPrism migration guidance, support policy, and
  structured bug/feature issue forms.
- A supported-version policy that distinguishes ProcPrism from historical
  ProcLens kernel-module tags.

### Changed

- Clarified that ProcPrism is the current pure-userspace Rust implementation
  and ProcLens is the original kernel-module project.
- Documented local-only data handling, sensitive diagnostic exports, release
  governance, and best-effort support without a guaranteed response SLA.
- Release version discovery now ignores legacy ProcLens tags and requires the
  calculated ProcPrism release version to match `Cargo.toml`.
- Release artifacts now include Debian/RPM packages and checksum-rendered
  Homebrew/AUR recipes alongside the existing binary archive.

### Fixed

- Rejected out-of-range octal cgroup escapes and oversized cgroup reads instead
  of accepting a valid prefix.
- Preserved explicit cgroup `Status:` states in text output and corrected the
  JSON `io.error` contract to match emitted values.
- Kept target socket rows after bounded background network-table saturation
  and preserved target-inode matching for filtered scans.
- Corrected the multi-thread helper's example binary path in the Makefile and
  Docker E2E image after moving it out of `src/bin`.

### Historical Note

The migration from the legacy ProcLens kernel module to ProcPrism userspace was
completed before this changelog was introduced. It is recorded here without
assigning it a new version number. Existing tags and releases remain part of the
repository history; consult the tagged source tree and release notes to identify
the implementation and its interfaces.