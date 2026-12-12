"""Exercise Google's Gemini CLI against a disposable, local Gemini API stub."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading

root = Path(__file__).resolve().parents[1]
binary = root / "target" / os.getenv("PROFILE", "debug") / "forge-pipeline"
gemini = Path(shutil.which("gemini") or Path.home() / "Library/Application Support/Forge Studio/clients/gemini/node_modules/.bin/gemini")
assert gemini.is_file(), "Gemini CLI required"
requests = []


class Stub(BaseHTTPRequestHandler):
    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["content-length"])))
        prompt = json.dumps(data["contents"], ensure_ascii=False)
        writer = "小说主笔" in prompt
        # The CLI can send an empty functionDeclarations wrapper.
        tools = [tool for tool in data.get("tools", []) if tool != {"functionDeclarations": []}]
        requests.append((self.path, writer, bool(tools), "怀表" in prompt))
        text = "停在三点十七分的铜怀表。" if writer else json.dumps(
            {"summary": "已核对时间", "issues": []}, ensure_ascii=False)
        reply = {"candidates": [{"content": {"role": "model", "parts": [{"text": text}]},
                                  "finishReason": "STOP", "index": 0}],
                 "usageMetadata": {"promptTokenCount": 8, "candidatesTokenCount": 5, "totalTokenCount": 13}}
        result = json.dumps(reply, ensure_ascii=False)
        stream = "streamGenerateContent" in self.path
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream" if stream else "application/json")
        self.end_headers()
        self.wfile.write((("data: " + result + "\n\n") if stream else result).encode())


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Stub) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    home = Path(tmp)
    (home / ".gemini").mkdir()
    settings = {"security": {"auth": {"selectedType": "gemini-api-key"}},
                "general": {"enableAutoUpdate": False}}
    (home / ".gemini/settings.json").write_text(json.dumps(settings))
    env = dict(PATH=os.environ["PATH"], HOME=tmp, GEMINI_CLI_HOME=tmp,
               FORGE_CLI_DIR=str(gemini.parent), FORGE_HOME=str(home / "books"),
               GEMINI_API_KEY="local-fixture", NO_PROXY="127.0.0.1", LANG="en_US.UTF-8",
               GOOGLE_GEMINI_BASE_URL=f"http://127.0.0.1:{server.server_port}",
               FORGE_WRITER_CLI="gemini", FORGE_WRITER_MODEL="pro",
               FORGE_REVIEWER_CLI="gemini", FORGE_REVIEWER_MODEL="flash")
    subprocess.run([binary.parent / "examples/seed_test_library", home / "books"], check=True)
    subprocess.run([binary, "1", "5", "generate"], cwd=tmp, env=env, timeout=65, check=True)
    assert [writer for _, writer, _, manuscript in requests if manuscript] == [False, True, False], requests
    assert all(not tools for _, _, tools, _ in requests), requests
    book = json.loads((home / "books/book-1/book.json").read_text())
    proposal = book["chapters"][4]["candidates"][0]
    assert proposal["agent"] == "gemini/pro"
    assert proposal["reviews"][0]["agent"] == "gemini/flash"
    assert (home / "books/book-1/稿件" / (proposal["body"] + ".md")).read_text() == "停在三点十七分的铜怀表。"
    requests.clear()
    env.update(FORGE_PARALLEL="1", FORGE_SECONDARY_CLI="gemini", FORGE_SECONDARY_MODEL="flash-lite")
    subprocess.run([binary, "1", "5", "check"], cwd=tmp, env=env, timeout=65, check=True)
    server.shutdown()
    assert len(requests) == 2 and all(not tools for _, _, tools, _ in requests), requests
    reports = json.loads((home / "books/book-1/book.json").read_text())["chapters"][4]["post"]
    assert [r["agent"] for r in reports[-2:]] == ["gemini/flash", "gemini/flash-lite"]
    print("Gemini CLI + engine precheck, draft, review and parallel agents OK")
