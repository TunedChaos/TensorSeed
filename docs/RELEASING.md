# Releasing Tensorseed

CI builds every unsigned release asset when you push a `v*` tag, or when
you run the **Release build** workflow by hand. The workflow does not
create a GitHub Release and does not sign anything. You download the
artifact on your signing machine, check the attestations and the
checksums, sign with the keys that stay on that machine, write
`latest.json`, and only then create the GitHub Release.

The Desktop updater signatures (`.sig`) and `latest.json` are also made
on your signing machine. CI never holds those keys.

## What CI produces

The `tensorseed-release-unsigned` artifact contains:

- The CLI archives, `.deb` and `.rpm` packages, and source archives
  (`just dist`)
- Tensorseed Desktop: Linux AppImage, `.deb`, `.rpm`, and `.flatpak`,
  plus Windows x64 and ARM64 NSIS and MSI installers (unsigned)
- `SHA256SUMS` over those files (the same set as 0.3.1, plus the Windows
  ARM64 installers)
- `tensorseed-release.pub` (the published release public key)
- `tensorseed-<version>-unsigned-bundle.zip`, a convenience zip of the
  same files. Do not upload this zip to the GitHub Release; it is not
  listed in `SHA256SUMS`.

Spaces in Desktop file names are already turned into dots, as GitHub
does on upload.

CI does not produce `SHA256SUMS.minisig`, the Desktop `.sig` files, or
`latest.json`.

## Before you tag

The release commit goes to main first. It bumps the version everywhere
the workflow checks it, or the **Check version** job fails:

- `Cargo.toml`: `[workspace.package] version` and the `tensorseed-*`
  entries in `[workspace.dependencies]`
- `desktop/package.json`, `desktop/src-tauri/Cargo.toml`, and the WiX
  `version` (`<version>.0`) in `desktop/src-tauri/tauri.conf.json`
- `ui/package.json`
- `Cargo.lock` and `desktop/src-tauri/Cargo.lock`
  (`cargo update --workspace` in the repo root and in `desktop/src-tauri`)
- a `<release>` entry in
  `desktop/flatpak/dev.tensorseed.Tensorseed.metainfo.xml`, dated the
  release day
- the dated section in `CHANGELOG.md`

Before each release, check that the embedded Bitcoin difficulty floor table
is within one 2016-block period of the chain tip (reads two public header
sources, changes nothing):

```fish
pnpm --dir scripts/vectors ots-table --check
```

If it exits 1, refresh `crates/tensorseed-verify/src/ots/bits.rs` with
`pnpm --dir scripts/vectors ots-table --write`, run `cargo test -p tensorseed-verify`,
and commit the updated table before tagging.

Before each release, check that the pinned third-party deployments still
hold the code Tensorseed pins (it reads the chain and changes nothing):

```fish
pnpm --dir scripts/vectors install --frozen-lockfile
pnpm --dir scripts/vectors check-pins
```

A mismatch means the address no longer holds the code that was verified
against the official source. Do not release until that is understood; the
`eas:robinhood-3p` target must not ship with a pin that does not hold.

The same run re-reads the Solana Attestation Service on mainnet and devnet:
the program must still point at the pinned program data account, the code
in it must hash to the pin, and the upgrade authority must be the pinned
one. If the code changed (the program was upgraded), every `sas:*`
`check-attestation --rpc` already fails `program_code`. Do not just update
the hash: compare the new code with its source and audit, re-run
`pnpm --dir scripts/vectors sas-fixtures -- --write` against the new code
(after updating `sas-pins.json` and `PROGRAM_CODE_SHA256` together), check
that `cargo test -p tensorseed-attest` still passes, and say in the
changelog what changed. A new upgrade authority with the same code is a
warning in every read; record it in the pins and the changelog.

For an update that includes a Windows ARM64 feed entry, the previous
release's ARM64 build (NSIS, and separately MSI) must update from inside
Desktop to the new version and land on it. The `ARM64 update test`
workflow does this on a Windows 11 ARM64 runner, after the tag build and
after signing (see "Test the Windows ARM64 update" below). If it cannot be
run or does not pass, leave the two ARM64 flags out of `make-latest-json`
and ship the entries in a later patch release.

Before a release that changes response signing (0.4.0 and later), run
the signing proxy by hand in front of the pinned engine versions listed
in [SELL-INFERENCE.md](SELL-INFERENCE.md) (section 3, tested versions):
`check-endpoint --require-signatures --require-receipt` must pass against
each, for a plain and a streamed request, and the results go in the
changelog.

Leave `site/src/lib/release.ts` on the current release until the new one
is published, since every download link on tensorseed.dev comes from it.
Then set `VERSION`, add or rename any assets in its lists (from 0.4.2,
also drop the "in-app updater does not offer ARM64 updates yet" notes on
the two ARM64 Windows installers), and deploy
the site with `site/deploy.sh`. That publishes tensorseed.dev and
explore.tensorseed.dev. It skips the official catalog by default; do not
pass `--with-catalog` as part of a website release unless you intend to
publish a new signed head.

The Flatpak in the artifact is built with the app id
`dev.tensorseed.Tensorseed` (0.3.2 and later; 0.3.0 and 0.3.1 used
`dev.tensorseed.desktop`).

## On your signing machine (fish)

Use a checkout of the same tag, plus [GitHub CLI](https://cli.github.com/)
(`gh`), `minisign`, `pnpm`, and the `just` task runner. Replace `0.3.2`
with the version you are shipping.

```fish
set ver 0.3.2
set repo TunedChaos/TensorSeed
set tag v$ver

# The release commit is already on main.
git tag $tag
git push origin $tag

# Wait until the Release build workflow for that tag finishes.
set run (gh run list --repo $repo --workflow release-build.yml --branch $tag --limit 1 --json databaseId --jq '.[0].databaseId')
gh run watch $run --repo $repo --exit-status

# Download the unsigned artifact into an empty folder. `gh run download`
# fails if a file already exists there (for example SHA256SUMS from an
# earlier attempt).
mkdir -p ~/releases/$ver
cd ~/releases/$ver
gh run download $run --repo $repo --name tensorseed-release-unsigned

# Check build provenance on a couple of assets.
gh attestation verify --repo $repo tensorseed-$ver-x86_64-unknown-linux-musl.tar.gz
gh attestation verify --repo $repo Tensorseed.Desktop_{$ver}_amd64.AppImage

# Check every file listed in SHA256SUMS.
sha256sum -c SHA256SUMS
```

Sign `SHA256SUMS` with the release key. The easiest way is to copy the
artifact into `dist/` of the tagged checkout and use `just sign`, which
refuses the catalog publisher key and writes the trusted comment
`tensorseed <version> release SHA256SUMS`. Pass the path to your
release key, or set `TENSORSEED_RELEASE_KEY`. If neither is set,
`just sign` uses `~/.tensorseed-release/tensorseed-release.key`. The
key can live on removable encrypted storage.

```fish
cd /path/to/TensorSeed
git checkout $tag
mkdir -p dist
cp ~/releases/$ver/SHA256SUMS ~/releases/$ver/tensorseed-* ~/releases/$ver/tensorseed_* ~/releases/$ver/Tensorseed.Desktop_* ~/releases/$ver/Tensorseed.Desktop-* dist/
just sign
# or: just sign /path/to/tensorseed-release.key
just verify-dist
cp dist/SHA256SUMS.minisig ~/releases/$ver/
```

Stamp the exact bytes of `SHA256SUMS` on the verification machine (keyless;
submits a nonced hash to the public OpenTimestamps calendars and writes a
pending proof `SHA256SUMS.ots`, which is not listed in `SHA256SUMS`):

```fish
tensorseed ots stamp ~/releases/$ver/SHA256SUMS
tensorseed ots info ~/releases/$ver/SHA256SUMS.ots
```

Then sign each Desktop installer that the in-app updater may download.
`pnpm --dir desktop tauri signer sign` writes a `.sig` next to the file
and binds it to this version. Pass the path to your updater key in
`TENSORSEED_UPDATER_KEY`, or use the default
`~/.tauri/tensorseed-desktop-updater.key`. The key can live on
removable encrypted storage. Pass an absolute path (`$PWD/$f`):
`pnpm --dir` runs the signer from `desktop/`, so a bare file name is
looked up there rather than in the releases folder. Sign the exact files
from the artifact; rebuilding them changes the bytes and breaks the
signature.

```fish
cd ~/releases/$ver
set -q TENSORSEED_UPDATER_KEY; or set TENSORSEED_UPDATER_KEY ~/.tauri/tensorseed-desktop-updater.key
read -s -P 'updater key password: ' -x TAURI_SIGNING_PRIVATE_KEY_PASSWORD
for f in \
    Tensorseed.Desktop_{$ver}_amd64.AppImage \
    Tensorseed.Desktop_{$ver}_x64-setup.exe \
    Tensorseed.Desktop_{$ver}_x64_en-US.msi \
    Tensorseed.Desktop_{$ver}_arm64-setup.exe \
    Tensorseed.Desktop_{$ver}_arm64_en-US.msi
    pnpm --dir /path/to/TensorSeed/desktop tauri signer sign \
        -f $TENSORSEED_UPDATER_KEY --app-version $ver $PWD/$f
end
set -e TAURI_SIGNING_PRIVATE_KEY_PASSWORD
```

The two Windows ARM64 installers are signed the same way and get their own
`windows-aarch64-nsis` and `windows-aarch64-msi` entries in `latest.json`
(0.4.2 and later). Sign all five files: the feed script takes the ARM64
pair together or not at all, so no ARM64 install type is left without an
update. A 0.4.1 ARM64 install has no updater entry of its own yet; once the
feed lists 0.4.2 it sees the update, because Desktop reads
`releases/latest/download/latest.json` and picks the entry for its own
platform key.

Write release notes from this version's dated section in
`CHANGELOG.md`. Headings look like `## 0.3.2 (2026-11-15)`, not an
Unreleased section. Confirm `notes.md` is not empty before continuing.

Then write `latest.json` from the five signed files.
The script reads each `.sig`, checks the signed version and file name,
and with `--verify` checks the signature against the public key in
`desktop/src-tauri/tauri.conf.json`:

```fish
cd ~/releases/$ver
awk -v v="## $ver " 'index($0,v)==1{f=1;next} f&&/^## /{exit} f' /path/to/TensorSeed/CHANGELOG.md > notes.md
/path/to/TensorSeed/scripts/make-latest-json --version $ver --notes-file notes.md --verify \
    --appimage Tensorseed.Desktop_{$ver}_amd64.AppImage \
    --nsis Tensorseed.Desktop_{$ver}_x64-setup.exe \
    --msi Tensorseed.Desktop_{$ver}_x64_en-US.msi \
    --nsis-arm64 Tensorseed.Desktop_{$ver}_arm64-setup.exe \
    --msi-arm64 Tensorseed.Desktop_{$ver}_arm64_en-US.msi \
    --out latest.json
```

Run the ARM64 update test (see "Test the Windows ARM64 update" below) if the feed lists ARM64.
Then create the GitHub Release. Upload `SHA256SUMS` and
`SHA256SUMS.minisig` with the archives first, and `latest.json` last.
Do not also list `*.sig`: `Tensorseed.Desktop_*` already matches the
updater signatures, and uploading a file twice fails with HTTP 422.
`Tensorseed.Desktop-*` is the Desktop `.rpm` (a hyphen, not an
underscore). Desktop follows `releases/latest`, which GitHub points at
the newest release that is not a draft or a pre-release.

```fish
cd ~/releases/$ver
# The convenience zip is only for the workflow artifact; keep it out of the release.
mkdir -p ~/releases/$ver-ci
mv tensorseed-$ver-unsigned-bundle.zip ~/releases/$ver-ci/
gh release create $tag --repo $repo --title "Tensorseed $ver" --notes-file notes.md \
    SHA256SUMS SHA256SUMS.minisig SHA256SUMS.ots tensorseed-release.pub \
    tensorseed-$ver-* tensorseed_$ver-* \
    Tensorseed.Desktop_* Tensorseed.Desktop-*
gh release upload $tag --repo $repo latest.json
```

Check that `latest.json` lists five platforms (`linux-x86_64-appimage`,
`windows-x86_64-nsis`, `windows-x86_64-msi`, `windows-aarch64-nsis`,
`windows-aarch64-msi`) and is present on the release, then open the release
page and
verify a download against `SHA256SUMS` as in
[RELEASE-KEY.md](../RELEASE-KEY.md).

### Next day: upgrade the release timestamp

`SHA256SUMS.ots` is pending when the release goes out (calendars batch into a
Bitcoin block within a few hours to about a day). About a day after publishing,
upgrade the proof, verify it strictly against two header sources, replace the
release asset, and mirror it on the site (`/ots/<version>/SHA256SUMS.ots`):

```fish
tensorseed ots upgrade ~/releases/$ver/SHA256SUMS.ots --in-place
tensorseed ots verify ~/releases/$ver/SHA256SUMS --strict
gh release upload $tag ~/releases/$ver/SHA256SUMS.ots --clobber --repo $repo
```

If GitHub immutable releases are turned on for this repository later, release
assets cannot be replaced with `--clobber`; in that case the site copy at
`/ots/<version>/SHA256SUMS.ots` is the canonical complete proof and the
release asset stays pending (verifiers can still pass `--upgrade`).

## Test the Windows ARM64 update

Run this after `latest.json` is written and before the GitHub Release is
created. The `ARM64 update test` workflow runs on a Windows 11 ARM64 runner,
once for NSIS (per user) and once for MSI (per machine). Each run installs
the previous release's ARM64 build from its public release (checked against
that release's `SHA256SUMS` and minisign signature), points `github.com` at
a local HTTPS server on the runner only (hosts entry plus a throwaway CA), and
drives the unmodified app through its own update check. It first shows that
a feed with a wrong signature is refused, then that your real signed feed
updates the install in place to the new version: same install type, same
folder, ARM64 executable, user data untouched, and no further update offered.

It needs no signing key and no secret. The ARM64 installers come from the
tag run's `release-desktop-windows-arm64` artifact (the same bytes you sign),
and `latest.json` is passed as a base64 input. Nothing is published.

```fish
cd ~/releases/$ver
set run (gh run list --repo $repo --workflow release-build.yml --branch $tag --limit 1 --json databaseId --jq '.[0].databaseId')
gh workflow run arm64-update-test.yml --repo $repo --ref main \
    -f mode=full -f run_id=$run -f latest_json_b64=(base64 -w0 latest.json)
sleep 10
gh run watch (gh run list --repo $repo --workflow arm64-update-test.yml --limit 1 --json databaseId --jq '.[0].databaseId') --repo $repo --exit-status
```

The job summary lists every check and prints the SHA-256 of the installer
that was tested; it must match the line for that file in `SHA256SUMS`. If
both runs pass, create the release. If either fails, leave the two ARM64
entries out: run `sign-updater` with `--no-arm64`, run `make-latest-json`
without `--nsis-arm64` and `--msi-arm64`, and ship the entries in a later
patch release.

`-f mode=dry` needs no signed files. It installs the previous release's ARM64
build and checks the test harness itself (redirect, CA trust, local server,
debug-port driving, refusal of a wrong signature). Run it any time, for
example before tagging. It also runs on pull requests that change the test.

## Running the workflow by hand

`workflow_dispatch` builds whatever commit you select in the Actions UI.
The asset names still come from the version in `Cargo.toml`. Source
archives use that commit. Prefer a `v*` tag so the source archives are
tagged and the tag matches the crate version (the workflow fails if they
differ).

## See also

- [RELEASE-KEY.md](../RELEASE-KEY.md) for the three keys, verification,
  and key storage
- [desktop/README.md](https://github.com/TunedChaos/TensorSeed/blob/main/desktop/README.md#releasing-an-update) for
  updater signature details
