"""Offline guest fixture. Never log request text, headers or paths."""
import argparse
import json
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

SAMPLE = [
    {"role": "system", "content": "Connectivity check. Reply with the single word OK."},
    {"role": "user", "content": "OK"},
]


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        size = int(self.headers.get("Content-Length", 0))
        if not 0 < size <= 1024 * 1024:
            self.send_error(413)
            return
        body = json.loads(self.rfile.read(size))
        messages = body["messages"]
        if "system" in body:
            messages = [{"role": "system", "content": body["system"]}] + messages
        key = self.headers.get("Authorization") or self.headers.get("x-api-key")
        text = json.dumps(body, ensure_ascii=False)
        fixed = messages == SAMPLE and set(body) <= {
            "system", "model", "messages", "temperature", "max_tokens"
        }
        self.server.count += 1
        print(json.dumps({
            "request": self.server.count,
            "fixed_sample": fixed,
            "key_present": bool(key),
            "key_changed": bool(self.server.last_key and self.server.last_key != key),
            "canary": any(word in text for word in ("CanaryTerm", "CanaryAlias", "CanaryFile")),
            "target_prompt": "Simplified Chinese" in text,
            "corrected_source": "Cedar will postpone the release" in messages[-1]["content"]
                                and "Lisa" not in text,
            "source_present": "postpone the release" in messages[-1]["content"],
        }), flush=True)
        self.server.last_key = key
        mode = self.server.mode
        if mode == "timeout":
            time.sleep(10)
            return
        answer = "OK" if fixed else "Lisa has 2 APIs"
        if mode == "empty":
            answer = ""
        data = json.dumps({"choices": [{"message": {"content": answer}}],
                           "content": [{"type": "text", "text": answer}]}).encode()
        self.send_response(500 if mode == "error" else 200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--mode", choices=("ok", "empty", "timeout", "error"), default="ok")
    args = parser.parse_args()
    with HTTPServer(("127.0.0.1", args.port), Provider) as server:
        server.count = 0
        server.last_key = None
        server.mode = args.mode
        print(f"http://127.0.0.1:{server.server_port}/v1", flush=True)
        server.serve_forever()
