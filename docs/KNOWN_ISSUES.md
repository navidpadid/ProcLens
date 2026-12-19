# Known Issues and Limitations

Last reviewed: 2026-12-19

No open correctness defects are currently tracked. The fixed findings
`PL-001` through `PL-060` have regression coverage; their historical audit
entries and remediation evidence remain available in git history.

## Current Limitations

- Live CPU rates require two compatible samples. A fresh sampling session uses
  an explicitly labelled lifetime average when available; incompatible process
  identity changes remain `N/A` until a new baseline exists.
- Procfs visibility and detail depend on permissions and `hidepid`. Inaccessible
  processes or files are skipped or reported as unavailable rather than
  bypassing kernel access controls.
- Network counters are scoped to the target network namespace and currently
  open, target-owned sockets. Incomplete netlink or procfs coverage produces
  explicit `partial`, `unavailable`, or `N/A` states.
- UDP socket-memory counters are not payload throughput, and live network rates
  are TCP-scoped.
- ELF-derived memory regions and other optional data are unavailable when their
  procfs sources are unreadable or malformed.

See [TECHNICAL.md](TECHNICAL.md#limitations) for the complete data-source and
metric limitations.