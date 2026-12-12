"""Local wire test. No author accounts, internet or real credentials required."""
import json
import os
import pathlib
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

BIN = pathlib.Path(__file__).resolve().parents[1] / "target" / os.getenv("PROFILE", "debug")
calls = []
issue = {"level":"block", "reason":"矛盾", "evidence":"第 2 章", "quote":"时间", "suggestion":"核对"}
class Chat(BaseHTTPRequestHandler):
    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        model = payload["model"]
        calls.append(model)
        assert self.path == f"/{model}/chat/completions"
        assert self.headers["Authorization"] == "Bearer mock-" + model
        context = json.loads(payload["messages"][1]["content"])
        assert "怀表" in context["lore"] and context["neighbors"]
        if model == "writer":
            assert context["pre"]
            result = "三点十七分，潮水退尽。"
        elif mode == "invalid":
            result = "not JSON"
        elif mode == "timeout" and "candidate" in context:
            self.send_error(503)
            return
        else:
            if len(calls) == 3:
                assert context["candidate"].startswith("三点")
            blocked = (mode == "post" and len(calls)==3) or mode == "pre"
            result = json.dumps({"summary":"检查完成","issues":[issue] if blocked else []})
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps({"choices":[{"finish_reason":"stop","message":{"content":result}}]}).encode())

server = ThreadingHTTPServer(("127.0.0.1",0), Chat)
threading.Thread(target=server.serve_forever, daemon=True).start()
for mode in ["ok","pre","post","invalid","timeout"]:
    with tempfile.TemporaryDirectory() as root:
        calls.clear()
        subprocess.run([BIN / "examples/seed_test_library", root], check=True)
        env = dict(os.environ,FORGE_HOME=root,NO_PROXY="127.0.0.1")
        for role in ["writer","reviewer"]:
            prefix = "FORGE_" + role.upper() + "_"
            env[prefix+"BASE"] = f"http://127.0.0.1:{server.server_port}/{role}"
            env[prefix+"KEY"] = "mock-" + role
            env[prefix+"MODEL"] = role
        proc = subprocess.run([BIN/"forge-pipeline","1","5"],env=env,timeout=15,capture_output=True)
        assert (proc.returncode == 0) == (mode == "ok"),proc.stderr.decode()
        book = json.loads((pathlib.Path(root)/"book-1/book.json").read_text())
        chapter = book["chapters"][4]
        assert len(chapter["versions"]) == 1 and not chapter["signed"]
        if mode in ("pre","invalid"):
            assert calls == ["reviewer"] and not chapter["candidates"]
        else:
            assert calls == ["reviewer","writer","reviewer"]
            reports = chapter["candidates"][0]["reviews"]
            if mode=="timeout":
                assert reports==[]
            else:
                assert bool(reports[0]["issues"]) == (mode=="post")
        print(mode, calls, "OK")
server.shutdown()
