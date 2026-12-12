"""Optional macOS integration test. Uses installed CLIs, fresh profiles and a loopback model only."""

import json
import os
import pathlib
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

requests = []


class Handler(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", "0")))
        try:
            data = json.loads(body)
        except ValueError:
            data = {}
        requests.append(
            (
                data.get("model"),
                data.get("tools"),
                "怀表" in body.decode(errors="ignore"),
            )
        )
        result = json.dumps(
            {"summary": "本机回环通过", "issues": []}, ensure_ascii=False
        )
        if "小说主笔" in body.decode(errors="ignore"):
            result = "潮水退尽。" + data["model"]
        self.send_response(200)
        r = {
            "id": "chatcmpl-1",
            "created": int(time.time()),
            "model": data.get("model") or "mock",
        }
        if data.get("stream"):
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            for delta, reason in [
                ({"role": "assistant", "content": result}, None),
                ({}, "stop"),
            ]:
                payload = json.dumps(
                    dict(
                        r,
                        object="chat.completion.chunk",
                        choices=[{"index": 0, "delta": delta, "finish_reason": reason}],
                    )
                )
                self.wfile.write(("data: " + payload + "\n\n").encode())
            self.wfile.write(b"data: [DONE]\n\n")
        else:
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(
                json.dumps(
                    dict(
                        r,
                        object="chat.completion",
                        choices=[
                            {
                                "index": 0,
                                "message": {"role": "assistant", "content": result},
                                "finish_reason": "stop",
                            }
                        ],
                    )
                ).encode()
            )


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
base = "http://127.0.0.1:" + str(server.server_port)
dsh = "/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh"
wb = os.path.expanduser(
    "~/Library/Application Support/Forge Studio/clients/workbuddy/node_modules/.bin/codebuddy"
)
assert os.path.isfile(wb) and os.path.isfile(dsh)
with tempfile.TemporaryDirectory() as folder:
    p = pathlib.Path(folder)
    env = {
        "PATH": "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
        "HOME": folder,
        "DSH_HOME": folder + "/.dsh",
        "CODEBUDDY_CONFIG_DIR": folder + "/.codebuddy",
        "CODEBUDDY_BASE_URL": base,
        "CODEBUDDY_API_KEY": "local-only",
        "FORGE_TEST_KEY": "test",
        "LANG": "en_US.UTF-8",
        "FORGE_HOME": folder + "/library",
        "FORGE_CLI_DIR": folder,
    }
    (p / "codebuddy").symlink_to(wb)
    (p / "dsh").symlink_to(dsh)
    subprocess.run(
        [dsh, "headless", "--help"],
        env=env,
        cwd=p,
        stdout=subprocess.DEVNULL,
        check=True,
    )
    profile = p / ".dsh/profiles/headless/cordis.patch.yml"
    profile.write_text(f"""- id: llm-pi-ai
  name: '@deepseek-ai/dsh-llm-pi-ai'
  config:
    providers:
      fixture:
        apiKeyEnv: FORGE_TEST_KEY
        api: openai-completions
        baseURL: {base}/v1
        models:
          - id: forge-test
            name: forge-test
""")
    runner = (
        pathlib.Path(__file__).resolve().parents[1]
        / "target"
        / os.getenv("PROFILE", "debug")
        / "forge-pipeline"
    )

    def run(task, reviewer, writer):
        model = {"dsh": "fixture/forge-test", "codebuddy": "fast-model"}
        env.update(
            FORGE_REVIEWER_CLI=reviewer,
            FORGE_REVIEWER_MODEL=model[reviewer],
            FORGE_WRITER_CLI=writer,
            FORGE_WRITER_MODEL=model[writer],
        )
        requests.clear()
        subprocess.run([runner, "1", "5", task], env=env, cwd=p, check=True, timeout=60)
        assert all(not tools for _, tools, _ in requests), requests
        expected = [reviewer, writer, reviewer] if task == "generate" else [reviewer]
        assert [r[0] for r in requests] == [
            model[c].split("/")[-1] for c in expected
        ], requests
        if task == "probe":
            assert not any(r[2] for r in requests)
            assert not (p / "library").exists()
            return
        book = json.loads((p / "library/book-1/book.json").read_text())
        chapter = book["chapters"][4]
        assert len(chapter["versions"]) == 1
        candidate = chapter["candidates"][-1]
        assert (
            p / "library/book-1/稿件" / (candidate["body"] + ".md")
        ).read_text() == "潮水退尽。" + model[writer].split("/")[-1]
        assert candidate["agent"] == writer + "/" + model[writer]
        assert candidate["reviews"][-1]["agent"] == reviewer + "/" + model[reviewer]
        assert candidate["reviews"][-1]["summary"] == "本机回环通过"

    for a, b in [("dsh", "codebuddy"), ("codebuddy", "dsh")]:
        run("probe", a, b)
    subprocess.run([runner.parent / "examples/seed_test_library", p / "library"], check=True)
    for a, b in [("dsh", "codebuddy"), ("codebuddy", "dsh")]:
        run("generate", a, b)
    print("DSH + WorkBuddy Code loopback OK")
