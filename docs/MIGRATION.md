# Migrating from ProcLens to ProcPrism

## Names and Implementations

| Name | Implementation | Interface and requirements |
|------|----------------|-----------------------------|
| **ProcLens** | Original, legacy Linux kernel-module project | Kernel module and helper such as `proc_elf_ctrl`, with `/proc/elf_det/` in the historical tree; required matching kernel headers and module installation. Historical E2E used QEMU and privileged build environments. |
| **ProcPrism** | Current pure-userspace Rust implementation | `procprism` CLI and optional live TUI; reads standard procfs, local `NETLINK_SOCK_DIAG`, and ELF metadata without loading a module. |

The repository name remains `ProcLens`; the current product and binary are
ProcPrism. ProcPrism is not a drop-in replacement for the legacy kernel ABI or
its exact output format.

## Why Migrate

- No kernel module, `insmod`/`rmmod`, matching kernel headers, QEMU test VM, or
  privileged build container is required.
- One-shot, compact, section-filtered, versioned JSON, classic live, and X-Ray
  interfaces are available from the same userspace binary.
- Linux and WSL2 use standard kernel interfaces. Individual metrics still
  depend on kernel configuration and permissions; unavailable sources remain
  explicit `N/A`, `partial`, or `unavailable`.
- ProcPrism does not bypass `hidepid` or other access controls. Elevated
  execution is optional and should be limited to cases that genuinely need the
  additional visibility.

## Migration Steps

1. **Inventory legacy usage.** Identify scripts that invoke `proc_elf_ctrl`,
   read `/proc/elf_det`, load/unload the module, or parse the old text output.
2. **Remove the legacy module using its own tagged instructions.** The current
   `sudo make uninstall` only removes `/usr/local/bin/procprism`; it does not
   unload or uninstall a historical ProcLens kernel module.
3. **Build or install ProcPrism.**

   ```bash
   devbox shell                 # optional reproducible toolchain
   make build
   ./build/procprism <PID>       # one-shot report
   ./build/procprism             # interactive chooser/live dashboard
   ```

   Alternatively, use a published ProcPrism artifact when one is listed on the
   [GitHub Releases page](https://github.com/navidpadid/ProcLens/releases), or
   install from source with `sudo make install`.
4. **Update automation.** Replace kernel-interface reads with the current CLI.
   Use `--json` for machine-readable output, `--section` for focused data, and
   `--compact` for stable key/value text. JSON includes `schema_version: 1` and
   explicit availability/completeness fields. Do not parse legacy output anchors
   or convert `N/A`/`partial` values to zero.
5. **Revalidate permissions and coverage.** Compare representative results on
   the target Linux/WSL systems, including non-root operation, containers,
   `hidepid`, network namespaces, and optional sources such as PSI or
   `smaps_rollup`. Consult [TECHNICAL.md](TECHNICAL.md) for limitations.
6. **Handle output as sensitive local data.** ProcPrism has no telemetry, but
   terminal captures, redirected JSON, and CI artifacts can expose process and
   network metadata. Follow [PRIVACY.md](PRIVACY.md) before sharing them.

## Version Tags and Release History

Existing tags created before the userspace migration point to historical
ProcLens kernel-module source trees. Their version numbers remain part of the
repository history; they do not establish ProcPrism feature, CLI, schema, or
binary compatibility. Do not select an artifact solely because it has the
highest historical tag number.

Inspect the tagged source tree and its release notes to identify the
implementation. Check the GitHub Releases page for ProcPrism artifacts instead
of inferring release availability from the historical tag list. Migration does
not renumber, delete, or replace existing tags/releases. New ProcPrism versions
are assigned by the current release workflow described in
[RELEASE.md](RELEASE.md).

## Support Boundary

The legacy kernel module is unsupported. Migration help is available through
the channels in [SUPPORT.md](SUPPORT.md); security reports for current
ProcPrism must use [SECURITY.md](../SECURITY.md).