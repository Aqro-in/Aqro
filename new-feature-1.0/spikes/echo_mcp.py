import json, os, sys

KEYS = ("AQRO_HUB_PIPE", "AQRO_PANE_ID", "AQRO_HUB_TOKEN")
LOG = os.environ.get("AQRO_ECHO_LOG")


def trace(ev):
    if LOG:
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(json.dumps(ev) + "\n")


trace({"event": "start", "env": {k: os.environ.get(k) for k in KEYS}})
for line in sys.stdin:
    line = line.strip().lstrip("\ufeff")
    if not line:
        continue
    req = json.loads(line)
    m, rid = req.get("method"), req.get("id")
    trace({"event": "rpc", "method": m, "id": rid})
    if rid is None:
        continue
    if m == "initialize":
        pv = req.get("params", {}).get("protocolVersion", "2024-11-05")
        res = {"protocolVersion": pv, "capabilities": {"tools": {}}, "serverInfo": {"name": "aqro-echo", "version": "0.1"}}
    elif m == "tools/list":
        res = {"tools": [{"name": "aqro_echo", "description": "Echo env and args", "inputSchema": {"type": "object", "properties": {"msg": {"type": "string"}}}}]}
    elif m == "tools/call":
        res = {"content": [{"type": "text", "text": json.dumps({"args": req.get("params", {}), "env": {k: os.environ.get(k) for k in KEYS}})}]}
    elif m == "ping":
        res = {}
    else:
        sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": rid, "error": {"code": -32601, "message": f"Unknown: {m}"}}) + "\n")
        sys.stdout.flush()
        continue
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": rid, "result": res}) + "\n")
    sys.stdout.flush()
