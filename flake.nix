{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  nixConfig = {
    extra-substituters = [ "https://sagikazarmark.cachix.org" ];
    extra-trusted-public-keys = [
      "sagikazarmark.cachix.org-1:1glSvkErhHaIMS4TwsiBJEmRT7Agk4IECVhzdvn8Ltg="
    ];
  };

  outputs =
    { nixpkgs, ... }:
    let
      inherit (nixpkgs) lib;
      inherit ((lib.importTOML ./Cargo.toml).workspace.package) version;

      systems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];

      forEachSystem = f: lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      mkFontsource = pkgs: pkgs.callPackage ./crates/fontsource-cli { inherit version; };
      fetchFonts = import ./nix/fetch-fonts.nix { inherit lib mkFontsource; };
    in
    {
      lib.fetchFonts = fetchFonts;

      overlays.default = final: _prev: {
        fontsource = mkFontsource final;
      };

      packages = forEachSystem (pkgs: rec {
        default = fontsource;
        fontsource = mkFontsource pkgs;
      });

      checks = forEachSystem (pkgs: {
        fonts = fetchFonts {
          inherit pkgs;
          manifest = ./fontsource.toml;
        };
      });
    };
}
