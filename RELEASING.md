# Releasing xpv

xpv is released to PyPI, and its docs are served at https://xpv.dynd.ai. Builds, publication and the docs deployment run by hand. GitHub Actions only runs checks. Build the Linux wheels and the sdist on `vps` and the macOS wheel on `mini`, then publish from `vps`. PyPI is the only artifact channel: the GitHub release carries the tag and notes, not files.

The PyPI token and the Cloudflare token are stored encrypted in `fnox` on every fleet machine, so no step needs a token from anywhere else.

Run every step from a clean checkout of `main` at the release commit. Set `VERSION` to the `Cargo.toml` version and `REV` to `git rev-parse HEAD`.

## 1. Preflight (vps)

```sh
git fetch origin && test "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)"
test -z "$(git ls-remote --tags origin "refs/tags/v$VERSION")"   # bump Cargo.toml first if the tag exists
cargo fmt --check
uvx tombi lint
uvx ruff check scripts
uvx ruff format --check scripts
uvx ty check scripts
for f in scripts/*.mjs website/scripts/*.mjs src/probe*.js; do node --check "$f"; done
rg --no-config -U --files-without-match '^(#|//) Gap: .+\n(#|//) Upstream: https?://\S+' website/scripts/ && exit 1 || [ $? -eq 1 ]
python3 -c 'import sys, tomllib; from pathlib import Path; p = tomllib.loads(Path("pyproject.toml").read_text())["project"]; assert "version" not in p and "version" in p.get("dynamic", []), p'
cargo clippy --all-targets --all-features -- -D warnings
cargo deny check
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --quiet
cargo test --doc --quiet
cargo nextest run --no-fail-fast
cargo nextest run --test smoke --release                           # smoke-test the stripped release binary
cargo build --quiet --bin xpv
XPV_BIN="${CARGO_TARGET_DIR:-target}/debug/xpv" uv run --script scripts/fidelity.py
npm ci --prefix website && npm run build --prefix website
node website/scripts/check-version.mjs --live                      # public docs serve the previous release
```

Run the live check by hand before each release.

## 2. Build and smoke-test the wheels (each host)

Cut wheels from an already-green commit after step 1 passes.

On `vps`, cross-compile the 4 Linux wheels with zig and build the sdist into `dist/`. Clearing `CARGO_BUILD_RUSTFLAGS` and the `x86_64`/`aarch64` GNU `CARGO_TARGET_*_RUSTFLAGS` keeps global `mold` flags from conflicting with `cargo-zigbuild`, while `sccache` stays on:

```sh
(
  set -eu
  cargo deny check
  export CARGO_BUILD_RUSTFLAGS="" CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="" CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS=""
  rm -rf dist
  for t in x86_64-unknown-linux-gnu:2014 aarch64-unknown-linux-gnu:2014 \
           x86_64-unknown-linux-musl:musllinux_1_2 aarch64-unknown-linux-musl:musllinux_1_2; do
    rustup target add "${t%%:*}"
    uv run --no-project --isolated --with maturin==1.16.0 --with ziglang==0.17.1 --with patchelf==0.19.3.0 -- \
      sh -c 'CARGO_ZIGBUILD_PYTHON_PATH="$(command -v python)" maturin build --release --zig --target "$1" --manylinux "$2" --out dist' sh "${t%%:*}" "${t#*:}"
  done
  uvx --from maturin==1.16.0 maturin sdist --out dist
)
```

On `mini`, build the macOS arm64 wheel (`MACOSX_DEPLOYMENT_TARGET=11.0`). Only a Mac can build and smoke-test it:

```sh
(
  set -eu
  cargo deny check
  rm -rf dist
  MACOSX_DEPLOYMENT_TARGET=11.0 uvx --from maturin==1.16.0 maturin build --release --out dist
)
```

On each host (`vps` and `mini`), install the host-native wheel into a throwaway `uv` venv and verify `xpv commands`, `xpv rules non-zero-baseline`, and MCP `server/discover` plus `tools/list` (`2026-07-28`, `look_inspect`, `color_check`):

```sh
(
  set -eu
  venv="$(mktemp -d)"
  trap 'rm -rf "$venv"' EXIT
  uv venv -q "$venv"
  uv pip install -q --python "$venv/bin/python" --no-index --find-links dist --no-deps xpv
  bin="$venv/bin/xpv"
  "$bin" commands --format json >/dev/null
  "$bin" rules non-zero-baseline --format json >/dev/null
  meta='{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"release-smoke","version":"1.0"},"io.modelcontextprotocol/clientCapabilities":{}}'
  out=$(printf '{"jsonrpc":"2.0","id":1,"method":"server/discover","params":{"_meta":%s}}\n{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{"_meta":%s}}\n' "$meta" "$meta" | "$bin" mcp)
  for want in 2026-07-28 look_inspect color_check; do
    printf '%s' "$out" | grep -q "$want" || { echo "release smoke: MCP output lacks $want" >&2; exit 1; }
  done
)
```

After the macOS smoke test passes on `mini`, copy the macOS wheel to `vps`:

```sh
scp dist/xpv-"$VERSION"-*macosx*.whl vps:src/xpv/dist/
```

## 3. Publish to PyPI (vps)

`dist/` must hold 5 wheels and `xpv-$VERSION.tar.gz`.

```sh
ls dist/ && test -f "dist/xpv-$VERSION.tar.gz"
fnox -P pypi --no-defaults exec -- uv publish dist/*
```

Never republish a version. If a later step fails, repair it at this revision.

## 4. Deploy the docs (vps)

Wait until `uvx --refresh --python '>=3.13' xpv@latest --version` reports `$VERSION`. GitHub Actions builds the site to check it but never deploys it. Deploy from the checkout of the release commit:

```sh
npm ci --prefix website && npm run build --prefix website
(cd website && fnox exec -- cf deploy ./out --force --tag "v$VERSION" --message "xpv $VERSION $REV")
node website/scripts/check-version.mjs --live --release
```

If the deploy or the check fails, repeat this step at `$REV` until the public pages serve `$VERSION`.

## 5. Tag and publish the GitHub release

```sh
previous=$(git describe --tags --abbrev=0 "$REV^")
git log --no-merges --format='- %s (%h)' "$previous..$REV" \
  | gh release create "v$VERSION" --target "$REV" --title "v$VERSION" --notes-file -
```

The release is complete once the tag exists. Do not tag before step 4 has passed.
