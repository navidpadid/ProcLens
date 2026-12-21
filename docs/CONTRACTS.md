# Public Contracts

This document defines the interfaces ProcPrism consumers may rely on. The Rust
library modules are implementation details and are not a stable API. The
contracts apply to the `procprism` command and its one-shot output.

## Compatibility Rules

- The current JSON contract is `schema_version: 1`, described by
  [`schemas/procprism-v1.schema.json`](../schemas/procprism-v1.schema.json).
- A schema version changes only for an incompatible JSON change. Adding an
  optional field is backward-compatible; removing a field, changing its meaning
  or type, changing scope, or converting `null` to zero is not.
- The last supported schema remains documented for at least one minor release
  after a replacement. A breaking change requires a major ProcPrism release.
- Text and compact output are intended for people and shell use. Their stable
  fields are documented below, but JSON is the recommended machine interface.
- Missing or inconsistent sources remain `null`, `N/A`, `partial`, or
  `unavailable`, with validity fields where available. They are never silently
  replaced with healthy zero values.

## Command and Exit Codes

```text
procprism [OPTIONS] [PID]
```

With no `PID` and a terminal, ProcPrism starts the interactive chooser. With no
`PID` outside a terminal, it retains the manual PID prompt behavior. `PID` must
be a positive decimal process identifier.

| Code | Meaning |
|------|---------|
| `0` | Requested output was written, help/version was requested, or configuration was saved without a PID. |
| `1` | Runtime/capture failure: invalid PID text, inaccessible or missing target process, serialization failure, live-mode failure, or configuration save failure. |
| `2` | Command-line syntax or validation failure, including unknown arguments and invalid section names. |

Diagnostics go to stderr with an `error:` prefix and, where useful, a `hint:`
line. `--json` writes only the JSON document to stdout on success; diagnostics
are not embedded in successful JSON. Piping or closing stdout is handled with
the platform `SIGPIPE` default.

## Options and Sections

- `--section SECTION`, `-s SECTION`: repeat or comma-separate `all`, `process`,
  `memory`, `network`, `io`, `threads`, and `cgroup`.
- `--compact`: print stable `key: value` text.
- `--json`: print the versioned JSON document.
- `--theme dark|light|mono`, `--ascii`, `--no-ascii`: control presentation.
- `--config PATH`: select a configuration file.
- `--save-config`: persist the effective theme and ASCII settings.
- `--help`, `--version`: print to stdout and exit zero.

Section selection follows these rules:

- Full one-shot output includes process, memory, network, I/O, threads, cgroup,
  and system sections.
- JSON full output wraps process fields as `process`, memory as `memory`, network
  as `network`, I/O as `io`, threads as `threads`, cgroup as `cgroup`, and host
  data as `system`. `process`, `process_extra`, and `fd_inventory` are separate
  process-scoped groups.
- `--section process` also selects `process_extra` and `fd_inventory` in JSON.
- `--section cgroup` selects only cgroup-scoped data plus document metadata.
- `system` is selected by full output or `--section all`; host metrics are not
  substituted for cgroup metrics.
- An empty JSON section is not synthesized when its source is absent. The
  selected group retains its own availability/error fields.

## Scope Labels

| Scope | Meaning |
|-------|---------|
| `process` | The target PID's own procfs data. |
| `cgroup` | Limits, counters, throttling, and PSI for the target cgroup v2. |
| `network_namespace` | Socket inventory and counters for the target network namespace. |
| `host` | Host-wide CPU, memory, load, VM, and PSI data. |

A container can therefore show process-scoped memory, cgroup-scoped memory
limits, network-namespace socket counters, and host CPU data in one document
without treating them as interchangeable.

## Configuration Contract

Configuration precedence is CLI flags, then `PROCPRISM_THEME` and
`PROCPRISM_ASCII`, then the config file, then dark Unicode defaults.
`--config PATH` takes precedence over `PROCPRISM_CONFIG`,
`$XDG_CONFIG_HOME/procprism/config`, and
`~/.config/procprism/config`. Unknown or malformed config entries are ignored
without preventing inspection. `--save-config` writes only the effective theme
and ASCII setting.

`PROCPRISM_PROC_DIR` relocates procfs reads for deterministic fixtures. When it
is set, `PROCPRISM_CGROUP_DIR` is required for cgroup reads so tests cannot
accidentally combine a fake process with host cgroups.

## JSON Validation

Use a JSON Schema draft 2020-12 validator. From a source checkout, the
canonical check validates a fresh one-shot document against the current Linux
process:

```bash
make validate-schema
```

To validate a saved document, install an Ajv 8 validator and use the
repository's draft 2020-12 wrapper:

```bash
procprism --json 123 > snapshot.json
work="$(mktemp -d)"
npm install --ignore-scripts --no-audit --no-fund --prefix "$work" \
  ajv@8.20.0 ajv-formats@3.0.1
NODE_PATH="$work/node_modules" node .github/scripts/validate-schema.cjs \
  schemas/procprism-v1.schema.json snapshot.json
```

The release workflow runs the same validation against a current Linux process
and the Rust contract tests compare schema-covered keys with emitted keys.

## Deprecation Policy

1. Announce a planned removal in `CHANGELOG.md` and the affected documentation.
2. Keep the old and new behavior available for at least one minor release when
   practical, with a warning on stderr for CLI deprecation.
3. Remove the old behavior only in the next major release.
4. Update the schema version, support matrix, migration guide, and compatibility
   tests in the same change.

Changes that require a major release include removing or renaming a section,
changing a scope label, changing a JSON value type or meaning, changing exit-code
semantics, or making a currently optional source mandatory for a successful
capture.