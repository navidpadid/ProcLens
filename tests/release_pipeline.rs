#![cfg(target_os = "linux")]

#[allow(dead_code)]
#[path = "../build.rs"]
mod build_script;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run(command: &mut Command) -> Output {
    let output = command.output().expect("failed to run command");
    assert!(
        output.status.success(),
        "command failed: {command:?}\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn write_executable(path: &Path, contents: &str) {
    fs::write(path, contents).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

#[test]
fn release_tag_creation_fails_when_local_tag_exists() {
    let repo = TempDir::new().unwrap();
    run(Command::new("git").arg("init").arg("--quiet").current_dir(repo.path()));
    run(Command::new("git")
        .args(["config", "user.name", "ProcPrism Tests"])
        .current_dir(repo.path()));
    run(Command::new("git")
        .args(["config", "user.email", "procprism@example.invalid"])
        .current_dir(repo.path()));
    fs::write(repo.path().join("tracked"), "content\n").unwrap();
    run(Command::new("git").args(["add", "tracked"]).current_dir(repo.path()));
    run(Command::new("git").args(["commit", "--quiet", "-m", "initial"]).current_dir(repo.path()));
    run(Command::new("git").args(["tag", "v1.2.3"]).current_dir(repo.path()));

    let output = Command::new("bash")
        .arg(repo_root().join(".github/scripts/release/create-and-push-tag.sh"))
        .current_dir(repo.path())
        .env("TAG", "v1.2.3")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let message = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(message.contains("already exists locally"), "{message}");
}

#[test]
fn release_bundle_has_verified_archive_and_installer_validation() {
    let package = TempDir::new().unwrap();
    let root = package.path();
    for arch in ["amd64", "arm64", "amd64-musl"] {
        let binary_dir = root.join(format!("dist/artifacts/binaries-{arch}"));
        fs::create_dir_all(&binary_dir).unwrap();
        write_executable(&binary_dir.join("procprism"), "#!/bin/sh\necho 'procprism 1.2.3'\n");
    }
    let assets = root.join("dist/artifacts/assets");
    fs::create_dir_all(assets.join("man")).unwrap();
    for asset in
        ["procprism.bash", "_procprism", "procprism.fish", "procprism.elv", "_procprism.ps1"]
    {
        fs::write(assets.join(asset), format!("{asset}\n")).unwrap();
    }
    fs::write(assets.join("man/procprism.1"), ".TH procprism 1\n").unwrap();
    let sbom_dir = root.join("dist/artifacts/sbom");
    fs::create_dir_all(&sbom_dir).unwrap();
    fs::write(
        sbom_dir.join("procprism-sbom.cdx.json"),
        r#"{
  "bomFormat": "CycloneDX",
  "specVersion": "1.5",
  "metadata": {
    "component": {"name": "procprism", "version": "1.2.3"},
    "properties": [
      {"name": "procprism:release_tag", "value": "v1.2.3"},
      {"name": "procprism:source_sha", "value": "0123456789012345678901234567890123456789"}
    ]
  },
  "components": [{"name": "serde", "version": "1.0.0"}]
}"#,
    )
    .unwrap();
    fs::create_dir_all(root.join("schemas")).unwrap();
    fs::copy(
        repo_root().join("schemas/procprism-v1.schema.json"),
        root.join("schemas/procprism-v1.schema.json"),
    )
    .unwrap();
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::copy(repo_root().join("docs/CONTRACTS.md"), root.join("docs/CONTRACTS.md")).unwrap();
    fs::copy(repo_root().join("LICENSE"), root.join("LICENSE")).unwrap();
    let github_output = root.join("github-output");
    fs::write(&github_output, "").unwrap();

    let output = Command::new("bash")
        .arg(repo_root().join(".github/scripts/release/create-bundle-package.sh"))
        .current_dir(root)
        .env("RELEASE_TAG", "v1.2.3")
        .env("RELEASE_VERSION", "1.2.3")
        .env("GITHUB_OUTPUT", &github_output)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("Archive smoke test passed"));

    let outputs = fs::read_to_string(&github_output).unwrap();
    let archive = outputs
        .lines()
        .find_map(|line| line.strip_prefix("archive_path="))
        .map(|path| root.join(path))
        .expect("missing archive output");
    let checksum = outputs
        .lines()
        .find_map(|line| line.strip_prefix("checksum_path="))
        .map(|path| root.join(path))
        .expect("missing checksum output");
    assert!(archive.is_file());
    assert!(checksum.is_file());

    let checksum_name = checksum.file_name().unwrap();
    run(Command::new("sha256sum")
        .arg("-c")
        .arg(checksum_name)
        .current_dir(archive.parent().unwrap()));

    let extract = root.join("extract");
    fs::create_dir(&extract).unwrap();
    run(Command::new("tar").arg("-xzf").arg(&archive).arg("-C").arg(&extract));
    let package_dir = extract.join("procprism-v1.2.3-linux");
    for entry in [
        "amd64/procprism",
        "arm64/procprism",
        "amd64-musl/procprism",
        "completions/procprism.bash",
        "completions/_procprism",
        "man/procprism.1",
        "schemas/procprism-v1.schema.json",
        "docs/CONTRACTS.md",
        "sbom/procprism.cdx.json",
        "install.sh",
        "uninstall.sh",
        "README-QUICKSTART.md",
        "LICENSE",
        "SHA256SUMS",
    ] {
        assert!(package_dir.join(entry).is_file(), "missing {entry}");
    }
    let versioned_readme = fs::read_to_string(package_dir.join("README-QUICKSTART.md")).unwrap();
    assert!(versioned_readme.contains("Version: 1.2.3"));

    let missing_arch =
        Command::new("bash").arg(package_dir.join("install.sh")).arg("--arch").output().unwrap();
    assert!(!missing_arch.status.success());
    let missing_message = format!(
        "{}{}",
        String::from_utf8_lossy(&missing_arch.stdout),
        String::from_utf8_lossy(&missing_arch.stderr)
    );
    assert!(missing_message.contains("Error: --arch requires a value"), "{missing_message}");

    let help = run(Command::new("bash")
        .arg(package_dir.join("install.sh"))
        .args(["--arch", "amd64", "--help"]));
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: sudo ./install.sh"));

    let installer = fs::read_to_string(package_dir.join("install.sh")).unwrap();
    assert!(installer.contains("tmp=\"$(mktemp /usr/local/bin/.procprism.XXXXXX)\""));
    assert!(installer.contains("install -m 0755 \"$src_bin\" \"$tmp\""));
    assert!(installer.contains("mv -f \"$tmp\" \"$bin_dir/procprism\""));
    assert!(!installer.contains("install -m 0755 \"$src_bin\" /usr/local/bin/procprism"));
}

#[test]
fn e2e_uses_explicit_ca_bundle_build_branches() {
    let script = fs::read_to_string(repo_root().join("tests/e2e.sh")).unwrap();
    assert!(!script.contains("BUILD_ARGS"));
    assert!(script.contains(
        "docker build --build-arg CA_CERT=.ca-bundle.crt -f Dockerfile.e2e -t procprism-e2e ."
    ));
    assert!(script.contains("docker build -f Dockerfile.e2e -t procprism-e2e ."));
    run(Command::new("bash").arg("-n").arg(repo_root().join("tests/e2e.sh")));

    let dockerfile = fs::read_to_string(repo_root().join("Dockerfile.e2e")).unwrap();
    assert!(dockerfile.contains("cargo build --release --example test_multithread"));
    assert!(dockerfile.contains("target/release/examples/test_multithread"));
    assert!(!dockerfile.contains("cp target/release/test_multithread"));
}

#[test]
fn release_workflow_serializes_main_and_verifies_source() {
    let workflow = fs::read_to_string(repo_root().join(".github/workflows/release.yml")).unwrap();
    assert!(workflow.contains("group: release-${{ github.repository }}"));
    assert!(workflow.contains("cancel-in-progress: false"));
    assert!(workflow
        .contains("github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main'"));
    assert!(workflow.contains("source_sha: ${{ steps.source.outputs.sha }}"));
    assert!(workflow.contains("git merge-base --is-ancestor"));
    assert!(workflow.contains("is not on origin/main"));
    assert!(workflow.contains("ref: ${{ needs.prepare_release.outputs.source_sha }}"));
    assert!(workflow.contains("overwrite_files: false"));
    assert!(workflow.contains("fail_on_unmatched_files: true"));

    let build_job = workflow.split("build_binaries:").nth(1).unwrap();
    assert!(build_job.contains("- verify"));
    let publish_job = workflow.split("publish_release:").nth(1).unwrap();
    assert!(publish_job.contains("- verify"));
    assert!(workflow.contains("toolchain: 1.75.0"));
    assert!(workflow.contains("run: make test-msrv"));
    assert!(workflow.contains("run: make validate-schema"));
    assert!(workflow.contains("run: make package-check"));
    assert!(workflow.contains("x86_64-unknown-linux-musl"));
    assert!(workflow.contains("alpine:3.20@sha256:"));
    assert!(workflow.contains("actions/attest@"));
    assert!(workflow.contains("run: cargo publish --locked"));
    assert!(workflow.contains("dist/artifacts/packages-amd64/*.deb"));
    assert!(workflow.contains("dist/artifacts/packages-arm64/*.rpm"));
    assert!(workflow.contains("procprism.rb"));
    assert!(workflow.contains("procprism.SRCINFO"));
    assert!(workflow.contains("steps.recipes.outputs.source_archive"));
    assert!(workflow.contains("--predicate-type https://cyclonedx.org/bom"));
    assert!(!workflow.contains("--predicate-type https://cyclonedx.org/bom/v1.5"));
    assert!(workflow.contains("runner: ubuntu-22.04-arm"));
    assert!(workflow.contains("source_sha: ${{ needs.prepare_release.outputs.source_sha }}"));

    let packaging =
        fs::read_to_string(repo_root().join(".github/workflows/packaging.yml")).unwrap();
    assert!(packaging.contains("Exact source commit to build"));
    assert_eq!(packaging.matches("ref: ${{ inputs.source_sha || github.sha }}").count(), 5);

    let ci = fs::read_to_string(repo_root().join(".github/workflows/ci.yml")).unwrap();
    assert!(ci.contains("toolchain: 1.75.0"));
    assert!(ci.contains("run: make test-msrv"));
}

#[test]
fn workflows_pin_third_party_actions_to_full_commits() {
    for entry in fs::read_dir(repo_root().join(".github/workflows")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("yml") {
            continue;
        }
        let workflow = fs::read_to_string(&path).unwrap();
        for line in workflow.lines().filter(|line| line.trim_start().starts_with("uses:")) {
            let uses = line.trim_start().trim_start_matches("uses:").trim();
            if uses.starts_with("./") {
                continue;
            }
            let reference = uses
                .rsplit_once('@')
                .map(|(_, reference)| reference)
                .unwrap_or_else(|| panic!("action without a ref in {}: {line}", path.display()));
            let sha = reference.split_whitespace().next().unwrap();
            assert_eq!(sha.len(), 40, "unpinned action in {}: {line}", path.display());
            assert!(
                sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
                "non-SHA action ref in {}: {line}",
                path.display()
            );
        }
    }
}

#[test]
fn procprism_version_ignores_legacy_proc_lens_tags() {
    let repo = TempDir::new().unwrap();
    run(Command::new("git").arg("init").arg("--quiet").current_dir(repo.path()));
    run(Command::new("git")
        .args(["config", "user.name", "ProcPrism Tests"])
        .current_dir(repo.path()));
    run(Command::new("git")
        .args(["config", "user.email", "procprism@example.invalid"])
        .current_dir(repo.path()));
    fs::write(repo.path().join("Makefile"), "legacy\n").unwrap();
    run(Command::new("git").args(["add", "Makefile"]).current_dir(repo.path()));
    run(Command::new("git").args(["commit", "--quiet", "-m", "legacy"]).current_dir(repo.path()));
    run(Command::new("git").args(["tag", "v3.0.1"]).current_dir(repo.path()));
    fs::write(
        repo.path().join("Cargo.toml"),
        "[package]\nname = \"procprism\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    run(Command::new("git").args(["add", "Cargo.toml"]).current_dir(repo.path()));
    run(Command::new("git")
        .args(["commit", "--quiet", "-m", "userspace"])
        .current_dir(repo.path()));
    run(Command::new("git").args(["tag", "v0.1.0"]).current_dir(repo.path()));

    let output = repo.path().join("version-output");
    fs::write(&output, "").unwrap();
    run(Command::new("bash")
        .arg(repo_root().join(".github/scripts/release/get-current-version.sh"))
        .current_dir(repo.path())
        .env("GITHUB_OUTPUT", &output));
    let version = fs::read_to_string(output).unwrap();
    assert!(version.contains("tag=v0.1.0"), "{version}");
    assert!(version.contains("version=0.1.0"), "{version}");

    let valid = Command::new("bash")
        .arg(repo_root().join(".github/scripts/release/validate-release-version.sh"))
        .current_dir(repo.path())
        .env("RELEASE_VERSION", "0.1.0")
        .output()
        .unwrap();
    assert!(valid.status.success());
    let invalid = Command::new("bash")
        .arg(repo_root().join(".github/scripts/release/validate-release-version.sh"))
        .current_dir(repo.path())
        .env("RELEASE_VERSION", "3.0.2")
        .output()
        .unwrap();
    assert!(!invalid.status.success());
}

#[test]
fn source_archive_and_recipes_use_the_same_checksum() {
    let output_dir = TempDir::new().unwrap();
    let github_output = output_dir.path().join("github-output");
    let output = run(Command::new("bash")
        .arg(repo_root().join(".github/scripts/release/prepare-package-recipes.sh"))
        .current_dir(repo_root())
        .env("RELEASE_TAG", "v0.1.0")
        .env("RELEASE_VERSION", "0.1.0")
        .env("SOURCE_SHA", "HEAD")
        .env("GITHUB_REPOSITORY", "navidpadid/ProcLens")
        .env("GITHUB_OUTPUT", &github_output)
        .arg(output_dir.path()));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Created"));

    let source_archive = output_dir.path().join("procprism-v0.1.0-source.tar.gz");
    let recipe_dir = output_dir.path().join("package-recipes");
    assert!(source_archive.is_file());
    assert!(recipe_dir.join("homebrew/procprism.rb").is_file());
    assert!(recipe_dir.join("aur/PKGBUILD").is_file());
    assert!(recipe_dir.join("aur/.SRCINFO").is_file());
    assert!(recipe_dir.join("aur/procprism.SRCINFO").is_file());
    assert_eq!(
        fs::read(recipe_dir.join("aur/.SRCINFO")).unwrap(),
        fs::read(recipe_dir.join("aur/procprism.SRCINFO")).unwrap()
    );

    let listing = run(Command::new("tar").arg("-tzf").arg(&source_archive));
    let listing = String::from_utf8_lossy(&listing.stdout);
    assert!(listing.contains("ProcLens-0.1.0/Cargo.toml"));
    assert!(listing.contains("ProcLens-0.1.0/src/main.rs"));

    let checksum = run(Command::new("sha256sum").arg(&source_archive));
    let checksum = String::from_utf8_lossy(&checksum.stdout);
    let checksum = checksum.split_whitespace().next().unwrap();
    let source_url = "https://github.com/navidpadid/ProcLens/releases/download/v0.1.0/procprism-v0.1.0-source.tar.gz";
    let formula = fs::read_to_string(recipe_dir.join("homebrew/procprism.rb")).unwrap();
    assert!(formula.contains(source_url));
    assert!(formula.contains(checksum));
    let pkgbuild = fs::read_to_string(recipe_dir.join("aur/PKGBUILD")).unwrap();
    assert!(pkgbuild.contains(source_url));
    assert!(pkgbuild.contains(checksum));
    assert!(fs::read_to_string(github_output).unwrap().contains("procprism-v0.1.0-source.tar.gz"));
}

#[test]
fn version_normalization_strips_one_leading_v() {
    assert_eq!(build_script::normalize_version("v1.2.3"), "1.2.3");
    assert_eq!(build_script::normalize_version("1.2.3"), "1.2.3");
    assert_eq!(build_script::normalize_version("vv1.2.3"), "v1.2.3");
}

#[test]
fn makefile_targets_are_unmasked_and_ci_equivalent() {
    let makefile = fs::read_to_string(repo_root().join("Makefile")).unwrap();
    assert!(makefile.contains("check: format-check lint test"));
    assert!(makefile.contains("$(CARGO) fmt --all -- --check"));
    assert!(makefile.contains("$(CARGO) clippy --all-targets -- -D warnings"));
    assert!(makefile.contains("$(CARGO) test --all-targets"));
    assert!(makefile.contains("tmp=$$(mktemp /usr/local/bin/.procprism.XXXXXX)"));
    assert!(makefile.contains("mv -f \"$$tmp\" /usr/local/bin/procprism"));
    assert!(
        !makefile.contains("sudo install -m 755 $(BUILD_DIR)/procprism /usr/local/bin/procprism")
    );

    let run_target = makefile.split("run: build").nth(1).unwrap().split("\ntest:").next().unwrap();
    assert!(!run_target.contains("|| true"));
    let multithread_target = makefile
        .split("run-multithread: build build-multithread")
        .nth(1)
        .unwrap()
        .split("clean:")
        .next()
        .unwrap();
    assert!(!multithread_target.contains("|| true"));
}
