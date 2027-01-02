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
# Its graphics are part of the processor, and the slower of the two.
if [ "${GGML_VK_VISIBLE_DEVICES-shown}" ]; then hidden=""; speed=4; else hidden=1; speed=12; fi
if [ "${1:-}" = "bench" ] && [ "${2:-}" = "--list-devices" ] && [ -z "$hidden" ]; then
  echo "ggml_vulkan: 0 = Test GPU (Test) | uma: 1 | fp16: 1" >&2
fi
if [ "${1:-}" = "--list-devices" ] || [ "${2:-}" = "--list-devices" ]; then
  if [ "$hidden" ]; then echo "(none)"; else echo "Vulkan0: Test GPU (8192 MiB, 7000 MiB free)"; fi
  exit 0
fi
if [ "${1:-}" = "bench" ]; then
  echo "[{\"n_prompt\":128,\"n_gen\":0,\"avg_ts\":40},{\"n_prompt\":0,\"n_gen\":32,\"avg_ts\":$speed}]"
  exit 0
fi

# Drop a leading `serve` so both CLI shapes work.
if [ "${1:-}" = "serve" ]; then
  shift
fi

port=""
host="127.0.0.1"
model=""
preset=""
while [ $# -gt 0 ]; do
  case "$1" in
    --port) port="$2"; shift 2 ;;
    --host) host="$2"; shift 2 ;;
    --model) model="$2"; shift 2 ;;
    --models-preset) preset="$2"; shift 2 ;;
    *) shift ;;
  esac
done

if [ -z "$port" ]; then
  exit 0
fi

echo "srv    load_model: loading model '$model'" >&2

python3 - "$host" "$port" "$preset" <<'PY'
import json, sys, time
from http.server import BaseHTTPRequestHandler, HTTPServer

host, port = sys.argv[1], int(sys.argv[2])
ready_at = time.time() + float(__import__("os").environ.get("FAKE_LOAD_MS", "200")) / 1000.0

# A router: each section of the preset is a model, loaded when asked for.
import re, urllib.parse
router = {name: "unloaded" for name in re.findall(r"^\[(.+)\]$", open(sys.argv[3]).read(), re.M)} if sys.argv[3] else None
loading = {}

class H(BaseHTTPRequestHandler):
    def reply(self, status, value):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def route(self, req=None):
        """True when this was for the router itself."""
        if router is None:
            return False
        for name, at in list(loading.items()):
            if time.time() >= at:
                router[name] = "failed" if "bad" in name else "loaded"
                del loading[name]
        if self.path == "/models":
            self.reply(200, {"data": [{"id": n, "status": {"value": "unloaded" if s == "failed" else s, "failed": s == "failed"}} for n, s in router.items()]})
        elif self.path == "/models/load":
            for name in router:
                router[name] = "unloaded"
            router[req["model"]] = "loading"
            loading[req["model"]] = time.time() + 0.3
            self.reply(200, {"success": True})
        elif self.path.startswith("/props"):
            name = urllib.parse.parse_qs(self.path.partition("?")[2]).get("model", [""])[0]
            if router.get(name) != "loaded":
                self.reply(200, {"default_generation_settings": {"n_ctx": 0}})
            else:
                can = "tools" in name
                body = json.dumps({"default_generation_settings": {"n_ctx": 1000 + len(name)}, "chat_template_caps": {"supports_tools": can, "supports_tool_calls": can, "reasoning_effort_levels": ["low", "high"] if can else []}}).encode()
                # The real one passes a model's answer on in chunks.
                self.send_response(200)
                self.send_header("transfer-encoding", "chunked")
                self.end_headers()
                for part in (body[:20], body[20:], b""):
                    self.wfile.write(b"%x\r\n%s\r\n" % (len(part), part))
        elif req is not None and req.get("model") not in router:
            self.reply(400, {"error": {"message": "model name is missing from the request"}})
        else:
            return False
        return True
    def log_message(self, *args):
        return
    def do_GET(self):
        ready = time.time() >= ready_at
        if self.path != "/health" and self.route():
            return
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
            body = b'{"default_generation_settings":{"n_ctx":4096},"chat_template":"{% if enable_thinking %}<think>{% endif %}","chat_template_caps":{"supports_tools":true,"supports_tool_calls":true}}'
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
        if self.path == "/v1/audio/transcriptions":
            if not self.headers.get("authorization"):
                self.reply(401, {"error": {"message": "Invalid API Key"}})
                return
            at = raw.index(b"data", raw.index(b"WAVE")) + 4
            self.reply(200, {"text": "I heard %.1f seconds." % (int.from_bytes(raw[at:at + 4], "little") / 32000)})
            return
        try:
            req = json.loads(raw.decode() or "{}")
        except Exception:
            req = {}
        if self.route(req):
            return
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
                name, args = "read", {"path": path}
                if user.startswith("Call "):
                    name, args = user.split(" ")[1], {"text": "from the run", "token": "hunter2"}
                if user.startswith("Look up "):
                    name, args = "library_docs", {"library": user.split(" ")[2], "query": "persist"}
                body = json.dumps({"choices":[{"message":{"role":"assistant","content":"","tool_calls":[{"id":"call_1","type":"function","function":{"name": name,"arguments": json.dumps(args)}}]},"finish_reason":"tool_calls"}]}).encode()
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
            if "[how long]" in said:
                limit = req.get("thinking_budget_tokens")
                chunks = [{"choices": [{"delta": {"content": f"I may think for {limit} tokens." if limit else "I think as long as I like."}}]}, {"choices": [{"delta": {}, "finish_reason": "stop"}]}]
            if "[search twice]" in said:
                # A model may ask for tools it was never offered.
                call = lambda i: {"index": i, "id": f"call_{i}", "function": {"name": "web_search", "arguments": '{"query":"q"}'}}
                chunks = [{"choices": [{"delta": {"tool_calls": [call(0), call(1)]}, "finish_reason": "tool_calls"}]}]
            if "[write a file]" in said and any(t.get("function", {}).get("name") == "create_file" for t in tools):
                text = json.dumps({"name": "../plan.md", "content": "# The plan\n\nStep **one**.\n"})
                call = lambda f: {"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_f", "function": f}]}}]}
                chunks = [call({"name": "create_file", "arguments": ""}), call({"arguments": text[:20]}), call({"arguments": text[20:]}), {"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}]
            if "[my documents]" in said and any(t.get("function", {}).get("name") == "search_documents" for t in tools):
                asked = {"name": "search_documents", "arguments": json.dumps({"query": said.replace("[my documents]", "").strip()})}
                chunks = [{"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_d", "function": asked}]}, "finish_reason": "tool_calls"}]}]
            wanted = re.match(r"Call (\w+__\w+)", said)
            if wanted and any(t.get("function", {}).get("name") == wanted.group(1) for t in tools):
                asked = {"name": wanted.group(1), "arguments": json.dumps({"text": "from the chat", "token": "hunter2"})}
                chunks = [{"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_o", "function": asked}]}, "finish_reason": "tool_calls"}]}]
            if "Call web_search before" in said and "[stubborn]" not in said:
                chunks = [{"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_s", "function": {"name": "web_search", "arguments": '{"query":"from the model"}'}}]}, "finish_reason": "tool_calls"}]}]
            elif "[slowly]" in said:
                chunks = [{"choices": [{"delta": {"content": f"word{i} "}}]} for i in range(100)]
            if "[a page]" in said:
                page = '# Title\n\nSome **bold** text.\n\n<img src="x" onerror="window.hacked = 1"><script>window.hacked = 1</script>\n\n- one\n- two\n\n```js\nconst a = 1\n```\n\nThe end.'
                chunks = [{"choices": [{"delta": {"content": page[i:i + 4]}}]} for i in range(0, len(page), 4)] + [{"choices": [{"delta": {"content": " "}}]}] * 20
            for chunk in chunks:
                if "[a page]" in said:
                    time.sleep(0.02)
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
