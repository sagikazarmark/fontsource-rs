set default-list
set ignore-comments

ci: fmt clippy doc test build check-wasm check-generated check-workflows audit deny

build:
    cargo build --workspace --all-targets --locked

fmt:
    cargo fmt --all --check

clippy:
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --locked --no-deps
    RUSTDOCFLAGS="-D warnings" cargo doc -p fontsource --all-features --locked --no-deps --target wasm32-unknown-unknown

audit:
    cargo audit

deny:
    cargo deny --locked check

test:
    cargo test --workspace --all-features --locked
    cargo test -p fontsource --locked --no-default-features --test tower
    cargo check -p fontsource --locked --no-default-features --features project

test-live:
    cargo test -p fontsource --locked --test live -- --ignored
    cargo test -p fontsource-cli --locked --test sync -- --ignored live_metadata

check-wasm:
    cargo check --locked -p fontsource --target wasm32-unknown-unknown
    cargo check --locked -p fontsource --target wasm32-unknown-unknown --no-default-features --example worker

check-schemas:
    cargo test -p fontsource-cli --locked --test sync schema

check-workflows:
    actionlint .github/workflows/*.yaml

package:
    cargo package --locked --workspace

[positional-arguments]
run *args:
    cargo run -q --locked -p fontsource-cli -- "$@"

# Generate private wire types without compiling a client or patching Rust.
[private]
generator:
    cargo install --quiet --locked --debug --root target/tools oas3-gen --version '=0.29.0'
    jq -f openapi/prepare.jq openapi/openapi.json > target/openapi.json
    target/tools/bin/oas3-gen generate types --all-schemas --no-ordered-collections --no-helpers -i target/openapi.json -o target/fontsource-types.rs

generate: generator
    cp target/fontsource-types.rs crates/fontsource/src/api/types.rs

check-generated: generator
    diff -u crates/fontsource/src/api/types.rs target/fontsource-types.rs
