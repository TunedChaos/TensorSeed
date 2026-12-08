# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright 2026 Tuned Chaos
#
# Task runner for Tensorseed (https://just.systems).
#
# Cross compilation uses cargo-zigbuild, which uses Zig as the C compiler and
# linker for every target, so one Linux (or macOS) host can build Linux and
# Windows binaries without system cross toolchains:
#
#   cargo install --locked just cargo-zigbuild
#   pip install ziglang            # or install zig 0.13+ from ziglang.org
#   just targets                   # rustup target add for every dist target
#   just dist                      # binaries, source archives, packages, and SHA256SUMS in dist/
#   just dist-src [ref]            # tensorseed-<version>-src.tar.gz and .zip from <ref>
#   just dist-packages             # .deb and .rpm from the musl binaries (needs nfpm)
#
# On Windows, run the recipes from Git Bash (shebang recipes need bash), or
# skip just entirely and build natively with MSVC: `cargo build --release`.
# See CONTRIBUTING.md.

set shell := ["bash", "-euo", "pipefail", "-c"]
set windows-shell := ["bash", "-euo", "pipefail", "-c"]

# Release targets. x86_64-unknown-linux-gnu gets a glibc floor through the
# zigbuild suffix (`.2.17`), so the binary runs on any glibc 2.17+ system.
linux_targets := "x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-unknown-linux-gnu.2.17"
windows_targets := "x86_64-pc-windows-gnu aarch64-pc-windows-gnullvm"
dist_targets := linux_targets + " " + windows_targets

package := "tensorseed-cli"
bin := "tensorseed"
version := `sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1`
dist_dir := "dist"
# Guides and references shipped in docs/ of every release archive.
dist_docs := "docs/RUN-A-MIRROR.md docs/PUBLISH-A-CATALOG.md docs/SELL-INFERENCE.md docs/INTEGRATE-A-MARKETPLACE.md docs/SPEC.md docs/CHIA-RUNBOOK.md docs/M0-TORRENT-SPIKE.md docs/MILESTONES.md docs/RELEASING.md docs/TIMESTAMPS.md"

# With Rust 1.100 and Zig as the linker, aarch64-pc-windows-gnullvm fails to
# link crc-fast's dylib on missing _Unwind_* symbols. Zig ships libunwind for
# this target, so ask for it explicitly. No other target uses this variable.
export CARGO_TARGET_AARCH64_PC_WINDOWS_GNULLVM_RUSTFLAGS := "-C link-arg=-lunwind"

# List recipes.
default:
    @just --list --unsorted

# Install the Rust standard library for every dist target (rustup).
targets:
    rustup target add {{ replace_regex(dist_targets, '\.2\.[0-9]+', '') }}

# Print the dist targets.
list-targets:
    @for t in {{ dist_targets }}; do echo "$t"; done

# Build the release binary for one target with cargo-zigbuild (e.g. `just build x86_64-pc-windows-gnu`).
build target:
    cargo zigbuild --locked --profile dist -p {{ package }} --target {{ target }}

# Build the release binary for the host with plain cargo (no zig needed).
build-native:
    cargo build --locked --release -p {{ package }}

# Generate shell completions and man pages into target/shell-docs (used by dist).
generate-docs:
    #!/usr/bin/env bash
    set -euo pipefail
    bin="target/release/{{ bin }}"
    if [ ! -x "$bin" ]; then
        just build-native
    fi
    rm -rf target/shell-docs
    "$bin" generate-docs target/shell-docs
    echo "wrote target/shell-docs"

# Build every dist target, stripped, and package them into dist/ with SHA256SUMS.
dist: (clean-dist)
    #!/usr/bin/env bash
    set -euo pipefail
    just generate-docs
    mkdir -p {{ dist_dir }}
    for t in {{ dist_targets }}; do
        just build "$t"
        triple="${t%%.2.*}"                       # drop the glibc suffix
        name="{{ bin }}-{{ version }}-${triple}"
        stage="{{ dist_dir }}/${name}"
        mkdir -p "$stage"
        case "$triple" in
            *windows*) exe="{{ bin }}.exe" ;;
            *)         exe="{{ bin }}" ;;
        esac
        cp "target/${triple}/dist/${exe}" "$stage/"
        cp LICENSE README.md RELEASE-KEY.md CHANGELOG.md CONTRIBUTING.md SECURITY.md "$stage/"
        mkdir -p "$stage/docs/plans" "$stage/config" "$stage/completions" "$stage/man"
        cp {{ dist_docs }} "$stage/docs/"
        cp docs/plans/verified-serving.md "$stage/docs/plans/"
        cp config/tensorseed.example.toml config/mirrors.example.toml "$stage/config/"
        cp -a target/shell-docs/completions/. "$stage/completions/"
        cp -a target/shell-docs/man/. "$stage/man/"
        # Every relative link in the shipped docs must resolve (the Windows
        # zip has no contrib/systemd; spikes/ is source only).
        case "$triple" in
            *windows*) python3 scripts/check-doc-links.py "$stage" --scan docs --allow-missing spikes/ --allow-missing contrib/ ;;
            *)         mkdir -p "$stage/contrib"; cp -r contrib/systemd "$stage/contrib/"
                       python3 scripts/check-doc-links.py "$stage" --scan docs --allow-missing spikes/ ;;
        esac
        case "$triple" in
            *windows*) (cd {{ dist_dir }} && python3 -c 'import sys, zipfile, pathlib
    root = pathlib.Path(sys.argv[1])
    with zipfile.ZipFile(sys.argv[2], "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for p in sorted(root.rglob("*")):
            z.write(p, p.as_posix())' "$name" "${name}.zip") ;;
            *) tar -C {{ dist_dir }} --owner=0 --group=0 --numeric-owner -czf "{{ dist_dir }}/${name}.tar.gz" "$name" ;;
        esac
        rm -rf "$stage"
    done
    just dist-src
    just dist-packages
    (cd {{ dist_dir }} && sha256sum {{ bin }}-* {{ bin }}_*.deb > SHA256SUMS && cat SHA256SUMS)

# Writes dist/tensorseed-<version>-src.tar.gz and .zip with prefix tensorseed-<version>/.
# `just dist` runs this before writing SHA256SUMS.
# Source archives from <ref> (default: tag on HEAD, or HEAD) via git archive.
dist-src ref="":
    #!/usr/bin/env bash
    set -euo pipefail
    ref="{{ ref }}"
    if [ -z "$ref" ]; then
        ref="$(git describe --tags --exact-match HEAD 2>/dev/null || git rev-parse HEAD)"
    fi
    prefix="{{ bin }}-{{ version }}"
    out="{{ dist_dir }}/${prefix}-src"
    mkdir -p {{ dist_dir }}
    git archive --format=tar.gz --prefix="${prefix}/" -o "${out}.tar.gz" "$ref"
    git archive --format=zip --prefix="${prefix}/" -o "${out}.zip" "$ref"
    echo "wrote ${out}.tar.gz and ${out}.zip from ${ref}"


# Build .deb and .rpm for x86_64 and aarch64 from the static musl binaries.
# Does not wipe dist/ (so a signed SHA256SUMS from a previous release is kept).
# `just dist` runs this before writing SHA256SUMS. Requires nfpm:
# https://github.com/goreleaser/nfpm
dist-packages:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v nfpm >/dev/null || { echo "nfpm is not installed (https://github.com/goreleaser/nfpm)" >&2; exit 1; }
    just generate-docs
    mkdir -p {{ dist_dir }}
    version="{{ version }}"
    for triple in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
        bin="target/${triple}/dist/{{ bin }}"
        if [ ! -x "$bin" ]; then
            just build "$triple"
        fi
        case "$triple" in
            x86_64-*) arch=amd64 ;;
            aarch64-*) arch=arm64 ;;
            *) echo "unexpected target $triple" >&2; exit 1 ;;
        esac
        export TENSORSEED_VERSION="$version"
        export TENSORSEED_ARCH="$arch"
        export TENSORSEED_BIN="$bin"
        cfg="$(mktemp)"
        python3 contrib/nfpm/expand-config.py contrib/nfpm/nfpm.yaml "$cfg"
        nfpm package --config "$cfg" --packager deb --target {{ dist_dir }}/
        nfpm package --config "$cfg" --packager rpm --target {{ dist_dir }}/
        rm -f "$cfg"
    done
    ls -l {{ dist_dir }}/{{ bin }}_*.deb {{ dist_dir }}/{{ bin }}-*.rpm

# Key id of the catalog publisher key. Release signing must never use it.
catalog_key_id := "CE1E0E3D543DFFB8"

# Create the offline release signing key pair in <dir> (minisign; prompts for a passphrase). See RELEASE-KEY.md.
release-keygen dir:
    #!/usr/bin/env bash
    set -euo pipefail
    command -v minisign >/dev/null || { echo "minisign is not installed (https://jedisct1.github.io/minisign/)" >&2; exit 1; }
    dir="{{ dir }}"
    sk="$dir/tensorseed-release.key"
    pk="$dir/tensorseed-release.pub"
    for f in "$sk" "$pk"; do
        if [ -e "$f" ]; then echo "refusing to overwrite $f" >&2; exit 1; fi
    done
    mkdir -p "$dir"
    chmod 700 "$dir" 2>/dev/null || true
    umask 077
    echo "Creating the Tensorseed release key. minisign asks for a passphrase:"
    echo "use a long random one and store it in your password manager."
    minisign -G -s "$sk" -p "$pk" -c "tensorseed release key"
    chmod 600 "$sk"
    chmod 644 "$pk"
    echo
    echo "Secret key: $sk (encrypted, mode 600). Keep it offline; never copy it to a server or CI."
    echo "Public key: $pk"
    echo
    sed -n 2p "$pk"
    echo
    echo "Next steps:"
    echo "  1. Back up $sk and the passphrase separately (see RELEASE-KEY.md)."
    echo "  2. Publish the public key line above in README.md, docs/RUN-A-MIRROR.md and RELEASE-KEY.md."
    echo "  3. Sign a release: just dist && just sign $sk"

# Sign dist/SHA256SUMS with the offline RELEASE key (never the catalog key).
# The key path is only passed through; it is never stored.
# Pass the path, or set TENSORSEED_RELEASE_KEY (default: $HOME/.tensorseed-release/tensorseed-release.key).
sign release_key="":
    #!/usr/bin/env bash
    set -euo pipefail
    key="{{ release_key }}"
    if [ -z "$key" ]; then
        key="${TENSORSEED_RELEASE_KEY:-$HOME/.tensorseed-release/tensorseed-release.key}"
    fi
    sums="{{ dist_dir }}/SHA256SUMS"
    [ -f "$sums" ] || { echo "$sums not found; run just dist first" >&2; exit 1; }
    tmp="$sums.minisig.tmp"
    trap 'rm -f "$tmp"' EXIT
    minisign -S -s "$key" -m "$sums" -x "$tmp" -t "tensorseed {{ version }} release SHA256SUMS"
    # The key id is bytes 2..10 of the signature line, shown reversed in hex.
    kid="$(sed -n 2p "$tmp" | python3 -c 'import sys, base64; print(base64.b64decode(sys.stdin.read().strip())[2:10][::-1].hex().upper())')"
    if [ "$kid" = "{{ catalog_key_id }}" ]; then
        echo "refusing: $key is the catalog publisher key ({{ catalog_key_id }}); sign releases with the release key" >&2
        exit 1
    fi
    mv "$tmp" "$sums.minisig"
    trap - EXIT
    echo "wrote $sums.minisig (release key id $kid)"

# Verify dist/SHA256SUMS with the release public key (a .pub file or the base64 key line), then the archives.
# Defaults to the published key in keys/tensorseed-release.pub (id F5D2D3C4C27D459D).
verify-dist release_pubkey="keys/tensorseed-release.pub":
    #!/usr/bin/env bash
    set -euo pipefail
    k="{{ release_pubkey }}"
    if [ -f "$k" ]; then minisign -V -p "$k" -m {{ dist_dir }}/SHA256SUMS; else minisign -V -P "$k" -m {{ dist_dir }}/SHA256SUMS; fi
    cd {{ dist_dir }} && sha256sum -c SHA256SUMS

# Run the whole test suite (unit, integration, doc tests).
test:
    cargo test --workspace --locked

# Build the API docs; fails on any rustdoc warning (missing docs, broken links).
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked

# Open the API docs in a browser.
doc-open: doc
    cargo doc --workspace --no-deps --open

# Format all code.
fmt:
    cargo fmt --all

# Check formatting without changing files.
fmt-check:
    cargo fmt --all -- --check

# Clippy on every target with warnings as errors.
lint:
    cargo clippy --workspace --all-targets --locked -- -D warnings

# Everything CI checks: formatting, clippy, tests, docs.
check-all: fmt-check lint test doc

# Remove build output and dist/.
clean: clean-dist
    cargo clean

# Remove dist/ only.
clean-dist:
    rm -rf {{ dist_dir }}
