## Summary

Describe the user-facing change and the affected interface or collector.

## Validation

List the commands you ran, for example `make format-check`, `make lint`,
`make test`, focused PTY/integration tests, `make e2e`, or package checks.

## Compatibility and Safety

- [ ] CLI, JSON schema/version, scope labels, exit codes, and output contracts
      are preserved or explicitly documented.
- [ ] Missing or inconsistent sources remain `N/A`, `partial`, or `unavailable`;
      no metric is fabricated.
- [ ] Collection and history remain bounded, and process-controlled text stays
      escaped and safe for terminal output.
- [ ] Documentation and `CHANGELOG.md` are updated for user-facing changes.
- [ ] Output shared in this PR is sanitized and contains no credentials, private
      paths, or unrelated process/network data.

Maintainers apply exactly one release label (`release:major`, `release:minor`,
`release:patch`) or `not-a-release` when merging.