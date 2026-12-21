# ProcPrism Threat Model

Last reviewed: 2026-12-21

## Purpose and Scope

This model covers the current ProcPrism userspace CLI, its procfs, netlink, and
ELF inputs, terminal output, test/configuration hooks, and release artifacts.
The legacy ProcLens kernel module is unsupported and out of scope. ProcPrism is
an inspection tool, not a sandbox, intrusion detector, or security boundary.

## Security Objectives

- Prevent observed metadata from executing code or controlling the terminal.
- Never turn malformed, missing, racing, or partial data into healthy zeroes or
  an apparently complete snapshot.
- Respect kernel permissions, `hidepid`, namespaces, and user boundaries.
- Keep collection and rendering bounded and the interactive UI responsive.
- Keep diagnostics local unless the user deliberately writes or shares them.
- Make release artifacts traceable and detect substitution.

## Assets and Trust Boundaries

| Asset or boundary | Trust assumption |
|-------------------|------------------|
| Invoking user's terminal and account | Trusted to run the binary and choose inputs; scrollback and redirected output need protection from disclosure. |
| ProcPrism process | Trusted application code with the invoking user's privileges; it must not bypass kernel access controls. |
| procfs and local kernel interfaces | Kernel access control is trusted, but many values are influenced by the target process and are not trustworthy merely because they came from procfs. |
| Target processes and other local users | Potentially hostile. They can alter metadata, exit, exec, reuse PIDs, churn FDs, and race collection. |
| Local netlink socket diagnostics | Kernel IPC, not a remote service; responses can still be malformed, interrupted, incomplete, or change between reads. |
| Configuration and environment | User-controlled convenience inputs, not authenticated policy. Elevated invocations must not assume caller-controlled values are safe. |
| Build, CI, release hosting, and download channel | A separate supply-chain trust domain requiring source review, verification, and cautious artifact handling. |

## Threats and Mitigations

### Malicious or Malformed procfs and ELF Data

Process names, command lines, mapped pathnames, FD targets, cgroup paths,
namespace/LSM labels, socket names, numeric fields, and ELF contents can be
attacker-controlled, invalid UTF-8, unexpectedly large, truncated, or
inconsistent. A process can deliberately place misleading text in its metadata.

Controls include bounded parsing, explicit optional/coverage states, strict
truncated-record handling, saturating arithmetic, terminal-safe escaping, and
identity checks. Real Linux Unix socket names come from length-delimited
netlink diagnostics rather than forgeable procfs text. ELF reads use
identity-checked caching and report unavailable layouts rather than inventing
bounds.

Residual risk remains in parser defects, unusual kernels, and deliberately
false process metadata. ProcPrism validates structure; it cannot establish
that a command line, path, or identity is truthful.

### Collection Races and Confused Identity

PID reuse, `execve()`, file/ELF replacement, socket churn, and concurrent
procfs changes can create mixed-generation snapshots. An attacker may race a
privileged reader to influence what it displays.

ProcPrism keys selections by `(pid, start_time_ticks)`, rechecks identity around
collection, uses executable/map identity for ELF caching, generation-tags
asynchronous captures, and retries unstable FD/socket inventories before
marking them partial. These controls reduce but do not eliminate TOCTOU risk.
An exec of the same image with identical arguments is indistinguishable through
the available fields. A snapshot is not an atomic forensic image.

### Terminal Escape and Display Injection

Observed strings can contain ANSI/OSC escapes, C0/C1 controls, newlines,
backspaces, Unicode bidi controls, zero-width characters, or tag characters
that spoof output or alter terminal state.

Process-controlled text and capture errors pass through `terminal_safe` before
terminal rendering. Live output uses bounded, buffered frames, and tests cover
control/format-character escaping. Terminal-emulator vulnerabilities remain
outside ProcPrism's control.

Escaping is a display defense, not data sanitization. JSON, logs, bug reports,
and text pasted into shells, HTML, SQL, or other interpreters still require
context-appropriate validation and quoting.

### Network and Netlink Ambiguity

Socket tables and netlink dumps can change, be interrupted, omit address
families, or contain duplicate/unexpected records. Incorrect joins could
attribute another socket's counters to the target.

ProcPrism deduplicates socket inodes, rejects cross-table duplicates, scopes
coverage by address family, rejects interrupted netlink dumps, and reports
`partial`, `unavailable`, or `N/A` instead of false zeroes. Rates are TCP-scoped
and require compatible samples. Route inference is not full policy-routing
parity. Preserve coverage labels when automating or sharing results.

### Resource Exhaustion

Large process, thread, FD, map, ELF, or socket inventories, slow procfs reads,
and rapid target churn can consume CPU, memory, or terminal time.

Controls include bounded background capture, generation-tagged results, bounded
history and table pages, a 512-entry detailed FD cap, bounded network retries,
and viewport clipping. These are not guarantees against every denial-of-service
input. Fuzzing, stress, and long-run soak validation remain important for new
collection paths.

### Test Hooks and Configuration Are Not Security Boundaries

`PROCPRISM_PROC_DIR` substitutes a fake procfs root for tests.
`PROCPRISM_CONFIG`, theme/ASCII environment variables, CLI configuration, and
fixtures can also change behavior or displayed values. None authenticates a
measurement or makes untrusted input safe.

Do not use fake-procfs output as evidence about a real host. Elevated
invocations must not trust caller-controlled environment, configuration, or
fixture paths; use a sanitized environment and trusted files. Test hooks are
not sandboxes or privilege-separation mechanisms.

### Software Supply Chain

Risks include malicious dependencies or build tools, compromised CI actions,
tampered source/build scripts, and misuse of release credentials.

Controls include `Cargo.lock`, review, RustSec auditing, release verification
on stable and Rust 1.75, shell and Docker E2E checks, one source SHA across
release jobs, serialized releases, and refusal to overwrite tags/releases.
These do not make dependencies or CI infrastructure inherently trustworthy.
Review dependency updates and build high-assurance installations from reviewed
source.

### Artifact Substitution

An attacker may replace an archive, binary, installer, or checksum on a mirror
or compromised download path. A `.sha256` file beside an archive does not prove
authenticity if both can be replaced together.

Use the canonical repository and release page, compare digests through an
independent trusted channel when available, and verify the installed binary
version. A checksum is not a signature. Signing, SBOM, and provenance must not
be assumed until published with the release.

## Explicit Non-Goals

ProcPrism does not defend against a malicious kernel, compromised root account
or terminal emulator, hostile hardware, or an attacker who can modify its
binary or runtime environment. It provides no remote monitoring service, packet
capture, malware verdict, or forensic chain of custody.

Running with `sudo` increases data sensitivity and the impact of a local
vulnerability. Use the least privilege that provides the required visibility.

## Reporting

Report suspected security defects privately using
[SECURITY.md](../SECURITY.md). Include a minimal reproduction and sanitized
fixtures; never attach unsanitized process, network, or credential data to a
public issue.