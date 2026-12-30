# fontsource-cli

[![crates.io](https://img.shields.io/crates/v/fontsource-cli?style=flat-square)](https://crates.io/crates/fontsource-cli)
[![Rust version](https://img.shields.io/crates/msrv/fontsource-cli?style=flat-square)](https://crates.io/crates/fontsource-cli)

**Search, download and sync version-locked Fontsource fonts from the command line.**

This package installs `fontsource`. See the [parent project](https://github.com/sagikazarmark/fontsource)
for the Rust library and example lockfile.

## Quick start

Install with Rust 1.91 or later and a C/C++ toolchain:

```bash
cargo install --locked fontsource-cli
```

For a prebuilt binary, download the archive for your platform from
[GitHub Releases](https://github.com/sagikazarmark/fontsource/releases),
extract it and put `fontsource` on your `PATH`.

Search the catalog and download files directly, without a manifest:

```bash
fontsource search "Roboto Mono" --variable --subsets latin-ext
fontsource search inter --json
fontsource info roboto
fontsource download roboto --weights 400,700 --format ttf
fontsource download inter --axis wght --output public/fonts
```

The last command writes variable Inter files to `public/fonts/`.
`--subsets`, `--weights` and `--styles` accept comma-separated values.

`search` finds candidates. `info ID` shows the available weights, styles,
subsets and license for one family. `info ID --json` includes the upstream
variant data and file URLs. To generate tab completions, run
`fontsource completions bash` (also `zsh`, `fish`, `elvish`, `powershell`).

## Reproducible project fonts

Put `fontsource.toml` in your project:

```toml
# Optional text to check on every sync:
coverage = "Árvíztűrő tükörfúrógép"

[[fonts]]
id = "roboto"
weights = [400, 700]
styles = ["normal", "italic"]
subsets = ["latin", "latin-ext"]
format = "ttf"

[[fonts]]
id = "inter"
axis = "wght"
```

For editor validation, associate [fonts.schema.json](https://github.com/sagikazarmark/fontsource/blob/main/schemas/fonts.schema.json)
with `fontsource.toml`, for example `#:schema ./schemas/fonts.schema.json` on the
first line when using a local copy with Taplo.

1. Run `fontsource sync`. Commit `fontsource.toml` and `fontsource.lock`; ignore `fonts/`.
2. Run `fontsource sync --locked` **before** the app build in CI. It checks the
   manifest and downloads missing files at their exact versions, verifying each
   SHA-256 without a catalog lookup. A partial selection, missing slice or
   duplicate file in the lock is an error. For example, Rust code in `src/main.rs`
   can now use `include_bytes!("../fonts/roboto-latin-400-normal.ttf")`.
3. Use `fontsource sync --offline` to require a matching lockfile and restore
   from existing files and the local cache only. Use `fontsource sync --update`
   to refresh promoted versions and review the lockfile diff.

Ordinary sync reuses unchanged entries. Add `version = "5.3.1"` to a selection
to pin it explicitly, even during updates. Defaults are `latin`, `normal`,
`400`, `woff2`. Static formats: `woff2`, `woff`, `ttf`. For variable WOFF2
use `axis` instead of `weights`. Each requested subset is a **separate file**;
load both Latin and Latin Extended for Hungarian text. Check the family's
license before bundling it; `search --json` includes its license identifier.

### Output settings

`sync` copies only font files into `fonts/` by default. To change the
destination or group files by family, put this before the first `[[fonts]]`:

```toml
[output]
dir = "public/fonts"
layout = "family"
```

`flat` (default) writes `roboto-latin-400-normal.ttf` directly under `dir`.
`family` writes `roboto/roboto-latin-400-normal.ttf`. CLI `--output` (`-o`)
and `--layout` override these settings for one invocation. `download` takes the
same flags but works without a manifest or lockfile.

`--manifest path/to/fontsource.toml` uses `path/to/fontsource.lock`. The configured `dir`
is relative to the manifest; CLI paths are relative to the working directory.
Changing output settings does not change the lockfile. Sync leaves unlisted
files alone. When migrating from `[export]`, rename it to `[output]` and
remove `css` and `licenses`. Use `metadata` to handle those in a build script.

### Build integration with `metadata`

`fontsource metadata` resolves the project and prints a JSON document without
writing to the output directory. It works independently of `sync`, sharing
the same cache, `fontsource.lock`, `--locked`, `--offline` and `--update` semantics.
Run either command once without `--locked` to create the lockfile or add
missing license checksums. Both cache and verify the exact package licenses.
`--npm-base-url` overrides the jsDelivr npm root.

Use [jq](https://jqlang.org/) to copy the selected Roboto fonts and
collect the licenses for those packages:

```bash
fontsource metadata --locked > fonts.json
jq -e '.schemaVersion == 1' fonts.json > /dev/null
mkdir -p public/fonts
jq -r '.families[] | select(.id == "roboto") | .packages[].variants[].subsets[].files[].path' fonts.json |
  while IFS= read -r path; do cp "$path" public/fonts/; done
jq -r '.families[] | select(.id == "roboto") | .packages[].license.path' fonts.json |
  while IFS= read -r path; do cat "$path"; printf "\n\n"; done > public/fonts/LICENSES.txt
```

The [metadata JSON Schema](https://github.com/sagikazarmark/fontsource/blob/main/schemas/metadata.schema.json) describes the
camelCase output. Version 1 groups the selected resources as follows:

- `families[]`: family ID (`id`), display name (`family`) and `packages`.
- `packages[]`: npm `name`, `version`, `variable`, `license` and `variants`.
  The license contains the original file's `path`, `sha256` and a best-effort
  `id` (`null` for unrecognized license headings).
- `variants[]`: `style`, static `weight` or variable `axis`, available `axes`
  with numeric `min`, `default`, `max`, and `subsets`.
- `subsets[]`: `name`, `unicodeRange`, `files` and, for v6, `sliceIndex`.
  A subset can span several slices. Each file has `format`, `path` and `sha256`.

Paths are absolute and refer to raw, directly readable cache files. Treat them
as read-only. Generate metadata at build time; commit the portable lockfile
instead of the machine-specific JSON. To build CSS, use the family, variant and
subset descriptors with the public URLs chosen by your build script.

### Managing a project

```bash
fontsource add roboto --subsets latin,latin-ext --weights 400,700 --format ttf
fontsource add inter --axis wght
fontsource sync
fontsource outdated
fontsource update roboto
fontsource sync --locked
fontsource remove inter
fontsource sync
```

`add` checks unpinned selections against the catalog before editing, creating
the manifest if needed. Explicit versions and `add --offline` use local
validation only. `remove` removes all selections for the given ID.

`outdated` shows differences from promoted versions, including explicit pins.
`update` refreshes the lock and cache without copying output. `update ID`
limits the refresh to that family and requires an up-to-date manifest/lock
pair. Both respect explicit version pins. Run `sync --locked` afterwards to
copy the new files, or use `sync --update` for a full refresh and copy.

`cache dir` prints the absolute cache location. `cache clean` removes cached
fonts, licenses and indices, leaving project output and lockfiles in place.
After cleaning, run `metadata --locked` online to repopulate all cache paths
before an offline build. All commands accept `--cache-dir PATH`.

### Coverage

```bash
fontsource coverage --language hu --family roboto
fontsource coverage --text "Árvíztűrő tükörfúrógép"
fontsource coverage --file translations.txt --output public/fonts
```

`coverage` checks the locked local font files, combining their Unicode character
maps as a fallback set. `--family` limits the check to one ID. Missing code
points are printed with their Unicode values and cause a nonzero exit.
`--language` supports `en` and `hu`; arbitrary text can be supplied as UTF-8.
This tests code point mappings, not shaping or ligatures. The CLI uses the
native WOFF/WOFF2 decoders (a C/C++ toolchain is needed to build it).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
