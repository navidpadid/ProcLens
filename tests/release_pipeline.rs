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
    for arch in ["amd64", "arm64"] {
        let binary_dir = root.join(format!("dist/artifacts/binaries-{arch}"));
        fs::create_dir_all(&binary_dir).unwrap();
        write_executable(&binary_dir.join("procprism"), "#!/bin/sh\necho 'procprism 1.2.3'\n");
    }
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
        "install.sh",
        "uninstall.sh",
        "README-QUICKSTART.md",
        "LICENSE",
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
    assert!(installer.contains("mv -f \"$tmp\" /usr/local/bin/procprism"));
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
}

#[test]
fn release_workflow_serializes_main_and_verifies_source() {
    let workflow = fs::read_to_string(repo_root().join(".github/workflows/release.yml")).unwrap();
    assert!(workflow.contains("group: release-${{ github.repository }}"));
    assert!(workflow.contains("cancel-in-progress: false"));
    assert!(workflow
        .contains("github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main'"));
    assert!(workflow.contains("source_sha: ${{ steps.source.outputs.sha }}"));
    assert!(workflow.contains("ref: ${{ needs.prepare_release.outputs.source_sha }}"));
    assert!(workflow.contains("overwrite_files: false"));
    assert!(workflow.contains("fail_on_unmatched_files: true"));

    let build_job = workflow.split("build_binaries:").nth(1).unwrap();
    assert!(build_job.contains("- verify"));
    let publish_job = workflow.split("publish_release:").nth(1).unwrap();
    assert!(publish_job.contains("- verify"));
    assert!(workflow.contains("uses: dtolnay/rust-toolchain@1.75.0"));
    assert!(workflow.contains("run: make test-msrv"));

    let ci = fs::read_to_string(repo_root().join(".github/workflows/ci.yml")).unwrap();
    assert!(ci.contains("uses: dtolnay/rust-toolchain@1.75.0"));
    assert!(ci.contains("run: make test-msrv"));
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
