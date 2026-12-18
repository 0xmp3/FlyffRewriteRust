"""Calls the live MCP harness (ours-agent) from a shell, without registering it as an MCP server anywhere.

The server must run with [agent] on = true in <home>/ours.toml (port 8090 unless [agent] port says otherwise).
[agent] port = 0 (any free port) is meant for tests: this script does not find that port by itself. Read it from
the server log line "MCP harness on http://127.0.0.1:<port>/mcp" and pass it with --port.

    python -I tools/mcp/call.py --list                       every tool with its arguments
    python -I tools/mcp/call.py actor_spawn '{"name": "Buddy", "near": "MyChar"}'
    python -I tools/mcp/call.py observe '{"actor": "Buddy"}'
    python -I tools/mcp/call.py --port 8091 actor_list

Prints the tool's answer (JSON) and exits 1 when the answer is an error. Standard library only.
"""

import json
import sys
import time
import urllib.error
import urllib.request


def post(port, msg):
    req = urllib.request.Request(
        f"http://127.0.0.1:{port}/mcp",
        data=json.dumps(msg).encode(),
        headers={"Content-Type": "application/json", "Accept": "application/json, text/event-stream"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=300) as r:
        body = r.read().decode()
        return json.loads(body) if body else None


def main(argv):
    port = 8090
    if len(argv) >= 2 and argv[0] == "--port":
        port = int(argv[1])
        argv = argv[2:]
    if not argv:
        print(__doc__)
        return 2
    try:
        post(port, {"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "call.py", "version": "1"}}})
    except (urllib.error.URLError, ConnectionError) as e:
        print(f"no MCP harness on 127.0.0.1:{port} ({e}); is the server running with [agent] on = true?")
        return 2
    if argv[0] == "--list":
        tools = post(port, {"jsonrpc": "2.0", "id": 1, "method": "tools/list"})["result"]["tools"]
        for t in tools:
            props = t["inputSchema"].get("properties", {})
            req = set(t["inputSchema"].get("required", []))
            args = ", ".join(k if k in req else k + "?" for k in props)
            print(f"{t['name']}({args})\n    {t['description']}")
        return 0
    name = argv[0]
    args = json.loads(argv[1]) if len(argv) > 1 else {}
    t0 = time.perf_counter()
    r = post(port, {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name, "arguments": args}})
    wall = (time.perf_counter() - t0) * 1000
    if "error" in r:
        print(json.dumps(r["error"], indent=2))
        return 1
    res = r["result"]
    print(res["content"][0]["text"])
    print(f"({'error' if res.get('isError') else 'ok'}, {wall:.0f} ms round trip)", file=sys.stderr)
    return 1 if res.get("isError") else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
