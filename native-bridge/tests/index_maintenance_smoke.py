"""Real local directories, explicit continuous grant, durable reconciliation."""
import ctypes as C
import json
import pathlib
import tempfile
import time

lib=C.CDLL(str(pathlib.Path(__file__).resolve().parents[1]/"target/release/file_studio_native.dll"))
lib.fs_open.argtypes=[C.c_char_p,C.c_size_t]
lib.fs_open.restype=C.c_uint64
lib.fs_call.argtypes=[C.c_uint64,C.c_char_p,C.c_size_t,C.POINTER(C.c_size_t)]
lib.fs_call.restype=C.c_void_p
lib.fs_free.argtypes=[C.c_void_p,C.c_size_t]
lib.fs_close.argtypes=[C.c_uint64]

def open_host(profile):
    raw=str(profile).encode("utf8")
    h=lib.fs_open(raw,len(raw))
    assert h
    return h

def call(h,op,ok=True,**args):
    raw=json.dumps(dict(op=op,**args),ensure_ascii=False).encode("utf8")
    n=C.c_size_t()
    ptr=lib.fs_call(h,raw,len(raw),C.byref(n))
    assert ptr
    try:r=json.loads(C.string_at(ptr,n.value))
    finally:lib.fs_free(ptr,n.value)
    assert r["ok"]==ok,r
    return r.get("data") if ok else r["error"]

def until(fn,timeout=30):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        if fn():return
        time.sleep(.25)
    raise AssertionError("Timed out waiting for actual index update")

with tempfile.TemporaryDirectory(prefix="file-studio-maintenance-") as tmp:
    base=pathlib.Path(tmp).resolve(strict=True);profile=base/"profile";root=base/"root";root.mkdir()
    child=root/"child";child.mkdir();excluded=root/"excluded";excluded.mkdir()
    (child/"original-needle.txt").write_text("content not indexed")
    (excluded/"secret-needle.txt").write_text("excluded")
    (root/"delete-me.txt").write_text("obsolete")
    h=open_host(profile)
    def status():return call(h,"index_status")
    def scope():return status()["roots"][0]
    def rows(q):return {pathlib.Path(x["path"]).name for x in call(h,"index_query",query=q)["rows"]}
    try:
        call(h,"index_authorize",False,path=str(root),confirmed=True,continuous=True)
        call(h,"plugin_enable",id="official.search",enabled=True)
        call(h,"index_authorize",False,path=str(root),confirmed=True,continuous=True)
        assert not (profile/"index.sqlite3").exists()
        call(h,"plugin_grants",id="official.search",background=True)
        assert not (profile/"index.sqlite3").exists()
        call(h,"index_authorize",False,path=str(root),continuous=True)
        call(h,"index_authorize",path=str(root),continuous=True,confirmed=True,exclude=["excluded"])
        assert not status()["maintenanceRunning"] and not rows("needle")
        call(h,"ui_ready")
        until(lambda:rows("needle")=={"original-needle.txt"})
        until(lambda:scope()["state"]=="ready-snapshot")
        initial=scope()["maintenance"]
        assert initial["inserted"]>=3 and initial["lastVerified"]>0
        (child/"original-needle.txt").rename(child/"renamed-needle.txt")
        (root/"delete-me.txt").unlink()
        (root/"new-needle.txt").write_text("new")
        until(lambda:rows("needle")=={"renamed-needle.txt","new-needle.txt"} and scope()["maintenance"]["deleted"]>=2)
        call(h,"index_pause",path=str(root),confirmed=True,paused=True)
        paused=scope()["maintenance"]
        assert paused["paused"] and not status()["maintenanceRunning"]
        (root/"paused-needle.txt").write_text("pause")
        time.sleep(1.5)
        assert "paused-needle.txt" not in rows("needle")
        assert scope()["maintenance"]["cycle"]==paused["cycle"]
        call(h,"index_pause",path=str(root),confirmed=True,paused=False)
        until(lambda:"paused-needle.txt" in rows("needle"))
        call(h,"plugin_grants",id="official.search",background=False)
        assert not status()["maintenanceRunning"]
        (root/"offline-needle.txt").write_text("offline")
        assert "offline-needle.txt" not in rows("needle")
        call(h,"plugin_grants",id="official.search",background=True)
        call(h,"plugin_enable",id="official.search",enabled=False)
        call(h,"index_query",False,query="needle")
    finally:lib.fs_close(h)
    h=open_host(profile)
    try:
        call(h,"ui_ready")
        call(h,"index_status",False)
        call(h,"plugin_enable",id="official.search",enabled=True)
        until(lambda:"offline-needle.txt" in rows("needle"))
        call(h,"index_authorize",path=str(root),confirmed=True,continuous=False)
        assert not status()["maintenanceRunning"] and not scope()["maintenance"]["authorized"]
        assert "offline-needle.txt" in rows("needle")
        (root/"revoked-needle.txt").write_text("revoked")
        assert "revoked-needle.txt" not in rows("needle")
        assert call(h,"index_clear",confirmed=True)==1
        assert not status()["roots"]
        assert (root/"revoked-needle.txt").exists() and (excluded/"secret-needle.txt").exists()
    finally:lib.fs_close(h)
    print("ABI PASS: explicit scope and separate permission, after-ui-ready start, incremental create/rename/delete, pause/resume, grant revoke, disabled gate/restart, retained snapshot and clear")
