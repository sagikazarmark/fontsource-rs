{ lib, mkFontsource }:
{
  pkgs,
  manifest,
  lockFile ? dirOf manifest + "/${lib.removeSuffix ".toml" (baseNameOf manifest)}.lock",
  name ? "fontsource-fonts",
}:
let
  lock = lib.importTOML lockFile;
  api = "https://api.fontsource.org";

  # Match the CLI's cache: raw files by digest and a binary digest per URL.
  cacheFile =
    {
      url,
      sha256,
      filename,
      key ? url,
    }:
    let
      src = pkgs.fetchurl {
        inherit url sha256;
        name = filename;
      };
    in
    assert lib.assertMsg (builtins.match "[0-9a-f]{64}" sha256 != null) "Invalid SHA-256 for ${url}";
    assert lib.assertMsg (
      builtins.match "[a-zA-Z0-9][a-zA-Z0-9._-]*" filename != null
    ) "Invalid fontsource filename";
    ''
      mkdir -p cache/files/${sha256}
      ln -sf ${src} cache/files/${sha256}/${filename}
      echo ${sha256} | xxd -r -p > cache/${builtins.hashString "sha256" key}
    '';

  cacheFont =
    file:
    let
      tag = "${file.id}${lib.optionalString file.variable ":vf"}@${file.version}";
      path = "/fonts/${tag}/${file.file}";
    in
    cacheFile {
      inherit (file) sha256;
      url = api + path;
      # The CLI's URL type includes a trailing slash on a bare origin.
      key = "${api}/${path}";
      filename = "${file.id}-${file.file}";
    };

  cacheLicense =
    font:
    let
      file = builtins.head font.files;
      scope = if file.variable then "@fontsource-variable" else "@fontsource";
    in
    cacheFile {
      url = "https://cdn.jsdelivr.net/npm/${scope}/${file.id}@${file.version}/LICENSE";
      sha256 = font.license_sha256 or (throw "Missing license checksum; run fontsource sync");
      filename = "LICENSE";
    };
in
assert lib.assertMsg (lock.version == 1) "Unsupported fontsource lockfile version";
pkgs.runCommand name
  {
    nativeBuildInputs = [
      (mkFontsource pkgs.buildPackages)
      pkgs.buildPackages.xxd
    ];
  }
  ''
    cp ${manifest} fontsource.toml
    cp ${lockFile} fontsource.lock
    ${lib.concatMapStrings (
      font: cacheLicense font + lib.concatMapStrings cacheFont font.files
    ) lock.fonts}
    mkdir -p "$out"
    fontsource sync --offline --cache-dir "$PWD/cache" --output "$out"
  ''
