"""Test the real Rust subprocess using isolated files, without a GUI."""
import json
import subprocess
from pathlib import Path
import tempfile

base = Path(__file__).resolve().parent.parent
output = base / "test-results"
output.mkdir(exist_ok=True)
root = Path(tempfile.mkdtemp(prefix="bridge-", dir=output))
fixture = root / "files"
fixture.mkdir()
other = root / "other"
other.mkdir()
(fixture / "hello.txt").write_text("hello", encoding="utf-8")
(fixture / "设计").mkdir()
(fixture / "设计" / "素材.txt").write_text("sample", encoding="utf-8")
exe = base / "bridge" / "target" / "release" / "file-studio-bridge.exe"
proc = subprocess.Popen([str(exe), str(root / "data")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8", text=True)
request_id = 0
def rpc(op, **args):
    global request_id
    request_id += 1
    proc.stdin.write(json.dumps({"id": request_id, "op": op, "args": args}, ensure_ascii=False) + "\n")
    proc.stdin.flush()
    line = proc.stdout.readline()
    if not line:
        raise RuntimeError(proc.stderr.read())
    result = json.loads(line)
    assert result["id"] == request_id
    if not result["ok"]:
        raise RuntimeError(result["error"])
    return result["value"]
try:
    assert len(rpc("bootstrap")["volumes"]) > 0
    entries = rpc("list", directory=str(fixture), sort="name")["entries"]
    assert {e["name"] for e in entries} == {"hello.txt", "设计"}
    source = next(e["path"] for e in entries if e["name"] == "hello.txt")
    token = rpc("prepare", paths=[source])
    rows = rpc("mutate", action="rename", paths=[source], token=token, name="中文.txt")
    assert rows[0]["success"] and (fixture / "中文.txt").read_text() == "hello"
    source = rows[0]["target"]
    token = rpc("prepare", paths=[source])
    (fixture / "中文.txt").write_text("changed")
    try:
        rpc("mutate", action="rename", paths=[source], token=token, name="bad.txt")
        raise AssertionError("stale identity must fail")
    except RuntimeError:
        pass
    preview = rpc("transfer_prepare", paths=[source], directory=str(other), cut=False, collision="skip")
    rows = rpc("transfer_execute", token=preview["token"])
    assert rows["records"][0]["success"] and (other / "中文.txt").read_text() == "changed"
    assert all(not x["enabled"] for x in rpc("plugin_status"))
    for plugin in rpc("plugin_status"):
        rpc("plugin_enable", id=plugin["id"], enabled=True)
    assert rpc("storage", directory=str(fixture))["logicalBytes"] == len("changed") + len("sample")
    assert rpc("search", directory=str(fixture), query="素材", glob=False)["matches"] == 1
    assert rpc("compare", left=str(fixture), right=str(other), verify=True)["total"] > 0
    assert len(rpc("shelf_add", paths=[source])) == 1
    shelf = rpc("shelf_list")
    assert len(shelf) == 1 and shelf[0]["available"]
    assert rpc("shelf_remove", ids=[shelf[0]["id"]]) == 1
    preview = rpc("batch_prepare", requests=[{"path": source, "name": "最终.txt"}])
    assert rpc("batch_execute", token=preview["token"])["records"][0]["success"]
    assert (fixture / "最终.txt").is_file()
    result = root / "picker.json"
    config = rpc("picker_init", arguments=["open", str(fixture), str(result), "--ext", "txt"])
    assert config["mode"] == "open"
    pick = rpc("picker_prepare", directory=str(fixture), paths=[str(fixture / "最终.txt")])
    rpc("picker_commit", token=pick["token"])
    assert json.loads(result.read_text(encoding="utf-8"))["paths"] == [str(fixture / "最终.txt")]
    print("PASS: Rust bridge listing, rename, stale identity rejection, transfer, five official plugins, picker JSON")
finally:
    proc.stdin.close()
    code = proc.wait(timeout=20)
    if code:
        raise RuntimeError(proc.stderr.read())
