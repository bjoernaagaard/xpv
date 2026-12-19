# Releasing xpv

Releases run by hand. No forge CI or self-hosted runners exist. Build the Linux wheels and the sdist on `vps` and the macOS wheel on `mini`, then publish from `vps`. PyPI is the only artifact channel: the GitCafe release carries the tag and notes, not files.

Run every step from a clean checkout of `main` at the release commit. Set `VERSION` to the `Cargo.toml` version and `REV` to `git rev-parse HEAD`.

## 1. Preflight (vps)

```sh
git fetch origin && test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)"
test -z "$(git ls-remote --tags origin "refs/tags/v$VERSION")"   # bump Cargo.toml first if the tag exists
# hk is removed: no full gate
cargo nextest run --test smoke --release                           # smoke-test the stripped release binary
npm ci --prefix website && node website/scripts/check-version.mjs --live   # public docs serve the previous release
```

The live check replaces the old weekly `verify-live` schedule. Run it by hand before each release.

## 2. Build and smoke-test the wheels (each host)

The `release` profile runs `cargo_deny`, `release_dist` and `release_smoke`. It does not rerun the `ci` suite, so cut it from an already-green commit.

On `vps`, it cross-compiles the 4 Linux wheels with zig and builds the sdist into `dist/`. It clears `CARGO_BUILD_RUSTFLAGS` and the `x86_64`/`aarch64` GNU `CARGO_TARGET_*_RUSTFLAGS`, so the global `mold` flags do not conflict with `cargo-zigbuild`. `sccache` stays on.

```sh
# hk is removed: run the release_dist and release_smoke steps from git show 55213ac:hk.pkl by hand
```

On `mini`, the same command builds the macOS arm64 wheel (`MACOSX_DEPLOYMENT_TARGET=11.0`). Only a Mac can build and smoke-test it. Copy it to `vps`:

```sh
# hk is removed: run the release_dist and release_smoke steps from git show 55213ac:hk.pkl by hand
scp dist/xpv-"$VERSION"-*macosx*.whl vps:"$PWD"/dist/
```

`release_smoke` installs the host-native wheel into an isolated throwaway `uv` venv, then runs `xpv commands`, `xpv rules non-zero-baseline` and MCP `server/discover` plus `tools/list`. The output must contain `2026-07-28`, `color_check` and `look_inspect`.

## 3. Publish to PyPI (vps)

`dist/` must hold 5 wheels and `xpv-$VERSION.tar.gz`. Take `UV_PUBLISH_TOKEN` from Bitwarden.

```sh
ls dist/ && test -f "dist/xpv-$VERSION.tar.gz"
uv publish 'dist/*'
```

Never republish a version. If a later step fails, repair it at this revision.

## 4. Promote production docs (vps)

Production docs follow PyPI publication. Take `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` from Bitwarden.

```sh
test "$(uvx xpv@latest --version | awk '{ print $2 }')" = "$VERSION"   # retry until PyPI serves it
npm ci --prefix website && npm run build --prefix website
(cd website && cf deploy ./out --force --tag "v$VERSION" --message "xpv $VERSION $REV")
node website/scripts/check-version.mjs --live --release
```

## 5. Tag and publish the GitCafe release

```sh
previous=$(git describe --tags --abbrev=0 "$REV^")
git log --no-merges --format='- %s (%h)' "$previous..$REV" \
  | cafe release create "v$VERSION" --target "$REV" --title "v$VERSION" --notes-file -
```

The release is complete once the tag exists. If docs promotion failed, rerun step 4 at `$REV` before tagging.
