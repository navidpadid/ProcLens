# Privacy and Local Data Policy

Last reviewed: 2026-12-21

## Local-Only Operation

ProcPrism is a local diagnostic tool. It has no telemetry, analytics, account
system, advertising, cloud backend, or automatic diagnostic upload. The binary
does not transmit process or network observations to the project maintainers.

Its network-related collection uses local procfs files and `NETLINK_SOCK_DIAG`
kernel IPC. Netlink communication with the local kernel is not external network
telemetry. Following links to GitHub or downloading a release is a separate
action governed by that service's own policies.

## Data ProcPrism Can Observe

The exact fields depend on command, platform, permissions, kernel support, and
source availability. Data can include:

| Category | Examples |
|----------|----------|
| Process and thread identity | PID/TID, parent PID, numeric UID/GID, process/thread names, command line, start time, state, scheduling and CPU data |
| Memory and executable data | RSS/PSS/swap, faults, memory-map addresses and pathnames, heap/stack bounds, ELF section/segment metadata |
| Files and isolation | FD numbers/targets/flags, cwd/root/executable paths, cgroup paths, namespace identifiers, capabilities, seccomp and LSM context |
| Network data | Local/remote IP addresses and ports, protocol/family/state, socket inode and interface data, Unix socket names, TCP counters/queues, UDP memory/drop counters, route-derived device information |
| System context | CPU/core statistics, memory/swap, load, uptime, vmstat, and pressure-stall information |
| Operational metadata | Capture timestamps, source errors, coverage/completeness flags, and retained live history |

ProcPrism does not deliberately read file contents, packet payloads, or
`/proc/<pid>/environ`. Nevertheless, secrets can appear in command-line
arguments, filenames, mapped paths, Unix socket names, or other metadata. A
command line may contain tokens even when the application never reads an
environment variable directly.

## Where Data Goes

- One-shot reports and JSON are written to stdout; diagnostics are written to
  stderr. The user controls terminal display, redirection, pipes, and files.
- Interactive history is retained in memory for the session and is not a
  persistent capture database.
- ProcPrism does not automatically save snapshots, redact exports, or upload
  reports. `--json` writes to stdout; it does not provide a general-purpose
  redaction mode.
- The optional configuration file stores presentation settings such as theme
  and ASCII mode, not a diagnostic history.
- Shell logs, CI logs, terminal scrollback, crash reports, backups, and shared
  files may retain data after ProcPrism exits. Those copies are controlled by
  the user and the tools that created them.

## Sharing and Exports

Treat all reports, JSON documents, terminal captures, and copied output as
sensitive. Before sharing one:

1. Review process names and command lines for credentials, tokens, customer
   identifiers, internal hostnames, and private paths.
2. Review IP addresses, ports, Unix socket names, routes, and interface data for
   network-topology information.
3. Review UID/GID, cgroup, namespace, security, executable, cwd/root, maps, and
   FD targets for host or workload details.
4. Remove fields that are not needed, restrict artifact permissions, and use a
   private transfer channel. In CI, remember that logs and artifacts may be
   visible to everyone with repository access.
5. Prefer synthetic `PROCPRISM_PROC_DIR` fixtures when reproducing parser or
   formatting issues publicly. Test-hook output is not a measurement of a real
   host.

Terminal escaping prevents control-character injection; it does **not** remove
secrets or make an export safe to publish. Section filters and compact output
can reduce volume, but the selected data still requires review.

## Permissions and Retention

ProcPrism only sees sources made available by the kernel. `hidepid`, container
boundaries, user namespaces, and Unix permissions may reduce visibility, and
ProcPrism does not bypass them. Elevated execution can expose more processes
and metadata and therefore increases privacy impact; use the minimum necessary
privilege.

The project cannot delete or expire copies that users create. Choose local
retention and deletion practices appropriate for the sensitivity of the
inspected systems.

## Future Changes

Any future telemetry or automatic upload must be explicitly opt-in, disabled by
default, and documented with its exact data categories, destination, retention,
and controls. Local-only inspection must remain usable without consenting to
telemetry. Changes to this policy should be recorded in
[CHANGELOG.md](../CHANGELOG.md).