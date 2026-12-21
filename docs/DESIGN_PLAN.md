# Production Readiness and Adoption Design Plan

Status: Accepted; P0 implementation complete and pending first-release verification
Last updated: 2026-12-21
Scope: ProcPrism 0.1.x through 1.0, followed by the 1.x adoption work

## Objective

Make ProcPrism the default choice for explaining a misbehaving Linux process
without an agent, kernel module, or unnecessary privileges. The product should
be trusted because its measurements and coverage are explicit, easy to install
and automate, and useful in incident response as well as interactive debugging.

This plan turns the production-readiness recommendations into prioritized
workstreams. Priorities describe sequencing, not importance: P0 must be complete
before a credible 1.0 release, P1 builds adoption on that foundation, and P2
expands the ecosystem after the core product is proven.

## Current Baseline

ProcPrism already has a strong engineering foundation:

- One-shot, classic live, and Advanced X-Ray interfaces backed by reusable
  userspace procfs, netlink, ELF, and system collectors.
- Explicit `N/A`, `partial`, and `unavailable` states instead of fabricated
  metrics.
- Responsive asynchronous capture, bounded history, responsive terminal
  rendering, ASCII and `NO_COLOR` support, and configurable themes.
- Stable and Rust 1.75 test coverage, formatting, clippy with warnings denied,
  RustSec auditing, PTY tests, and Docker E2E tests.
- A current inventory of 245 unit, 37 integration, 20 PTY (including the soak
  test), 9 release-pipeline, 3 stress, 1 performance-budget, and 17 Docker E2E
  assertions.
- Multi-architecture Linux release archives with checksums, installers, and
  release verification, plus crate, Debian/RPM, Nix, Homebrew, and AUR
  packaging checks.

The P0 contract, cgroup correctness, adversarial/long-run validation,
distribution, supply-chain, and governance work is implemented and validated
locally. The remaining launch steps are running the merged CI/release
workflows, publishing the first ProcPrism artifacts, and enabling external
package-manager repositories as their names and credentials are confirmed.

## Product Principles

1. **Truth before completeness.** Never invent a metric when a source is
   missing, inconsistent, inaccessible, or outside the claimed scope.
2. **Zero-friction operation.** Preserve the unprivileged, userspace-only,
   local-first model. Do not add a daemon or cloud dependency.
3. **Scope every number.** Distinguish process, cgroup, network namespace, and
   host values. A correct value with an ambiguous scope is still a defect.
4. **Automation is a first-class interface.** Human output may evolve; stable
   machine contracts need explicit compatibility and deprecation rules.
5. **Evidence over opaque scores.** Health findings must expose their source
   metrics, thresholds, confidence, and limitations.
6. **Bound resource use.** Collection, rendering, history, and exported data
   must have explicit limits and measurable overhead.
7. **Private by default.** No covert telemetry. Diagnostic sharing must make
   collected data and redaction choices visible to the user.

## Priority Definitions

| Priority | Meaning | Exit condition |
|----------|---------|----------------|
| P0 | 1.0 launch blocker | Contracts, platform correctness, reliability, distribution, and trust are production-ready |
| P1 | Adoption multiplier | Users can automate, share, and act on ProcPrism diagnostics |
| P2 | Ecosystem growth | Documentation, community, and integrations broaden reach without diluting the core product |

## P0 — Production and 1.0 Launch Blockers

### P0-1: Stable Public Contracts and Support Policy

Define and test the interfaces external users and automation may rely on.

Deliverables:

- Document CLI argument, output-section, exit-code, configuration, and JSON
  compatibility rules.
- Publish a versioned JSON Schema for the existing versioned JSON output.
- Define a deprecation policy and the changes that require a major release.
- Publish a support matrix covering architectures, distributions, libc
  variants, Rust/MSRV policy, and container/permission limitations.
- Add contract tests that fail on unintended schema or CLI changes.

Acceptance criteria:

- A consumer can validate one-shot JSON using a published schema.
- stdout data, stderr diagnostics, and documented exit codes are tested.
- Every supported release runs the compatibility suite.
- Unsupported sources retain explicit coverage states rather than being
  silently omitted or converted to zero.

### P0-2: Container and Cgroup Correctness

Make CPU, memory, PID, and pressure reporting truthful in containers and
Kubernetes environments.

Deliverables:

- Add cgroup v2 discovery for the target process, including `memory.max`,
  `memory.current`, `cpu.max`, `cpu.stat`, `pids.max`, and available pressure
  files.
- Label process, cgroup, network-namespace, and host scopes independently.
- Report CPU throttling and cgroup memory limits without presenting them as
  host values.
- Extend deterministic fake-cgroup fixtures and real-Linux E2E coverage.
- Document rootless, nested-cgroup, cgroup-v1, and permission-limited behavior.

Acceptance criteria:
- Fixture tests cover limits, unlimited values, throttling, missing files,
  malformed data, and cgroup migration.
- No host metric is displayed as though it were a cgroup metric.
- Unavailable cgroup data remains `N/A` or `unavailable` with a reason.
- Classic, X-Ray, one-shot, and JSON views use consistent scope labels.

### P0-3: Adversarial, Stress, and Long-Run Validation

Prove that the tool remains safe and responsive outside the happy path.

Deliverables:

- Add fuzz targets for procfs, netlink, ELF, numeric, and escape/control-data
  parsers.
- Add stress tests for very large thread/FD counts, rapid process exit, counter
  resets, truncated reads, and changing socket membership.
- Add repeatable live soak tests that measure memory growth and UI latency.
- Publish collection/render CPU and memory budgets and track them in CI.
- Add regression tests for every newly discovered crash, hang, or unbounded
  allocation.

Acceptance criteria:

- Fuzzing runs in CI or a documented scheduled workflow with reproducible
  crash artifacts.
- Stress and soak tests demonstrate bounded memory and responsive input.
- No known panic, hang, terminal-restoration failure, or unbounded collection
  path remains open.
- Performance regressions have an explicit review threshold before 1.0.

### P0-4: Distribution and Software Supply Chain

Make installation, upgrades, and verification routine for individual users and
locked-down environments.

Deliverables:

- Add package metadata and publish through crates.io if the name is available,
  plus Homebrew, AUR, Debian/RPM, and Nix packaging.
- Provide static musl builds where practical for portable Linux installations.
- Generate shell completions and a man page from the CLI definition.
- Sign release artifacts and publish SBOM and build-provenance metadata.
- Pin third-party CI actions, automate dependency updates, and add license and
  dependency-policy checks alongside RustSec auditing.
- Document verification, upgrade, rollback, and uninstall procedures.

Acceptance criteria:

- Clean-machine installation tests cover every officially supported channel.
- Release verification validates signatures, checksums, provenance, and SBOM
  contents, not only the binary version.
- Artifacts are never overwritten, preserving the existing release guarantee.
- Installation does not require a Rust toolchain unless the user chooses a
  source-based package channel.

### P0-5: Brand, Security, and Project Governance

Make the project understandable to users and safe for organizations to adopt.

Deliverables:

- Clarify the ProcLens/ProcPrism relationship across the repository, README,
  release assets, package names, and documentation.
- Add `SECURITY.md`, a threat model, private vulnerability-reporting
  instructions, and a supported-version policy.
- Add `CONTRIBUTING.md`, a code of conduct, issue templates, and a public
  roadmap.
- Add a changelog and document release cadence and compatibility expectations.
- State the local-only data policy and make any future telemetry explicitly
  opt-in.

Acceptance criteria:

- A new user can identify the current product name and installation source
  without reading project history.
- Security reports have a private, documented path and response expectations.
- Releases include user-facing changes, known limitations, and upgrade notes.
- Contributors can reproduce the full validation workflow using documented
  commands.

## P1 — Adoption Multipliers

### P1-1: Portable Record, Replay, and Diff

Turn one-shot snapshots and live history into versioned, shareable diagnostic
artifacts.

Proposed interface:

```text
procprism record --pid 123 --duration 60s --output incident.ppcap
procprism replay incident.ppcap
procprism diff before.ppcap after.ppcap
```

Deliverables:

- Define a versioned capture format containing snapshots, source coverage,
  timing, process identity, platform metadata, and redaction metadata.
- Preserve the existing rule that incompatible process identities are not
  compared as though they were one process.
- Add deterministic redaction controls for command lines, paths, addresses,
  usernames, and other potentially sensitive fields.
- Support bounded recording and explicit handling of dropped or unavailable
  samples.
- Make replay independent of the originating host's procfs.

Acceptance criteria:

- Recorded artifacts round-trip deterministically through replay and JSON
  export.
- Format versioning and malformed/truncated artifact handling are tested.
- Redaction is visible and testable; default behavior is documented.
- Recording has bounded storage and does not change live UI responsiveness.

### P1-2: CI and Automation Integration

Make ProcPrism useful when a job fails, not only when an engineer opens a TUI.

Deliverables:

- Provide a supported GitHub Action or reusable workflow that captures a
  failing job's process diagnostics.
- Add documented machine-readable streaming output if repeated capture is
  exposed; until then, keep the existing one-shot JSON contract stable.
- Publish examples for attaching diagnostics, schema validation, and comparing
  baseline and failure captures.
- Define exit behavior for collection failure versus an unhealthy target.

Acceptance criteria:

- A sample repository can install ProcPrism and upload a diagnostic artifact
  using a short, documented workflow.
- CI examples do not require root or a privileged container.
- Automation failures are distinguishable from ProcPrism collection failures.
- Redaction behavior is documented for public CI logs and artifacts.

### P1-3: Explainable Guided Diagnosis

Answer “why is this process slow?” by correlating existing evidence rather than
adding another opaque score.

Deliverables:

- Correlate CPU saturation and throttling, run queue, memory pressure, OOM
  risk, I/O wait, TCP retransmits/drops, and FD exhaustion.
- Give each finding a scope, severity, confidence, evidence list, source
  coverage, and suggested next inspection step.
- Preserve the underlying metrics so users can verify the conclusion.
- Distinguish symptoms from likely causes and avoid claiming certainty when
  sources disagree.

Acceptance criteria:

- Every finding is traceable to displayed source metrics.
- Missing or contradictory evidence lowers confidence or suppresses the
  finding.
- Findings are deterministic under fixture-driven tests.
- No security or leak verdict is presented as fact without evidence.

## P2 — Ecosystem and Community Growth

### P2-1: Demonstrations, Comparisons, and Case Studies

Show the product's value with realistic scenarios instead of feature lists.

Deliverables:

- Publish short demonstrations for memory growth, CPU saturation/throttling,
  socket leaks, FD exhaustion, and container limits.
- Add honest comparison guides for `htop`, `btop`, `glances`, `pidstat`, `ss`,
  and general observability agents.
- Document when ProcPrism is not the right tool.
- Add reusable incident walkthroughs and troubleshooting recipes.

Acceptance criteria:

- Each primary use case has a reproducible fixture or documented setup.
- Comparisons include limitations and avoid unsupported performance claims.
- A new user can reach a useful diagnosis in minutes using only the docs.

### P2-2: Community and Maintainer Growth

Reduce dependence on the original author and make contribution predictable.

Deliverables:

- Maintain a labeled public roadmap and approachable first issues.
- Recognize external contributions and recruit package/distribution
  maintainers.
- Publish release notes consistently and close the loop on user-reported
  regressions.
- Use public download/package statistics and direct feedback for adoption
  signals; do not add covert telemetry.
- Document maintainer responsibilities and handoff procedures.

Acceptance criteria:

- External contributors can build, test, and submit a change without private
  guidance.
- Supported packages have named maintainers or an explicit support status.
- The project can produce a verified release without relying on one person's
  local environment.

## Sequencing

| Milestone | Required work | Outcome |
|-----------|---------------|---------|
| M1: Contract and scope | P0-1, P0-2 | Stable automation and container-correct metrics |
| M2: Reliability and trust | P0-3, P0-5 | Production validation, clear identity, security process |
| M3: Distribution | P0-4 | Verifiable, convenient installation on supported platforms |
| M4: ProcPrism 1.0 | Remaining P0 exit criteria | Stable release suitable for team standardization |
| M5: Shareable diagnostics | P1-1, P1-2 | Incident and CI adoption loops |
| M6: Guided diagnosis | P1-3 | Differentiated, evidence-backed user value |
| M7: Ecosystem growth | P2-1, P2-2 | Broader awareness and contributor resilience |

P0-1 should precede the capture-format work in P1-1. P0-2 should precede
container-related diagnosis in P1-3. Distribution work can proceed in parallel
with validation once the support matrix is agreed.

## Success Measures

- Installation and verification complete in under one minute on each
  officially supported package channel.
- A new user can select a process and reach a useful view in under 30 seconds
  using the quick-start documentation.
- All published machine interfaces have compatibility tests and explicit
  support policies.
- All official release artifacts have checksums, signatures, SBOMs, and
  verifiable provenance.
- Stress and soak suites show bounded memory, responsive input, and no known
  terminal-restoration defects.
- Every diagnostic finding links to raw evidence and an explicit scope.
- No correctness metric is inferred from missing or incompatible data.
- Adoption is measured through package/download statistics, external
  contributions, and real-world feedback rather than hidden telemetry.

## Risks and Mitigations

| Risk | Mitigation |
|------|------------|
| Procfs and netlink behavior varies by kernel and configuration | Maintain multi-platform fixtures, explicit source coverage, and a published support matrix |
| Container metrics are mistaken for host metrics | Make scope part of the data model and test labels in every output mode |
| Diagnostic captures expose sensitive data | Minimize collection, document contents, and provide deterministic redaction with safe defaults |
| Packaging creates an ongoing maintenance burden | Start with a small supported matrix and recruit maintainers before adding channels |
| More validation increases CI time | Split fast PR checks from scheduled fuzz, stress, and soak workflows |
| More features dilute the zero-setup advantage | Reject daemon, cloud, and plugin dependencies unless a demonstrated user need outweighs their cost |
| Brand migration confuses existing users | Publish one canonical naming explanation and preserve redirects/compatibility aliases where needed |

## Non-Goals Before 1.x

- A privileged daemon, kernel module, or mandatory agent.
- A hosted cloud backend or account requirement.
- A general-purpose plugin runtime.
- A Kubernetes operator or broad observability platform.
- Native non-Linux support beyond existing deterministic fake-procfs testing.
- Opaque AI-generated diagnoses without inspectable evidence.

## Immediate Next Actions

1. Complete P0 release validation and publish the first ProcPrism release from
   the `0.1.0` source line with `release:minor`.
2. Create one tracking issue per P1 workstream with its acceptance criteria.
3. Gather real-world cgroup, namespace, and packaging feedback before declaring
   the P0 support matrix final for 1.0.
4. Establish baseline performance measurements before setting numeric budgets.
5. Complete the remaining 1.0 exit criteria before announcing production
   readiness.
6. Use the resulting contracts and diagnostics as the foundation for P1 record,
   replay, CI, and guided-diagnosis work.

## Related Documents

- [TECHNICAL.md](TECHNICAL.md) — data sources, implementation, and limitations
- [KNOWN_ISSUES.md](KNOWN_ISSUES.md) — current limitations and issue status
- [TESTING.md](TESTING.md) — validation inventory and procedures
- [RELEASE.md](RELEASE.md) — release automation and compatibility guidance
- [CODE_QUALITY.md](CODE_QUALITY.md) — formatting, linting, and CI checks
- [README.md](../README.md) — user-facing behavior and examples