#!/usr/bin/env node
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "..", "..");
const exeName = "xpv";
const require = createRequire(import.meta.url);

const PLATFORM_PACKAGES = {
  "linux:x64": "@dynd/xpv-linux-x64",
  "linux:arm64": "@dynd/xpv-linux-arm64",
  "darwin:arm64": "@dynd/xpv-darwin-arm64",
};

function resolvePlatformPackageBinary() {
  const pkg = PLATFORM_PACKAGES[`${process.platform}:${process.arch}`];
  if (!pkg) return null;
  try {
    const pkgJson = require.resolve(`${pkg}/package.json`);
    const binPath = resolve(dirname(pkgJson), "bin", exeName);
    if (existsSync(binPath)) return binPath;
  } catch (err) {
    if (err && err.code !== "MODULE_NOT_FOUND") {
      console.error(`xpv wrapper warning: failed resolving ${pkg}: ${err.message}`);
    }
    return null;
  }
  return null;
}

function resolveBinary() {
  if (process.env.XPV_BIN && existsSync(process.env.XPV_BIN)) {
    return process.env.XPV_BIN;
  }
  const platformBin = resolvePlatformPackageBinary();
  if (platformBin) {
    return platformBin;
  }
  const targetRoot = process.env.CARGO_TARGET_DIR
    ? resolve(process.env.CARGO_TARGET_DIR)
    : resolve(repoRoot, "target");
  const candidates = [
    resolve(here, exeName),
    resolve(targetRoot, "release", exeName),
    resolve(targetRoot, "debug", exeName),
  ];
  for (const candidate of candidates) {
    if (existsSync(candidate)) {
      return candidate;
    }
  }
  if (existsSync(resolve(repoRoot, "Cargo.toml"))) {
    try {
      const out = execFileSync(
        "cargo",
        ["build", "--quiet", "--bin", "xpv", "--message-format=json"],
        { cwd: repoRoot, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }
      );
      for (const line of out.split("\n")) {
        if (!line.trim()) continue;
        const msg = JSON.parse(line);
        if (msg.reason === "compiler-artifact" && msg.target?.name === "xpv" && msg.executable) {
          return msg.executable;
        }
      }
    } catch (err) {
      console.error(`xpv wrapper warning: local cargo build failed (${err.message}); falling back to PATH`);
    }
  }
  return exeName;
}

const bin = resolveBinary();
const res = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });
if (res.error) {
  console.error(`xpv wrapper failed to launch ${bin}: ${res.error.message}`);
  process.exit(1);
}
process.exit(res.status ?? 1);
