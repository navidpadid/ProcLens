# Project Governance

ProcPrism is the current userspace implementation in the ProcLens repository.
This document describes how maintenance, releases, security decisions, and
succession are handled. It is intentionally lightweight and may evolve as the
maintainer group grows.

## Roles

- **Maintainers** review and merge changes, triage issues, manage security
  reports, and operate releases. The current maintainer is Navid Malekghaini
  ([@navidpadid](https://github.com/navidpadid)).
- **Contributors** submit issues, documentation, tests, code, reviews, and
  packaging help. A contribution does not require maintainership or access to
  release credentials.
- **Security responders** are maintainers authorized to access private
  vulnerability reports. Security work remains private until coordinated
  disclosure.

Maintainer access should follow least privilege. Release and security
permissions must not be shared through personal tokens or informal channels.

## Decision Making

Routine changes use lazy consensus: a maintainer may merge after review when
there are no unresolved substantive objections and required checks pass. The
maintainer making a change should not be its sole reviewer when another
qualified reviewer is available.

For disputed technical decisions, maintainers seek agreement in the public
issue or pull request, documenting trade-offs and the final rationale. If
consensus cannot be reached, the lead maintainer decides or defers the change.
Governance changes require a public pull request and an update to this
file.

Project principles take precedence over feature volume: truthful and explicitly
scoped metrics, unprivileged local operation, bounded resource use, no covert
telemetry, and no fabricated values for unavailable sources.

## Releases

Releases are change-driven rather than tied to a fixed calendar. Security fixes
may be released out of band; documentation and routine fixes may be batched.
There is no guaranteed release cadence or support response time.

The release workflow follows [docs/RELEASE.md](docs/RELEASE.md):

- Pull requests use exactly one of `release:major`, `release:minor`, or
  `release:patch`; `not-a-release` explicitly skips release creation.
- Semantic Versioning governs ProcPrism release versions. Breaking CLI or
  output changes require a major release under the documented release policy.
- Verification and publication use one resolved source SHA. Formatting,
  clippy, stable and Rust 1.75 MSRV tests, shell checks, and Docker E2E must pass.
- Linux packages target the documented architectures and include a checksum.
  Existing tags and releases are not overwritten.
- User-facing changes, known limitations, and upgrade notes belong in
  [CHANGELOG.md](CHANGELOG.md) and the release notes.

Manual release dispatches run on `main`. A release failure must not be bypassed
by reusing an existing tag or replacing published assets.

## Security Decisions

Security reports are handled privately through the process in
[SECURITY.md](SECURITY.md). The responders validate impact, determine affected
versions, prepare fixes and regression tests, and coordinate disclosure with the
reporter. Public discussion begins only after the maintainers agree that
 disclosure is safe; reporters are not required to wait indefinitely, so timing
is coordinated case by case.

Security response has no guaranteed SLA. Severity, exploitability, data
availability, and maintainer capacity determine priority. A fix may be released
before full technical details are published. If a report affects a dependency,
ProcPrism may coordinate with or defer to the upstream project.

## Succession and Continuity

A maintainer planning to step down should, where possible:

1. Announce the handoff in the repository.
2. Nominate a successor with a sustained record of constructive contributions.
3. Transfer required GitHub, release, and security-advisory access using
   platform-supported ownership or permission mechanisms.
4. Document pending releases, security work, and operational knowledge.

If the sole maintainer becomes unavailable, active contributors should use
public repository discussion to establish contact and, where repository
permissions allow, agree on interim maintenance. GitHub ownership and access
controls determine who can administer the canonical repository; no contributor
should create look-alike releases or claim control without that access.

If canonical maintenance cannot continue, the MIT License permits the community
to fork the source. Forks must use distinct release identities and must not
represent their artifacts as official ProcPrism releases.