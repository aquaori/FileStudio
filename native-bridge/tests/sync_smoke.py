"""Real fill-only sync admission, exact target preservation, stale plan gates."""
import ctypes as C
import json
import pathlib
import tempfile

lib=C.CDLL(str(pathlib.Path(__file__).resolve().parents[1]/"target/release/file_studio_native.dll"))
lib.fs_open.argtypes=[C.c_char_p,C.c_size_t]
lib.fs_open.restype=C.c_uint64
lib.fs_call.argtypes=[C.c_uint64,C.c_char_p,C.c_size_t,C.POINTER(C.c_size_t)]
lib.fs_call.restype=C.c_void_p
lib.fs_free.argtypes=[C.c_void_p,C.c_size_t]
lib.fs_close.argtypes=[C.c_uint64]

def call(h,op,ok=True,**args):
    raw=json.dumps(dict(op=op,**args),ensure_ascii=False).encode("utf8")
    n=C.c_size_t()
    ptr=lib.fs_call(h,raw,len(raw),C.byref(n))
    assert ptr
    try:r=json.loads(C.string_at(ptr,n.value))
    finally:lib.fs_free(ptr,n.value)
    assert r["ok"]==ok,r
    return r.get("data") if ok else r["error"]

with tempfile.TemporaryDirectory(prefix="filestudio-sync-") as tmp:
    root=pathlib.Path(tmp).resolve(strict=True);left=root/"left";right=root/"right"
    left.mkdir();right.mkdir()
    (left/"nested").mkdir();(left/"nested"/"missing.txt").write_text("nested bytes")
    (left/"empty").mkdir()
    (left/"shared").mkdir();(right/"shared").mkdir()
    (left/"shared"/"child.txt").write_text("shared folder copy")
    (left/"conflict.txt").write_text("source version")
    (right/"conflict.txt").write_text("target version")
    (left/"blocked").mkdir();(left/"blocked"/"child.txt").write_text("must not copy")
    (right/"blocked").write_text("target regular file")
    (right/"extra.txt").write_text("keep extra")
    raw=str(root/"profile").encode("utf8");h=lib.fs_open(raw,len(raw));assert h
    def prepare(ok=True):return call(h,"sync_prepare",ok,source=str(left),target=str(right))
    try:
        prepare(False)
        call(h,"plugin_enable",id="official.compare",enabled=True)
        call(h,"sync_prepare",False,source=str(left),target=str(left/"nested"))
        p=prepare()
        assert p["scheduled"]==4 and p["retained"]==3,p
        assert not (right/"nested").exists()
        result=call(h,"execute",token=p["token"])
        assert len(result["records"])==4 and all(r["success"] for r in result["records"]),result
        assert result["unstarted"]==0
        assert (right/"nested"/"missing.txt").read_text()=="nested bytes"
        assert (right/"empty").is_dir()
        assert (right/"shared"/"child.txt").read_text()=="shared folder copy"
        assert (right/"conflict.txt").read_text()=="target version"
        assert (right/"blocked").read_text()=="target regular file"
        assert (right/"extra.txt").read_text()=="keep extra"
        assert (left/"conflict.txt").read_text()=="source version"
        call(h,"execute",False,token=p["token"])
        assert prepare()["scheduled"]==0
        (left/"late.txt").write_text("planned")
        p=prepare();assert p["scheduled"]==1
        (right/"late.txt").write_text("external arrival")
        r=call(h,"execute",token=p["token"])
        assert r["unstarted"]==1 and not r["records"] and r["stoppedReason"]
        assert (right/"late.txt").read_text()=="external arrival"
        (left/"stale.txt").write_text("original")
        p=prepare();(left/"stale.txt").write_text("source changed in length")
        r=call(h,"execute",token=p["token"]);assert r["unstarted"]==1 and not (right/"stale.txt").exists()
        (left/"stale.txt").unlink()
        (left/"shared"/"parent-test.txt").write_text("parent changed")
        p=prepare()
        (right/"shared").rename(right/"shared-old");(right/"shared").mkdir()
        r=call(h,"execute",token=p["token"])
        assert r["stoppedReason"] and not (right/"shared"/"parent-test.txt").exists()
        assert (right/"shared-old"/"child.txt").read_text()=="shared folder copy"
        p=prepare()
        call(h,"plugin_enable",id="official.compare",enabled=False)
        call(h,"execute",False,token=p["token"])
        assert not (right/"shared"/"parent-test.txt").exists()
    finally:lib.fs_close(h)
    print("SYNC PASS: nested missing files/directories, conflict and extra preservation, immutable preview, late target/source/parent changes, one-shot token and disabled gate")
