# Releasing xpv

Releases run by hand. No forge CI or self-hosted runners exist. Build the Linux wheels and the sdist on `vps` and the macOS wheel on `mini`, then publish from `vps`. PyPI is the only artifact channel: the GitCafe release carries the tag and notes, not files.

Run every step from a clean checkout of `main` at the release commit. Set `VERSION` to the `Cargo.toml` version and `REV` to `git rev-parse HEAD`.

## 1. Preflight (vps)

```sh
git fetch origin && test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)"
test -z "$(git ls-remote --tags origin "refs/tags/v$VERSION")"   # bump Cargo.toml first if the tag exists
hk check --all --profile ci && hk check --all --profile release   # full gate plus cargo deny
cargo nextest run --test smoke --release                           # smoke-test the stripped release binary
npm ci --prefix website && node website/scripts/check-version.mjs --live   # public docs serve the previous release
```

The live check replaces the old weekly `verify-live` schedule. Run it by hand before each release.

## 2. Build wheels

On `vps`, cross-compile the 4 Linux wheels with zig and build the sdist:

```sh
for target in x86_64-unknown-linux-gnu:2014 aarch64-unknown-linux-gnu:2014 \
              x86_64-unknown-linux-musl:musllinux_1_2 aarch64-unknown-linux-musl:musllinux_1_2; do
  rustup target add "${target%%:*}"
  uvx --from maturin==1.16.0 --with ziglang==0.17.1 maturin build --release --zig \
    --target "${target%%:*}" --manylinux "${target##*:}" --out dist
done
uvx --from maturin==1.16.0 maturin sdist --out dist
```

On `mini`, build the macOS arm64 wheel. Only a Mac can build and smoke-test it:

```sh
MACOSX_DEPLOYMENT_TARGET=11.0 uvx --from maturin==1.16.0 maturin build --release --out dist
scp dist/xpv-"$VERSION"-*macosx*.whl vps:"$PWD"/dist/
```

## 3. Smoke-test the native wheel (each host)

Run this on each host against its native wheel. The last command must print `2026-07-28`, `color_check` and `look_inspect`:

```sh
wheel=$(ls dist/xpv-"$VERSION"-*manylinux*x86_64.whl)   # on mini: dist/xpv-"$VERSION"-*macosx*arm64.whl
uv run --isolated --no-project --with "$wheel" -- xpv commands --format json >/dev/null
uv run --isolated --no-project --with "$wheel" -- xpv rules non-zero-baseline --format json >/dev/null
meta='{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"release-smoke","version":"1.0"},"io.modelcontextprotocol/clientCapabilities":{}}'
printf '{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{"_meta":%s}}\n{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{"_meta":%s}}\n' "$meta" "$meta" \
  | uv run --isolated --no-project --with "$wheel" -- xpv mcp | grep -o 'look_inspect\|color_check\|2026-07-28' | sort -u
```

## 4. Publish to PyPI (vps)

`dist/` must hold 5 wheels and `xpv-$VERSION.tar.gz`. Take `UV_PUBLISH_TOKEN` from Bitwarden.

```sh
ls dist/ && test -f "dist/xpv-$VERSION.tar.gz"
uv publish 'dist/*'
```

Never republish a version. If a later step fails, repair it at this revision.

## 5. Promote production docs (vps)

Production docs follow PyPI publication. Take `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` from Bitwarden.

```sh
test "$(uvx xpv@latest --version | awk '{ print $2 }')" = "$VERSION"   # retry until PyPI serves it
npm ci --prefix website && npm run build --prefix website
(cd website && cf deploy ./out --force --tag "v$VERSION" --message "xpv $VERSION $REV")
node website/scripts/check-version.mjs --live --release
```

## 6. Tag and publish the GitCafe release

```sh
previous=$(git describe --tags --abbrev=0 "$REV^")
git log --no-merges --format='- %s (%h)' "$previous..$REV" \
  | cafe release create "v$VERSION" --target "$REV" --title "v$VERSION" --notes-file -
```

The release is complete once the tag exists. If docs promotion failed, rerun step 5 at `$REV` before tagging.
