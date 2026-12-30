{
  config,
  inputs,
  lib,
  pkgs,
  ...
}:

let
  inherit (inputs.fontsource.packages.${pkgs.stdenv.hostPlatform.system}) fontsource;
  portableRustPlatform = inputs.portable-rust.lib.makePortableRustPlatform {
    inherit pkgs;
    rustToolchain = config.languages.rust.toolchainPackage.override { extensions = [ ]; };
  };
  releaseTargets = with inputs.portable-rust.lib.targets; [
    aarch64-darwin
    aarch64-linux-glibc
    x86_64-linux-glibc
    x86_64-linux-musl
  ];
in
{
  dotenv.enable = true;

  cachix.pull = [ "sagikazarmark-ci" ];

  packages = with pkgs; [
    just
    jq
    curl
    actionlint
    cargo-audit
    cargo-deny
    cargo-release
    cargo-watch
  ];

  languages.rust = {
    enable = true;
    toolchainFile = ./rust-toolchain.toml;
    lld.enable = true;
  };

  outputs.release = inputs.extras.lib.mkReleaseArtifacts pkgs {
    inherit (fontsource) version;
    name = fontsource.pname;
    binaries = lib.genAttrs' releaseTargets (target: {
      name = target.rustTarget;
      value = fontsource.override {
        rustPlatform = portableRustPlatform;
        inherit target;
      };
    });
    archive.extraFiles = {
      LICENSE-APACHE = ./LICENSE-APACHE;
      LICENSE-MIT = ./LICENSE-MIT;
      "README.md" = ./crates/fontsource-cli/README.md;
    };
  };
}
