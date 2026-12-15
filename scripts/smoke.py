#!/usr/bin/env python3
"""Run end-to-end CLI, starter, catalog, Chrome, sidecar, and MCP smoke checks.

Usage: scripts/smoke.py [XPV_BIN]
"""

from __future__ import annotations

import itertools
import json
import os
import pathlib
import re
import select
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import zlib
from contextlib import contextmanager
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from collections.abc import Generator, Mapping

MCP_META: dict[str, object] = {
    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
    "io.modelcontextprotocol/clientInfo": {"name": "xpv-smoke", "version": "1.0"},
    "io.modelcontextprotocol/clientCapabilities": {
        "extensions": {"io.modelcontextprotocol/tasks": {}},
    },
}

STARTERS: tuple[tuple[str, str, str], ...] = (
    ("ts", "recharts", "tsx"),
    ("ts", "observable-plot", "ts"),
    ("ts", "echarts", "ts"),
    ("ts", "uplot", "ts"),
    ("ts", "plotly", "ts"),
    ("ts", "tanstack-table", "tsx"),
    ("ts", "ag-grid", "tsx"),
    ("py", "plotly", "py"),
    ("py", "altair", "py"),
    ("py", "great-tables", "py"),
)

EXPECTED_MCP_TOOLS: frozenset[str] = frozenset(
    {"look_inspect", "look_compare", "book_rule", "starter_init", "color_check", "sidecar"}
)

TASK_POLL_TIMEOUT_SECONDS = 30.0
TASK_POLL_INTERVAL_SECONDS = 0.05


def require(condition: object, detail: object = "") -> None:
    if not condition:
        message = str(detail) if detail else "smoke check failed"
        raise AssertionError(message)


def write_png(path: pathlib.Path, pixel: tuple[int, int, int]) -> None:
    def chunk(tag: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(tag + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", crc)

    row = b"\x00" + bytes(pixel) * 2
    raw = row * 2
    png_bytes = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", 2, 2, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png_bytes)


class McpStdioClient:
    """Thin JSON-RPC 2.0 client over `xpv mcp` stdio with monotonic request IDs."""

    def __init__(self, proc: subprocess.Popen[bytes]) -> None:
        self._proc = proc
        self._ids = itertools.count(1)
        self._buf = bytearray()

    def _read_line(self, fd: int, deadline: float | None, req_id: int, method: str) -> str:
        while True:
            nl = self._buf.find(b"\n")
            if nl >= 0:
                raw = bytes(self._buf[:nl])
                del self._buf[: nl + 1]
                return raw.decode("utf-8")
            if deadline is not None:
                remaining = deadline - time.monotonic()
                if remaining <= 0 or not select.select([fd], [], [], remaining)[0]:
                    self._proc.terminate()
                    message = f"MCP stdio call timed out waiting for id={req_id} ({method})"
                    raise AssertionError(message)
            chunk = os.read(fd, 4096)
            require(chunk, f"unexpected EOF waiting for id={req_id} ({method})")
            self._buf.extend(chunk)

    def call(
        self,
        method: str,
        params: Mapping[str, object] | None = None,
        *,
        deadline: float | None = None,
    ) -> dict:
        req_id = next(self._ids)
        payload_params = dict(params or {})
        payload_params["_meta"] = MCP_META
        stdin = self._proc.stdin
        stdout = self._proc.stdout
        require(stdin is not None and stdout is not None, "MCP stdio pipes not attached")
        if stdin is None or stdout is None:
            message = "MCP stdio pipes not attached"
            raise AssertionError(message)
        request = {"jsonrpc": "2.0", "id": req_id, "method": method, "params": payload_params}
        stdin.write((json.dumps(request) + "\n").encode("utf-8"))
        stdin.flush()
        fd = stdout.fileno()
        while True:
            line = self._read_line(fd, deadline, req_id, method)
            msg = json.loads(line)
            if msg.get("id") == req_id:
                return msg


def check_sidecar(bin_path: str) -> None:
    sidecar = json.loads(subprocess.check_output([bin_path, "sidecar"], text=True))
    require(
        sidecar["schema_version"] == 2 and sidecar["package"] == "xpv",
        f"unexpected sidecar header: {sidecar}",
    )
    require(len(sidecar["entries"]) > 0, "sidecar emitted no entries")


def check_starters_and_static(bin_path: str, work_dir: pathlib.Path) -> pathlib.Path:
    for lang, lib, ext in STARTERS:
        out = work_dir / f"{lib}.{ext}"
        subprocess.run(
            [bin_path, "init", "--lang", lang, "--lib", lib, "--out", str(out)],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        res = subprocess.check_output(
            [bin_path, "look", str(out), "--static-only", "--format", "json"],
            text=True,
        )
        rep = json.loads(res)
        require(
            rep["summary"]["total"] == 0,
            f"{lang}/{lib} starter had defects: {rep['defects']}",
        )

    missing = subprocess.run(
        [bin_path, "look", str(work_dir / "missing.py"), "--static-only"],
        capture_output=True,
        text=True,
        check=False,
    )
    require(missing.returncode != 0 and "missing.py" in missing.stderr, missing)

    bad_py = work_dir / "bad.py"
    bad_py.write_text(
        "import plotly.express as px\nfig = px.bar(df, x='a', y='b', range_y=[10, 100])\n"
    )
    bad_py_raw = subprocess.check_output(
        [bin_path, "look", str(bad_py), "--static-only", "--format", "json"],
        text=True,
    )
    rep_py = json.loads(bad_py_raw)
    ids_py = {d["rule_id"] for d in rep_py["defects"]}
    require("non-zero-baseline" in ids_py and "missing-source" in ids_py, ids_py)

    rule_raw = subprocess.check_output(
        [bin_path, "book", "non-zero-baseline", "--format", "json"],
        text=True,
    )
    rule = json.loads(rule_raw)
    require(rule["id"] == "zero-baseline" and rule["sources"], rule)
    return bad_py


def check_cli_chrome_and_ansi(
    bin_path: str,
    work_dir: pathlib.Path,
) -> tuple[pathlib.Path, bytes]:
    png_before = work_dir / "before.png"
    png_after = work_dir / "after.png"
    write_png(png_before, (0, 114, 178))
    write_png(png_after, (213, 94, 0))

    html = work_dir / "chart.html"
    html.write_text("<html><body>sample</body></html>")
    baseline = png_before.read_bytes()
    alias = work_dir / "alias.png"
    alias.hardlink_to(png_before)
    for output in (png_before, alias):
        collision = subprocess.run(
            [
                bin_path,
                "look",
                str(html),
                "--compare",
                str(png_before),
                "--screenshot",
                str(output),
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        require(
            collision.returncode != 0
            and "unused screenshot" in collision.stderr
            and png_before.read_bytes() == baseline,
            collision,
        )

    special_html = work_dir / "chart #1?q=100% [v2].html"
    special_html.write_text(
        "<!doctype html><html><body style='background:oklch(1 0 0);margin:24px'>"
        "<p style='color:oklch(0.872 0.01 258.338);font-size:14px'>"
        "Faint Tailwind 4 oklch caption</p>"
        "<p style='color:color(display-p3 0.9 0.9 0.9);font-size:14px'>"
        "Faint display-p3 caption</p>"
        "</body></html>"
    )
    special_raw = subprocess.check_output(
        [bin_path, "look", str(special_html), "--format", "json"],
        text=True,
    )
    special_rep = json.loads(special_raw)
    special_ids = [d["rule_id"] for d in special_rep["defects"]]
    require(special_ids.count("low-contrast") >= 2, special_rep)

    special_png = work_dir / "shot #1?v=50% 'a'.png"
    write_png(special_png, (240, 240, 240))
    png_res = subprocess.run(
        [bin_path, "look", str(special_png), "--format", "json"],
        capture_output=True,
        text=True,
        check=False,
    )
    require(png_res.returncode == 0, png_res.stderr)

    bad_nav = subprocess.run(
        [bin_path, "look", "http://127.0.0.1:1/", "--format", "json"],
        capture_output=True,
        text=True,
        check=False,
    )
    require(
        bad_nav.returncode != 0 and "ERR_" in bad_nav.stderr,
        (bad_nav.returncode, bad_nav.stdout, bad_nav.stderr),
    )

    color_env = dict(os.environ, CLICOLOR_FORCE="1")
    color_env.pop("NO_COLOR", None)
    for cmd_args in (
        ["commands", "--format", "text"],
        ["book", "low-contrast", "--format", "text"],
    ):
        styled = subprocess.check_output([bin_path, *cmd_args], env=color_env, text=True)
        first_line = styled.splitlines()[0]
        require("\x1b[" in first_line and "\x1b[0m" in first_line, (cmd_args, repr(first_line)))

    return png_before, baseline


def check_mcp_discovery_and_tools(
    bin_path: str,
    client: McpStdioClient,
    work_dir: pathlib.Path,
    png_before: pathlib.Path,
    baseline: bytes,
) -> None:
    disc = client.call("server/discover")
    require("2026-07-28" in disc["result"]["supportedVersions"], disc)
    exts = disc["result"]["capabilities"]["extensions"]
    require("io.modelcontextprotocol/tasks" in exts, exts)

    tools_list_res = client.call("tools/list")["result"]
    require(
        tools_list_res["ttlMs"] > 0 and tools_list_res.get("cacheScope") == "public",
        tools_list_res,
    )
    tools_res = tools_list_res["tools"]
    tool_names = {tool["name"] for tool in tools_res}

    manifest = json.loads(
        subprocess.check_output([bin_path, "commands", "--format", "json"], text=True)
    )
    for entry in manifest["commands"]:
        require(entry["example"].split()[:3] == ["uvx", "xpv@latest", entry["name"]], entry)
    require(tool_names == EXPECTED_MCP_TOOLS, tool_names)
    require(all("outputSchema" in tool for tool in tools_res), tools_res)
    for tool in tools_res:
        schema = tool["inputSchema"]
        require(schema.get("type") == "object" and "title" not in schema, tool)

    for list_method in ("tools/list", "resources/list", "resources/templates/list", "prompts/list"):
        bad_cursor = client.call(list_method, {"cursor": "unexpected-cursor"})
        require(bad_cursor.get("error", {}).get("code") == -32602, (list_method, bad_cursor))

    book_res = client.call("tools/call", {"name": "book_rule", "arguments": {"id": "low-contrast"}})
    require(book_res["result"]["structuredContent"]["rule"]["id"], book_res)

    book_filter = client.call(
        "tools/call",
        {"name": "book_rule", "arguments": {"tier": "wrong", "workflow": "charts"}},
    )
    require(len(book_filter["result"]["structuredContent"]["rules"]) > 0, book_filter)

    look_res = client.call(
        "tools/call",
        {"name": "look_inspect", "arguments": {"target": "bad.py", "static_only": True}},
    )
    look_ids = {d["rule_id"] for d in look_res["result"]["structuredContent"]["defects"]}
    require("non-zero-baseline" in look_ids and "missing-source" in look_ids, look_ids)

    escape_res = client.call(
        "tools/call",
        {"name": "look_inspect", "arguments": {"target": "../escape.py", "static_only": True}},
    )
    require(escape_res["result"]["isError"] is True, escape_res)

    collision_mcp = client.call(
        "tools/call",
        {
            "name": "look_inspect",
            "arguments": {
                "target": "chart.html",
                "compare": "before.png",
                "screenshot": "before.png",
            },
        },
    )
    require(
        collision_mcp["result"]["isError"] and png_before.read_bytes() == baseline,
        collision_mcp,
    )

    cmp_res = client.call(
        "tools/call",
        {
            "name": "look_compare",
            "arguments": {"before": "before.png", "after": "after.png", "include_images": True},
        },
    )
    require(cmp_res["result"]["structuredContent"]["changed_pixel_ratio"] == 1.0, cmp_res)
    img_blocks = [c for c in cmp_res["result"]["content"] if c.get("type") == "image"]
    require(len(img_blocks) == 2 and img_blocks[0]["mimeType"] == "image/png", img_blocks)

    init_res = client.call(
        "tools/call",
        {
            "name": "starter_init",
            "arguments": {"lang": "ts", "lib": "recharts", "out": "starter.tsx"},
        },
    )
    require(
        (work_dir / "starter.tsx").is_file()
        and init_res["result"]["structuredContent"]["lib"] == "recharts",
        init_res,
    )

    color_res = client.call(
        "tools/call",
        {
            "name": "color_check",
            "arguments": {"colors": ["#d62728", "#2ca02c"], "background": "#ffffff"},
        },
    )
    require(color_res["result"]["structuredContent"]["collision_count"] >= 1, color_res)

    color4_res = client.call(
        "tools/call",
        {
            "name": "color_check",
            "arguments": {
                "colors": ["oklch(0.872 0.01 258.338)", "color(display-p3 0.2 0.3 0.7)"],
                "background": "oklch(1 0 0)",
            },
        },
    )
    require(not color4_res["result"].get("isError"), color4_res)
    swatches = color4_res["result"]["structuredContent"]["swatches"]
    require(swatches[0]["contrast_ratio"] < 2.0 and swatches[1]["contrast_ratio"] > 7.0, swatches)


def check_mcp_tasks_and_surfaces(client: McpStdioClient, work_dir: pathlib.Path) -> None:
    bg_look = client.call(
        "tools/call",
        {
            "name": "look_inspect",
            "arguments": {"target": "bad.py", "static_only": True, "background": True},
        },
    )
    require(bg_look["result"]["resultType"] == "task", bg_look)
    task_id = bg_look["result"].get("taskId") or bg_look["result"]["task"]["taskId"]

    deadline = time.monotonic() + TASK_POLL_TIMEOUT_SECONDS
    tstate: dict = {}
    while time.monotonic() < deadline:
        tresp = client.call("tasks/get", {"taskId": task_id}, deadline=deadline)["result"]
        tstate = tresp.get("task", tresp)
        if tstate["status"] in ("completed", "failed", "cancelled"):
            require(tstate["status"] == "completed", tstate)
            break
        time.sleep(TASK_POLL_INTERVAL_SECONDS)
    else:
        message = f"tasks/get timed out after {TASK_POLL_TIMEOUT_SECONDS}s for {task_id}: {tstate}"
        raise AssertionError(message)

    res_list = client.call("resources/list")["result"]["resources"]
    require(any(r["uri"] == "xpv://books" for r in res_list), res_list)
    starter_doc = client.call(
        "resources/read",
        {"uri": "xpv://starters/py/plotly"},
    )["result"]["contents"][0]["text"]
    require("plotly.express" in starter_doc, starter_doc)

    prompts = client.call("prompts/list")["result"]["prompts"]
    require(len(prompts) >= 4, prompts)
    pget = client.call(
        "prompts/get",
        {"name": "scaffold_chart", "arguments": {"lang": "py", "lib": "plotly"}},
    )["result"]
    require("plotly" in pget["messages"][0]["content"]["text"], pget)

    sidecar_mcp = client.call("tools/call", {"name": "sidecar", "arguments": {}})["result"]
    sidecar_out = sidecar_mcp["structuredContent"]
    sidecar_file = work_dir / ".xpd" / "indexes" / "xpv.json"
    require(
        sidecar_out["entries"] >= 1 and sidecar_out["output"] == str(sidecar_file.resolve()),
        sidecar_out,
    )
    require(
        len(json.loads(sidecar_file.read_text())["entries"]) == sidecar_out["entries"],
        sidecar_out,
    )

    sidecar_escape = client.call(
        "tools/call",
        {"name": "sidecar", "arguments": {"out": "../escape.json"}},
    )
    require(sidecar_escape["result"]["isError"] is True, sidecar_escape)

    with tempfile.TemporaryDirectory() as external:
        outside = pathlib.Path(external) / "outside.json"
        (work_dir / "dangling.json").symlink_to(outside)
        result = client.call(
            "tools/call",
            {"name": "sidecar", "arguments": {"out": "dangling.json"}},
        )["result"]
        require(result["isError"] and not outside.exists(), result)

    comp = client.call(
        "completion/complete",
        {
            "ref": {"type": "ref/prompt", "name": "scaffold_chart"},
            "argument": {"name": "lib", "value": "re"},
            "context": {"arguments": {"lang": "ts"}},
        },
    )["result"]
    require("recharts" in comp["completion"]["values"], comp)


def check_mcp_stdio(
    bin_path: str,
    work_dir: pathlib.Path,
    png_before: pathlib.Path,
    baseline: bytes,
) -> None:
    with subprocess.Popen(
        [bin_path, "mcp", "--root", str(work_dir)],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    ) as mcp_proc:
        try:
            client = McpStdioClient(mcp_proc)
            check_mcp_discovery_and_tools(bin_path, client, work_dir, png_before, baseline)
            check_mcp_tasks_and_surfaces(client, work_dir)
        finally:
            if mcp_proc.stdin is not None:
                mcp_proc.stdin.close()
            mcp_proc.wait(timeout=5)


def check_mcp_legacy(bin_path: str, work_dir: pathlib.Path) -> None:
    legacy_reqs = (
        "\n".join(
            [
                json.dumps(
                    {
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "initialize",
                        "params": {
                            "protocolVersion": "2025-11-25",
                            "capabilities": {},
                            "clientInfo": {"name": "legacy", "version": "1.0"},
                        },
                    }
                ),
                json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                json.dumps({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
            ]
        )
        + "\n"
    )
    out = subprocess.check_output(
        [bin_path, "mcp", "--root", str(work_dir)],
        input=legacy_reqs,
        text=True,
    )
    legacy_lines = [json.loads(line) for line in out.splitlines() if line.strip()]
    require(legacy_lines[0]["result"]["protocolVersion"] == "2025-11-25", legacy_lines)
    require(len(legacy_lines[1]["result"]["tools"]) == len(EXPECTED_MCP_TOOLS), legacy_lines)


def post_status(url: str, payload: bytes, headers: dict[str, str]) -> tuple[int, str]:
    req = urllib.request.Request(url, data=payload, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            return resp.status, resp.read().decode()
    except urllib.error.HTTPError as exc:
        return exc.code, exc.read().decode(errors="replace")


@contextmanager
def http_server(http_cmd: list[str], host: str, env: dict[str, str]) -> Generator[int]:
    with subprocess.Popen(
        [*http_cmd, host],
        env=env,
        stderr=subprocess.PIPE,
        text=True,
    ) as proc:
        try:
            if proc.stderr is None or not select.select([proc.stderr], [], [], 30)[0]:
                message = f"HTTP startup timed out on {host}"
                raise AssertionError(message)
            line = proc.stderr.readline()
            bound = re.search(r"listening on http://[0-9.]+:(\d+)/mcp", line)
            require(bound, f"HTTP startup failed on {host}: {line}")
            if bound is None:
                message = f"HTTP startup failed on {host}: {line}"
                raise AssertionError(message)
            yield int(bound[1])
        finally:
            proc.terminate()
            proc.wait(timeout=10)


def check_mcp_http(bin_path: str, work_dir: pathlib.Path) -> None:
    stripped = {"XPV_MCP_AUTH_TOKEN", "XPV_MCP_ALLOWED_HOSTS", "XPV_MCP_ALLOWED_ORIGINS"}
    base_env = {k: v for k, v in os.environ.items() if k not in stripped}
    http_cmd = [
        bin_path,
        "mcp",
        "--root",
        str(work_dir),
        "--transport",
        "http",
        "--port",
        "0",
        "--host",
    ]

    for host, env in [
        ("198.51.100.1", base_env),
        ("127.0.0.1", dict(base_env, XPV_MCP_ALLOWED_HOSTS="remote.example")),
    ]:
        try:
            denied = subprocess.run(
                [*http_cmd, host],
                env=env,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
        except subprocess.TimeoutExpired as exc:
            message = f"HTTP did not refuse unauthenticated configuration on {host}: {exc.stderr}"
            raise AssertionError(message) from exc
        require(
            denied.returncode != 0 and "requires an authentication token" in denied.stderr,
            denied,
        )

    payload = json.dumps(
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "server/discover",
            "params": {"_meta": MCP_META},
        }
    ).encode()
    base_headers = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
        "MCP-Protocol-Version": "2026-07-28",
        "Mcp-Method": "server/discover",
    }

    with http_server(http_cmd, "127.0.0.1", base_env) as lb_port:
        lb_url = f"http://127.0.0.1:{lb_port}/mcp"
        code, body = post_status(lb_url, payload, base_headers)
        require(code == 200 and "2026-07-28" in body, (code, body))
        require(post_status(lb_url, payload, dict(base_headers, Host="evil.example"))[0] == 403)
        require(
            post_status(lb_url, payload, dict(base_headers, Origin="https://evil.example"))[0]
            == 403
        )
        require(post_status(lb_url, payload, dict(base_headers, Origin="null"))[0] == 403)

    smoke_auth = "smoke-fixture-credential"
    http_env = dict(
        base_env,
        XPV_MCP_AUTH_TOKEN=smoke_auth,
        XPV_MCP_ALLOWED_HOSTS="remote.example",
        XPV_MCP_ALLOWED_ORIGINS="https://trusted.example:443",
    )
    with http_server(http_cmd, "0.0.0.0", http_env) as port:  # noqa: S104
        url = f"http://127.0.0.1:{port}/mcp"
        auth_headers = dict(base_headers, Authorization=f"Bearer {smoke_auth}")
        require(post_status(url, payload, base_headers)[0] == 401)
        code, body = post_status(url, payload, auth_headers)
        require(code == 200 and "2026-07-28" in body, (code, body))
        code, body = post_status(url, payload, dict(auth_headers, Host=f"remote.example:{port}"))
        require(code == 200 and "2026-07-28" in body, (code, body))
        require(post_status(url, payload, dict(auth_headers, Host="evil.example"))[0] == 403)
        require(
            post_status(url, payload, dict(auth_headers, Origin="https://evil.example"))[0] == 403
        )
        code, body = post_status(
            url,
            payload,
            dict(auth_headers, Host=f"remote.example:{port}", Origin="https://trusted.example"),
        )
        require(code == 200 and "2026-07-28" in body, (code, body))


def default_xpv_bin() -> str:
    return os.environ.get("XPV_BIN") or str(
        pathlib.Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "debug" / "xpv"
    )


def main(argv: list[str]) -> int:
    bin_path = argv[1] if len(argv) > 1 else default_xpv_bin()
    check_sidecar(bin_path)
    with tempfile.TemporaryDirectory() as tmp:
        work_dir = pathlib.Path(tmp)
        check_starters_and_static(bin_path, work_dir)
        png_before, baseline = check_cli_chrome_and_ansi(bin_path, work_dir)
        check_mcp_stdio(bin_path, work_dir, png_before, baseline)
        check_mcp_legacy(bin_path, work_dir)
        check_mcp_http(bin_path, work_dir)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
