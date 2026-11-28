"""A stand-in for a local model engine's server, for Harlo's tests.

    python3 -I tools/fake-engine.py --port <port> --model <id> [options]

It answers what Harlo asks an engine's server on the loopback address:

GET  /health, /api/version   that it's up
GET  /v1/models              its models, each with its context where given
GET  /props                  the context, as llama.cpp tells it
GET  /api/tags               its models, as Ollama lists them
POST /api/pull               gets a model, as Ollama does, in two steps
POST /v1/chat/completions    "blue.", streamed (SSE) or plain JSON
GET  /args                   how it was started: {"was": ..., "env": {...}}

Options:

    --port <n>           the port to listen on
    --model <id>         the model it serves
    --context <n>        that model's context, in tokens
    --kind ollama        serves the models named in --state, one a line,
                         and adds the ones it's asked to pull
    --state <file>       where an Ollama stand-in keeps its models
    --config-json <file> port, model and context from a Basalt settings file
    --config-toml <file> the same from an NInfer settings file
    --was <text>         the command line the engine's program was given
    --slow <seconds>     waits that long before listening, as a model loading
"""

import json
import os
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def option(name, default=None):
    """The value after `name` on the command line, or `default`."""
    args = sys.argv[1:]
    return args[args.index(name) + 1] if name in args else default


PORT = int(option("--port", "0"))
MODEL = option("--model", "stand-in")
CONTEXT = int(option("--context", "0") or 0)
KIND = option("--kind", "openai")
STATE = option("--state")
WAS = option("--was", "")

if option("--config-json"):
    with open(option("--config-json"), encoding="utf-8") as file:
        settings = json.load(file)
    PORT = int(settings["server"]["port"])
    # A numbered settings file lists its models; one from before names the
    # one model among the server's own settings.
    if settings.get("version", 1) >= 2:
        MODEL = settings["models"][0]["alias"]
        CONTEXT = int(settings["models"][0]["max-context"])
    else:
        MODEL = settings["server"]["alias"]
        CONTEXT = int(settings["engine"]["max-context"])
if option("--config-toml"):
    import tomllib

    with open(option("--config-toml"), "rb") as file:
        settings = tomllib.load(file)
    PORT = int(settings["server"]["port"])
    MODEL = settings["server"]["model_id"]
    CONTEXT = int(settings["engine"]["max_context"])

# What of the environment a test may want to see.
SHOWN = [
    "OLLAMA_HOST",
    "OLLAMA_CONTEXT_LENGTH",
    "HF_HUB_OFFLINE",
    "VLLM_NO_USAGE_STATS",
    "DO_NOT_TRACK",
    "LD_LIBRARY_PATH",
]


def models():
    """The models served: the one named, or what an Ollama stand-in has."""
    if KIND != "ollama":
        return [MODEL]
    try:
        with open(STATE, encoding="utf-8") as file:
            return [line.strip() for line in file if line.strip()]
    except OSError:
        return []


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def send_json(self, value, status=200):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path in ("/health", "/api/version"):
            self.send_json({"status": "ok", "version": "0.0.0"})
        elif path == "/v1/models":
            data = []
            for name in models():
                entry = {"id": name, "object": "model"}
                if CONTEXT and KIND != "ollama":
                    entry["max_model_len"] = CONTEXT
                data.append(entry)
            self.send_json({"object": "list", "data": data})
        elif path == "/props":
            self.send_json({"default_generation_settings": {"n_ctx": CONTEXT}})
        elif path == "/api/tags":
            self.send_json({"models": [{"name": name} for name in models()]})
        elif path == "/args":
            env = {name: os.environ[name] for name in SHOWN if name in os.environ}
            self.send_json({"was": WAS, "env": env})
        else:
            self.send_json({"error": "not found"}, 404)

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(length) or b"{}")
        path = self.path.split("?")[0]
        if path == "/api/pull":
            self.pull(body.get("model") or body.get("name") or "")
        elif path == "/v1/chat/completions":
            self.chat(body)
        else:
            self.send_json({"error": "not found"}, 404)

    def pull(self, name):
        steps = [
            {"status": "pulling manifest"},
            {"status": "pulling", "total": 1000, "completed": 500},
            {"status": "pulling", "total": 1000, "completed": 1000},
            {"status": "success"},
        ]
        if name.startswith("missing"):
            steps = [{"error": "pull model manifest: file does not exist"}]
        elif name not in models():
            with open(STATE, "a", encoding="utf-8") as file:
                file.write(name + "\n")
        body = "".join(json.dumps(step) + "\n" for step in steps).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/x-ndjson")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def chat(self, body):
        model = body.get("model", MODEL)
        if not body.get("stream"):
            self.send_json(
                {
                    "id": "chatcmpl-stand-in",
                    "object": "chat.completion",
                    "model": model,
                    "choices": [
                        {
                            "index": 0,
                            "message": {"role": "assistant", "content": "blue."},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": {"prompt_tokens": 9, "completion_tokens": 2, "total_tokens": 11},
                }
            )
            return

        def chunk(delta, finish=None):
            return {
                "id": "chatcmpl-stand-in",
                "object": "chat.completion.chunk",
                "model": model,
                "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
            }

        events = [
            chunk({"role": "assistant", "content": ""}),
            chunk({"content": "blue."}),
            chunk({}, "stop"),
            {
                "id": "chatcmpl-stand-in",
                "object": "chat.completion.chunk",
                "model": model,
                "choices": [],
                "usage": {"prompt_tokens": 9, "completion_tokens": 2, "total_tokens": 11},
            },
        ]
        text = "".join(f"data: {json.dumps(event)}\n\n" for event in events)
        payload = (text + "data: [DONE]\n\n").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


def main():
    slow = float(option("--slow", "0"))
    if slow:
        print("Loading the model", flush=True)
        time.sleep(slow)
    server = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    print(f"serving {MODEL} on 127.0.0.1:{PORT}", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
