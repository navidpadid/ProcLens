{ lib, rustPlatform, git, groff }:
rustPlatform.buildRustPackage {
  pname = "procprism";
  version = (builtins.fromTOML (builtins.readFile ../../Cargo.toml)).package.version;

  src = lib.cleanSourceWith {
    src = ../..;
    filter = path: type:
      let name = baseNameOf path; in
      !(type == "directory" && (name == ".git" || name == "target" || name == "build" || name == "dist"));
  };

  cargoLock.lockFile = ../../Cargo.lock;

  nativeBuildInputs = [ git groff ];
  doCheck = false;

  postBuild = ''
    cargo run --offline --quiet --features asset-gen \
      --example generate_assets -- "$NIX_BUILD_TOP/procprism-assets"
  '';

  postInstall = ''
    install -Dm644 "$NIX_BUILD_TOP/procprism-assets/man/procprism.1" \
      "$out/share/man/man1/procprism.1"
    install -Dm644 "$NIX_BUILD_TOP/procprism-assets/procprism.bash" \
      "$out/share/bash-completion/completions/procprism"
    install -Dm644 "$NIX_BUILD_TOP/procprism-assets/_procprism" \
      "$out/share/zsh/site-functions/_procprism"
    install -Dm644 "$NIX_BUILD_TOP/procprism-assets/procprism.fish" \
      "$out/share/fish/vendor_completions.d/procprism.fish"
    install -Dm644 schemas/procprism-v1.schema.json \
      "$out/share/procprism/schemas/procprism-v1.schema.json"
  '';

  meta = with lib; {
    description = "Pure userspace Linux process inspector";
    homepage = "https://github.com/navidpadid/ProcLens";
    license = licenses.mit;
    mainProgram = "procprism";
    platforms = platforms.linux;
  };
}
