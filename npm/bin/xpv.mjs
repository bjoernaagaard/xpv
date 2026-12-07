#!/usr/bin/env node
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, "..", "..");
const exeName = process.platform === "win32" ? "xpv.exe" : "xpv";

function resolveBinary() {
  if (process.env.XPV_BIN && existsSync(process.env.XPV_BIN)) {
    return process.env.XPV_BIN;
  }
  const candidates = [
    resolve(here, exeName),
    resolve(repoRoot, "target", "release", exeName),
    resolve(repoRoot, "target", "debug", exeName),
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
    } catch {
      // Fall through to PATH lookup.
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
