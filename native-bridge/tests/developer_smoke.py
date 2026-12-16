"""Windows native ABI integration test for developer tools, with disposable Git fixtures.
No terminal is launched unless --launch-terminal is explicitly supplied."""
import argparse
import ctypes as C
import hashlib
import json
import os
import pathlib
import subprocess
import tempfile
import urllib.parse

parser = argparse.ArgumentParser()
parser.add_argument("--dll", type=pathlib.Path, default=pathlib.Path(__file__).resolve().parents[1] / "target/release/file_studio_native.dll")
parser.add_argument("--git", type=pathlib.Path, default=pathlib.Path(r"C:\Program Files\Git\mingw64\bin\git.exe"))
parser.add_argument("--launch-terminal", choices=["cmd", "powershell"])
args = parser.parse_args()
assert args.git.is_absolute() and args.git.is_file(), "Provide the installed Git executable for fixtures"
lib = C.CDLL(str(args.dll.resolve()))
lib.fs_open.argtypes = [C.c_char_p, C.c_size_t]
lib.fs_open.restype = C.c_uint64
lib.fs_call.argtypes = [C.c_uint64, C.c_char_p, C.c_size_t, C.POINTER(C.c_size_t)]
lib.fs_call.restype = C.c_void_p
lib.fs_free.argtypes = [C.c_void_p, C.c_size_t]
lib.fs_free.restype = None
lib.fs_close.argtypes = [C.c_uint64]
lib.fs_close.restype = None

def call(h, op, success=True, **fields):
    req = json.dumps(dict(op=op, **fields), ensure_ascii=False).encode("utf8")
    size = C.c_size_t()
    ptr = lib.fs_call(h, req, len(req), C.byref(size))
    assert ptr and 0 < size.value <= 32 * 1024 * 1024
    try:
        value = json.loads(C.string_at(ptr, size.value))
    finally:
        lib.fs_free(ptr, size.value)
    assert value["ok"] == success, (op, value)
    return value.get("data") if success else value["error"]

fixture_env = {k:v for k,v in os.environ.items() if not k.upper().startswith("GIT_")}
fixture_env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL="NUL", GIT_CONFIG_SYSTEM="NUL",
                   GIT_AUTHOR_NAME="Fixture", GIT_AUTHOR_EMAIL="fixture@example.invalid",
                   GIT_COMMITTER_NAME="Fixture", GIT_COMMITTER_EMAIL="fixture@example.invalid")
def git(repo, *argv, success=True):
    result = subprocess.run([str(args.git), "-C", str(repo), *argv], env=fixture_env, capture_output=True, timeout=20)
    assert (result.returncode == 0) == success, (argv, result.returncode, result.stderr)
    return result.stdout

def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest(), p.stat().st_mtime_ns

def script(path, marker):
    # Test executable hook/monitor behavior. The path is encoded as a POSIX
    # shell argument solely for the isolated malicious-configuration fixture.
    path.write_text("#!/bin/sh\nprintf invoked > '" + marker.as_posix().replace("'", "'\\''") + "'\nexit 0\n", encoding="utf-8", newline="\n")

with tempfile.TemporaryDirectory(prefix="filestudio-developer-") as tmp:
    base = pathlib.Path(tmp).resolve(strict=True)
    repo = base / "仓库 & space"
    repo.mkdir()
    git(repo, "init", "-b", "main")
    nested = repo / "子目录"
    nested.mkdir()
    profile = str(base / "profile").encode("utf8")
    h = lib.fs_open(profile, len(profile))
    assert h
    try:
        p = next(p for p in call(h,"plugins") if p["id"] == "official.developer")
        assert not p["enabled"] and p["units"][0]["initializationCount"] == 0
        call(h,"developer_git_status",False,path=str(repo))
        call(h,"developer_paths",False,path=str(repo))
        call(h,"plugin_enable",id="official.developer",enabled=True)
        assert next(p for p in call(h,"plugins") if p["id"] == "official.developer")["units"][0]["initializationCount"] == 0
        unborn = call(h,"developer_git_status",path=str(nested))
        assert unborn["repository"] and unborn["root"] == str(repo)
        assert unborn["branch"] == "main" and unborn["unborn"] and unborn["oid"] is None
        not_repo = base / "other"
        not_repo.mkdir()
        assert not call(h,"developer_git_status",path=str(not_repo))["repository"]

        (repo / ".gitignore").write_text("*.ignored\n", encoding="utf8")
        tracked = nested / "改动 & spaces.txt"
        tracked.write_text("initial\n", encoding="utf8")
        staged = repo / "staged.txt"
        staged.write_text("initial\n", encoding="utf8")
        conflict = repo / "conflict.txt"
        conflict.write_text("base\n", encoding="utf8")
        git(repo,"add","--",".")
        git(repo,"commit","-m","initial")
        assert call(h,"developer_git_status",path=str(repo))["clean"]
        git(repo,"branch","side")
        # Real local upstream, no fetch/network in the adapter.
        git(repo,"config","branch.main.remote",".")
        git(repo,"config","branch.main.merge","refs/heads/side")
        (repo/"extra").write_text("extra\n")
        git(repo,"add","extra")
        git(repo,"commit","-m","ahead")
        status = call(h,"developer_git_status",path=str(repo))
        assert status["upstream"] == "side" and status["ahead"] == 1 and status["behind"] == 0
        git(repo,"switch","--detach")
        status = call(h,"developer_git_status",path=str(repo))
        assert status["detached"] and status["branch"] is None and status["oid"]
        git(repo,"switch","main")

        tracked.write_text("modified longer\n", encoding="utf8")
        staged.write_text("staged longer\n", encoding="utf8")
        git(repo,"add","--","staged.txt")
        untracked = repo / "百分号 %x%! ' & space.txt"
        untracked.write_text("new\n",encoding="utf8")
        ignored = repo / "cache.ignored"
        ignored.write_text("cache\n")
        # Malicious executable config should not run on status.
        marker = base / "external-program-ran"
        monitor = repo / ".git" / "monitor.sh"
        script(monitor,marker)
        hook = repo / ".git" / "hooks" / "post-index-change"
        script(hook,marker)
        git(repo,"config","core.fsmonitor",str(monitor))
        git(repo,"config","core.hooksPath",str(hook.parent))
        git(repo,"config","diff.external",str(monitor))
        git(repo,"config","status.submoduleSummary","true")
        git(repo,"config","submodule.recurse","true")
        # Track index bytes and timestamp, and test hostile inherited config.
        index=repo / ".git" / "index"
        before=digest(index)
        trace=base / "git-trace"
        injected = {"GIT_DIR":str(not_repo), "GIT_WORK_TREE":str(not_repo), "GIT_TRACE":str(trace),
                    "GIT_CONFIG_COUNT":"1","GIT_CONFIG_KEY_0":"core.fsmonitor","GIT_CONFIG_VALUE_0":str(monitor)}
        saved = {k:os.environ.get(k) for k in injected}
        os.environ.update(injected)
        try:
            status = call(h,"developer_git_status",path=str(tracked),includeIgnored=True,maxResults=2000)
        finally:
            for key,value in saved.items():
                if value is None: os.environ.pop(key,None)
                else: os.environ[key]=value
        rows={r["path"]:r for r in status["rows"]}
        assert rows["子目录/改动 & spaces.txt"]["xy"] == ".M", rows
        assert rows["staged.txt"]["xy"] == "M.", rows
        assert rows[untracked.name]["kind"] == "untracked", rows
        assert rows[ignored.name]["kind"] == "ignored", rows
        assert status["totalRows"] >= 4 and not status["clean"]
        assert digest(index) == before and not marker.exists() and not trace.exists()
        assert not (repo/".git/index.lock").exists()
        limited=call(h,"developer_git_status",path=str(repo),includeIgnored=True,maxResults=1)
        assert limited["truncated"] and len(limited["rows"]) == 1 and limited["totalRows"] == status["totalRows"]
        call(h,"developer_git_status",False,path=str(repo),maxResults=2001)

        # A filter can be invoked by Git while refreshing a changed tracked
        # file. Reject the configuration rather than attempt to execute it.
        git(repo,"config","filter.hostile.clean",str(monitor))
        error=call(h,"developer_git_status",False,path=str(repo))
        assert "filter." in error and not marker.exists()
        git(repo,"config","--remove-section","filter.hostile")
        git(repo,"config","include.path",str(base/"external-config"))
        assert "include." in call(h,"developer_git_status",False,path=str(repo))
        git(repo,"config","--unset","include.path")
        git(repo,"config","remote.origin.promisor","true")
        assert "promisor" in call(h,"developer_git_status",False,path=str(repo))
        git(repo,"config","--unset","remote.origin.promisor")
        git(repo,"config","--unset","core.fsmonitor")
        git(repo,"config","--unset","core.hooksPath")
        git(repo,"config","--unset","diff.external")
        git(repo,"config","--unset","submodule.recurse")
        git(repo,"config","--unset","status.submoduleSummary")
        # The fixture's own worktree creation writes an index and would
        # legitimately execute the default hook. Remove it before that setup.
        assert not marker.exists()
        hook.unlink()
        # Real linked worktree must be rejected, not silently mistaken for
        # an ordinary repository or inspected through a .git redirection.
        linked = base/"linked"
        git(repo,"worktree","add","--detach",str(linked))
        assert "linked worktrees" in call(h,"developer_git_status",False,path=str(linked))

        # Real merge conflict and a SHA-256 object-format repository.
        merge_repo=base/"merge";merge_repo.mkdir()
        git(merge_repo,"init","-b","main","--object-format=sha256")
        merge_file=merge_repo/"conflict.txt";merge_file.write_text("base\n")
        git(merge_repo,"add","--",".");git(merge_repo,"commit","-m","base")
        git(merge_repo,"switch","-c","side")
        merge_file.write_text("side\n");git(merge_repo,"commit","-am","side")
        git(merge_repo,"switch","main")
        merge_file.write_text("main\n");git(merge_repo,"commit","-am","main")
        git(merge_repo,"merge","side",success=False)
        merge_status=call(h,"developer_git_status",path=str(merge_repo))
        assert len(merge_status["oid"]) == 64 and merge_status["conflicts"] == 1
        assert merge_status["rows"][0]["kind"] == "unmerged" and merge_status["rows"][0]["xy"] == "UU"

        # Local-only submodule fixture. The adapter must not inspect or
        # recursively execute Git for a dirty nested repository.
        sub_src=base/"sub-source";sub_src.mkdir()
        git(sub_src,"init","-b","main")
        (sub_src/"sub.txt").write_text("base\n")
        git(sub_src,"add","--",".");git(sub_src,"commit","-m","initial")
        super_repo=base/"super";super_repo.mkdir()
        git(super_repo,"init","-b","main")
        git(super_repo,"-c","protocol.file.allow=always","submodule","add",str(sub_src),"modules/child")
        git(super_repo,"commit","-m","submodule")
        child=super_repo/"modules/child"
        (child/"sub.txt").write_text("dirty\n")
        git(child,"config","core.fsmonitor",str(monitor))
        git(super_repo,"config","submodule.recurse","true")
        git(super_repo,"config","status.submoduleSummary","true")
        assert call(h,"developer_git_status",path=str(super_repo))["clean"]
        assert "linked worktrees" in call(h,"developer_git_status",False,path=str(child))
        assert not marker.exists()

        refs=call(h,"developer_paths",path=str(untracked),base=str(repo))
        assert refs["path"] == str(untracked) and refs["name"] == untracked.name
        assert refs["relative"] == untracked.name
        assert urllib.parse.unquote(refs["uri"][8:]).replace("/","\\") == str(untracked)
        assert refs["powershellLiteral"] == "'" + str(untracked).replace("'","''") + "'"
        assert refs["cmdArgument"] is None and refs["windowsArgument"] == '"' + str(untracked) + '"'
        refs=call(h,"developer_paths",path=str(tracked),base=str(repo))
        assert refs["relative"] == str(tracked.relative_to(repo))
        assert refs["cmdArgument"] == '"' + str(tracked) + '"'
        upward=call(h,"developer_paths",path=str(repo),base=str(nested))
        assert upward["relative"] == ".."
        smart=repo/"smart’quote.txt";smart.touch()
        assert call(h,"developer_paths",path=str(smart))["powershellLiteral"] is None
        assert "confirmation" in call(h,"developer_terminal",False,path=str(repo),shell="cmd",confirmed=False)
        call(h,"developer_terminal",False,path=str(repo),shell="arbitrary.exe",confirmed=True)
        call(h,"developer_terminal",False,path=str(tracked),shell="cmd",confirmed=True)
        if args.launch_terminal:
            terminal=call(h,"developer_terminal",path=str(repo),shell=args.launch_terminal,confirmed=True)
            assert terminal["launched"] and terminal["pid"] > 0 and terminal["directory"] == str(repo)
            print("Explicit interactive terminal launched:", terminal)
        call(h,"plugin_enable",id="official.developer",enabled=False)
        call(h,"developer_git_status",False,path=str(repo))
        assert not marker.exists()
        print("DEVELOPER ABI PASS: unborn/branch/upstream/detached, porcelain paths/status/limits, ignored entries, SHA-256 merge conflict, dirty submodule ignored, index unchanged, executable config guards, linked worktree, env isolation, path quotes/URI and terminal confirmation")
    finally:
        lib.fs_close(h)
