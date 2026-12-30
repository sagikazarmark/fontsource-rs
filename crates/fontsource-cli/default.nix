{
  lib,
  rustPlatform,
  stdenv,
  pkg-config,
  aws-lc,
  target ? null,
  version,
}:

rustPlatform.buildRustPackage (
  {
    inherit version;
    pname = "fontsource-cli";
    src = lib.fileset.toSource {
      root = ../..;
      fileset = lib.fileset.unions [
        ../../Cargo.toml
        ../../Cargo.lock
        ../fontsource/Cargo.toml
        ../fontsource/src
        ./Cargo.toml
        ./src
      ];
    };
    cargoLock.lockFile = ../../Cargo.lock;
    env.CARGO_PROFILE_RELEASE_LTO = "thin";
    meta.mainProgram = "fontsource";
  }
  // (
    if target == null then
      {
        nativeBuildInputs = [ pkg-config ];
        buildInputs = [ aws-lc ];
      }
    else
      {
        inherit target;
        bin = "fontsource";
        # Cargo fingerprints the vendor path, which varies per build on Darwin.
        cacheDependencies = stdenv.buildPlatform.isLinux;
      }
  )
)
