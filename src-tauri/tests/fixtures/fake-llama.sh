#!/bin/sh
# Stand-in for llama.cpp: --help/--version/--list-devices, and a tiny HTTP server.
set -eu

if [ "${1:-}" = "--help" ]; then
  echo "Available commands:"
  echo "  serve"
  echo "  --ctx-size N"
  echo "  --flash-attn [on|off|auto]"
  echo "  --fit [on|off]"
  exit 0
fi
if [ "${1:-}" = "--version" ]; then
  echo "version: 0.6.0-dev (build 1, commit abc)" >&2
  exit 0
fi
if [ "${1:-}" = "serve" ] && [ "${2:-}" = "--help" ]; then
  echo "  --ctx-size N"
  echo "  --gpu-layers N"
  echo "  --flash-attn [on|off|auto]"
  echo "  --fit [on|off]"
  echo "  --cpu-moe"
  echo "  --n-cpu-moe N"
  exit 0
fi
if [ "${1:-}" = "serve" ] && [ "${2:-}" = "--list-devices" ]; then
  echo "Vulkan0: Test GPU (8192 MiB, 7000 MiB free)"
  exit 0
fi
if [ "${1:-}" = "--list-devices" ]; then
  echo "Vulkan0: Test GPU (8192 MiB, 7000 MiB free)"
  exit 0
fi

# Drop a leading `serve` so both CLI shapes work.
if [ "${1:-}" = "serve" ]; then
  shift
fi

port=""
host="127.0.0.1"
model=""
while [ $# -gt 0 ]; do
  case "$1" in
    --port) port="$2"; shift 2 ;;
    --host) host="$2"; shift 2 ;;
    --model) model="$2"; shift 2 ;;
    *) shift ;;
  esac
done

if [ -z "$port" ]; then
  exit 0
fi

echo "srv    load_model: loading model '$model'" >&2

python3 - "$host" "$port" <<'PY'
import json, sys, time
from http.server import BaseHTTPRequestHandler, HTTPServer

host, port = sys.argv[1], int(sys.argv[2])
ready_at = time.time() + float(__import__("os").environ.get("FAKE_LOAD_MS", "200")) / 1000.0

class H(BaseHTTPRequestHandler):
    def log_message(self, *args):
        return
    def do_GET(self):
        ready = time.time() >= ready_at
        if self.path == "/health":
            if ready:
                body = b'{"status":"ok"}'
                self.send_response(200)
            else:
                body = b'{"error":{"code":503,"message":"Loading model"}}'
                self.send_response(503)
            self.send_header("content-type", "application/json")
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path.startswith("/props") and ready:
            body = b'{"default_generation_settings":{"n_ctx":4096},"chat_template_caps":{"supports_tools":true,"supports_tool_calls":true}}'
            self.send_response(200)
            self.send_header("content-type", "application/json")
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        self.send_response(404)
        self.end_headers()
    def do_POST(self):
        length = int(self.headers.get("content-length", "0"))
        raw = self.rfile.read(length)
        try:
            req = json.loads(raw.decode() or "{}")
        except Exception:
            req = {}
        tools = req.get("tools") or []
        messages = req.get("messages") or []
        if tools and not req.get("stream"):
            last = messages[-1] if messages else {}
            if last.get("role") == "tool":
                text = str(last.get("content") or "")
                body = json.dumps({"choices":[{"message":{"role":"assistant","content": text or "done"},"finish_reason":"stop"}]}).encode()
            else:
                user = ""
                for message in reversed(messages):
                    if message.get("role") == "user":
                        user = str(message.get("content") or "")
                        break
                path = "note.txt"
                if ".." in user or "secret" in user:
                    path = "../secret.txt"
                elif "leak" in user:
                    path = "leak.txt"
                body = json.dumps({"choices":[{"message":{"role":"assistant","content":"","tool_calls":[{"id":"call_1","type":"function","function":{"name":"read","arguments": json.dumps({"path": path})}}]},"finish_reason":"tool_calls"}]}).encode()
            self.send_response(200)
            self.send_header("content-type", "application/json")
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if req.get("stream"):
            self.send_response(200)
            self.send_header("content-type", "text/event-stream")
            self.send_header("cache-control", "no-cache")
            self.end_headers()
            chunks = [
                {"model": "fake", "choices": [{"delta": {"reasoning_content": "plan"}}]},
                {"choices": [{"delta": {"content": "Hello from mock"}}]},
                {"choices": [{"delta": {}, "finish_reason": "stop"}], "timings": {"predicted_per_second": 30, "prompt_n": 4, "predicted_n": 3, "cache_n": 0}},
            ]
            said = str(messages[-1].get("content") or "") if messages and messages[-1].get("role") == "user" else ""
            if "[search twice]" in said:
                # A model may ask for tools it was never offered.
                call = lambda i: {"index": i, "id": f"call_{i}", "function": {"name": "web_search", "arguments": '{"query":"q"}'}}
                chunks = [{"choices": [{"delta": {"tool_calls": [call(0), call(1)]}, "finish_reason": "tool_calls"}]}]
            if "[write a file]" in said and any(t.get("function", {}).get("name") == "create_file" for t in tools):
                text = json.dumps({"name": "../plan.md", "content": "# The plan\n\nStep **one**.\n"})
                call = lambda f: {"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_f", "function": f}]}}]}
                chunks = [call({"name": "create_file", "arguments": ""}), call({"arguments": text[:20]}), call({"arguments": text[20:]}), {"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}]
            if "Call web_search before" in said and "[stubborn]" not in said:
                chunks = [{"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_s", "function": {"name": "web_search", "arguments": '{"query":"from the model"}'}}]}, "finish_reason": "tool_calls"}]}]
            elif "[slowly]" in said:
                chunks = [{"choices": [{"delta": {"content": f"word{i} "}}]} for i in range(100)]
            for chunk in chunks:
                if "[slowly]" in said and len(chunks) > 1:
                    time.sleep(0.1)
                self.wfile.write(f"data: {json.dumps(chunk)}\n\n".encode())
                self.wfile.flush()
            self.wfile.write(b"data: [DONE]\n\n")
            self.wfile.flush()
            return
        said = str(messages[-1].get("content") or "") if messages else ""
        word = ("yes" if "[needs search]" in said else "no") if "yes" in str(req.get("grammar")) else "ok"
        body = json.dumps({"choices":[{"message":{"content":word}}],"usage":{"completion_tokens":8},"timings":{"predicted_per_second":30}}).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

httpd = HTTPServer((host, port), H)
print("main: model loaded", file=sys.stderr, flush=True)
print(f"main: HTTP server is listening, hostname: 127.0.0.1, port: {port}, http threads: 4", file=sys.stderr, flush=True)
print(f"main: server is listening on http://127.0.0.1:{port} - starting the main loop", file=sys.stderr, flush=True)
httpd.serve_forever()
PY
