"""Exercise the real CLI runner and engine with private executable fixtures."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import sys

bin_dir = Path(__file__).resolve().parents[1] / "target" / os.getenv("PROFILE", "debug")
def install(base):
    for name in ["codex","claude","ollama"]:
        file=base/name
        assert not file.exists() and not file.is_symlink()
        file.write_text(r'''#!/usr/bin/python3
import sys, json, pathlib
name=pathlib.Path(sys.argv[0]).name
if name=="codex": assert "read-only" in sys.argv and "--ignore-user-config" in sys.argv
if name=="claude": assert "--strict-mcp-config" in sys.argv and "--tools" in sys.argv
prompt=sys.stdin.read()
assert "怀表" in prompt
if "小说主笔" in prompt:
    print("三点十七分。潮水退尽，他听见有人叫他的名字。")
else:
    print(json.dumps({"summary":"本地测试通过","issues":[]}))
''')
        file.chmod(0o700)

if len(sys.argv)>1:
    install(Path(sys.argv[1]))
    sys.exit(0)
with tempfile.TemporaryDirectory() as folder:
    base=Path(folder)
    install(base)
    subprocess.run([bin_dir / "examples/seed_test_library", base], check=True)
    env=dict(os.environ,FORGE_HOME=folder,FORGE_CLI_DIR=folder,FORGE_WRITER_CLI="codex",FORGE_REVIEWER_CLI="claude",FORGE_WRITER_MODEL="writer",FORGE_REVIEWER_MODEL="critic")
    def run(*args):
        subprocess.run([bin_dir/"forge-pipeline","1","5",*args],env=env,check=True,timeout=20)
        return json.loads((base/"book-1/book.json").read_text())["chapters"][-1]
    assert run("pre")["pre"][-1]["agent"]=="claude/critic"
    assert run("check")["post"][-1]["summary"]=="本地测试通过"
    candidate=run("generate")["candidates"][0]
    assert candidate["agent"]=="codex/writer"
    env["FORGE_REVIEWER_CLI"]="ollama"
    saved=run("retry",str(candidate["id"]))
    assert len(saved["versions"])==1
    assert saved["candidates"][0]["reviews"][-1]["agent"]=="ollama/critic"
    print("Local CLI + engine OK")
