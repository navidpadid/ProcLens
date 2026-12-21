# Security Policy

ProcPrism is a local, pure-userspace Linux process inspector. Its security model
assumes that process-controlled data, procfs contents, netlink responses, and
shared diagnostic output may be hostile. See the
[threat model](docs/THREAT_MODEL.md) for trust boundaries and mitigations.

## Supported Versions

The Cargo package currently identifies the ProcPrism source line as `0.1.x`.
Historical repository tags include the legacy ProcLens kernel-module project;
a high historical tag number does not make that code a supported ProcPrism
release. Check the [GitHub Releases page](https://github.com/navidpadid/ProcLens/releases)
for published ProcPrism versions and assets.

| Version or branch | Security support |
|-------------------|------------------|
| ProcPrism `0.1.x` source line | Supported while it remains the current source line |
| ProcPrism `main` branch | Fixes land here first; suitable for validation before release |
| Current published ProcPrism release | Supported when identified as current on the Releases page |
| Older ProcPrism release lines | Not supported unless explicitly listed above |
| Legacy ProcLens kernel-module tags | Not supported; migrate to ProcPrism userspace |

Security fixes are not guaranteed to be backported. Users may be asked to
reproduce an issue on the current release or `main` before a fix is accepted.

## Reporting a Vulnerability

**Do not report suspected vulnerabilities in a public issue, pull request, or
discussion.** Use GitHub's private vulnerability-reporting form:

<https://github.com/navidpadid/ProcLens/security/advisories/new>

This is the only documented private reporting channel. Include as much of the
following as is safely available:

- Affected ProcPrism version, commit, or release asset.
- Linux distribution, kernel, architecture, WSL/container context, and whether
  elevated privileges were used.
- A minimal reproduction or proof of concept.
- Expected and observed behavior, including any terminal, parser, or permission
  impact.
- Relevant logs or fixtures with secrets and unrelated process/network data
  removed.
- Any suggested mitigation or upstream advisory, if known.

Do not include live credentials, private keys, unsanitized command lines, or
data belonging to other users or organizations.

## Response Expectations

Maintainers handle reports on a best-effort basis. They will try to acknowledge
the report, assess its impact, and provide status updates as the investigation
progresses. **There is no guaranteed response, fix, or disclosure SLA.**
Timing depends on severity, exploitability, report quality, and maintainer
availability.

Please allow a reasonable opportunity to investigate before public disclosure.
Disclosure timing and credit are coordinated privately and case by case. If a
report is not security-relevant, maintainers may ask the reporter to open a
public bug with sensitive details removed.

## Scope

In scope are the current ProcPrism userspace source, its parsers and terminal
handling, local privilege or permission boundaries, and the repository's build
and release process. Third-party dependency vulnerabilities may also be
reported privately when they affect ProcPrism; upstream projects may need to be
involved.

The legacy ProcLens kernel module is not supported. General correctness bugs,
feature requests, and unsupported-platform questions should use the normal
support channels in [docs/SUPPORT.md](docs/SUPPORT.md).