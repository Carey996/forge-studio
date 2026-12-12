"""Loopback wire tests for built-in agents, private stdin routes and concurrent reviews."""

import json
import os
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

BIN = Path(__file__).resolve().parents[1] / "target" / os.getenv("PROFILE", "debug")
calls = []
secret = "mock-private-key"


class API(BaseHTTPRequestHandler):
    def do_POST(self):
        model = self.path.split("/")[1]
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert payload["model"] == model and self.path == f"/{model}/chat/completions"
        assert self.headers.get("Authorization") == (
            "Bearer " + secret + model if model != "anon" else None
        )
        context = json.loads(payload["messages"][1]["content"])
        calls.append(model)
        if model == "author":
            assert "pre" in context
            result = "新的候选稿。"
        else:
            if mode in ("parallel", "blocked", "partial", "post-failed"):
                barrier.wait(timeout=5)  # fails if two reviews are run serially
            if mode == "probe":
                assert "怀表" not in str(context)
            if model == "second" and (
                mode == "partial" or mode == "post-failed" and "candidate" in context
            ):
                self.send_error(401, secret)
                return
            issues = []
            if mode == "blocked" and model == "second":
                issues.append(
                    {
                        "level": "block",
                        "reason": "时间冲突",
                        "evidence": "第2章",
                        "suggestion": "修订",
                        "quote": "怀表",
                    }
                )
            result = json.dumps({"summary": model + " 审核完成", "issues": issues})
        self.send_response(200)
        self.end_headers()
        self.wfile.write(
            json.dumps(
                {"choices": [{"message": {"content": result}, "finish_reason": "stop"}]}
            ).encode()
        )


server = ThreadingHTTPServer(("127.0.0.1", 0), API)
threading.Thread(target=server.serve_forever, daemon=True).start()


def route(name):
    return {
        "name": "接口-" + name,
        "model": name,
        "endpoint": f"http://127.0.0.1:{server.server_port}/{name}/chat/completions",
        "key": "" if name == "anon" else secret + name,
    }


for mode in (
    "parallel",
    "blocked",
    "partial",
    "post-failed",
    "probe",
    "cli-writer",
    "cli-reviewer",
):
    with tempfile.TemporaryDirectory() as folder:
        calls.clear()
        root = Path(folder)
        barrier = threading.Barrier(2)
        env = {k: v for k, v in os.environ.items() if not k.startswith("FORGE_")}
        env.update(
            FORGE_HOME=folder,
            FORGE_API_PIPE="1",
            FORGE_CLI_DIR=folder,
            NO_PROXY="127.0.0.1",
        )
        routes = {"WRITER": route("author"), "REVIEWER": route("first")}
        task = "generate"
        if mode == "probe":
            routes = {"REVIEWER": route("anon")}
            task = "probe"
        elif mode.startswith("cli"):
            cli = root / "codex"
            cli.write_text("""#!/usr/bin/python3
import os,sys,json
prompt=sys.stdin.read()
assert 'mock-private-key' not in (prompt+str(os.environ)+str(sys.argv))
assert '怀表' in prompt
if '小说主笔' in prompt: print('外部主笔的候选稿。')
else: print(json.dumps(dict(summary='外部复核',issues=[])))
""")
            cli.chmod(0o700)
            role = mode.split("-")[1].upper()
            del routes[role]
            env[f"FORGE_{role}_CLI"] = "codex"
        else:
            routes["SECONDARY"] = route("second")
            env["FORGE_PARALLEL"] = "1"
        if task != "probe":
            subprocess.run([BIN / "examples/seed_test_library", root], check=True)
        proc = subprocess.run(
            [BIN / "forge-pipeline", "1", "5", task],
            env=env,
            input=json.dumps(routes),
            capture_output=True,
            text=True,
            timeout=20,
        )
        assert secret not in proc.stdout + proc.stderr
        assert (proc.returncode == 0) == (
            mode not in ("blocked", "partial", "post-failed")
        ), proc.stderr
        if mode == "probe":
            assert calls == ["anon"] and not (root / "book-1").exists()
            continue
        text = (root / "book-1/book.json").read_text()
        assert secret not in text and "127.0.0.1" not in text
        ch = json.loads(text)["chapters"][-1]
        assert len(ch["versions"]) == 1
        if mode == "blocked":
            assert "author" not in calls and not ch["candidates"]
            first, second = ch["pre"][-2:]
            assert first["agent"] == "接口-first · first" and not first["issues"]
            assert second["agent"] == "接口-second · second"
            assert second["issues"][0]["reason"] == "时间冲突"
        elif mode == "partial":
            assert (
                "author" not in calls and len(ch["pre"]) == 1 and not ch["candidates"]
            )
        elif mode == "post-failed":
            assert not ch["candidates"][-1]["reviews"]
        elif mode == "parallel":
            assert sorted(calls) == ["author", "first", "first", "second", "second"]
            reviews = ch["candidates"][-1]["reviews"]
            assert [r["summary"] for r in reviews] == ["first 审核完成", "second 审核完成"]
        else:
            assert calls == (["first", "first"] if mode == "cli-writer" else ["author"])
            assert len(ch["candidates"][-1]["reviews"]) == 1
server.shutdown()
print("API profiles, concurrent reviews, error handling, mixed CLI/API OK")
