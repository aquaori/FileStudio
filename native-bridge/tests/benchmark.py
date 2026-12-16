"""Benchmark actual Windows filesystem + native host IPC boundary. No UI timing claim."""
import argparse
import ctypes as C
import json
import pathlib
import statistics
import tempfile
import time

root = pathlib.Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--files", type=int, default=100000)
parser.add_argument("--samples", type=int, default=7)
parser.add_argument("--output", type=pathlib.Path, default=root / "test-results/native-perf.json")
args = parser.parse_args()
assert 100 <= args.files <= 100000 and 3 <= args.samples <= 30
args.output.parent.mkdir(parents=True, exist_ok=True)
dll = C.CDLL(str(root / "target/release/file_studio_native.dll"))
dll.fs_open.argtypes = [C.c_char_p,C.c_size_t]
dll.fs_open.restype = C.c_uint64
dll.fs_close.argtypes = [C.c_uint64]
dll.fs_call.argtypes = [C.c_uint64,C.c_char_p,C.c_size_t,C.POINTER(C.c_size_t)]
dll.fs_call.restype = C.c_void_p
dll.fs_free.argtypes = [C.c_void_p,C.c_size_t]
dll.fs_free.restype = None

def call(h,op,**kwargs):
    raw=json.dumps(dict(op=op,**kwargs),ensure_ascii=False).encode("utf8")
    n=C.c_size_t()
    ptr=dll.fs_call(h,raw,len(raw),C.byref(n))
    assert ptr
    try:
        out=json.loads(C.string_at(ptr,n.value))
    finally:
        dll.fs_free(ptr,n.value)
    assert out["ok"],out
    return out["data"]

def timed(fn):
    t=time.perf_counter()
    result=fn()
    return result,(time.perf_counter()-t)*1000

def stats(xs):
    return {"samplesMs":xs,"medianMs":statistics.median(xs),"maxMs":max(xs)}

with tempfile.TemporaryDirectory(prefix="perf-fixture-",dir=root/"test-results") as tmp:
    fixture=pathlib.Path(tmp)
    files=fixture/"files"
    files.mkdir()
    profile=fixture/"profile"
    for i in range(args.files):
        (files/f"测试资料-{i:07d}.txt").touch()
    raw=str(profile).encode("utf8")
    h=dll.fs_open(raw,len(raw))
    assert h
    try:
        listing=[]
        paging=[]
        for _ in range(args.samples):
            result,ms=timed(lambda:call(h,"list",path=str(files),limit=256))
            assert result["total"]==args.files and len(result["entries"])==256
            listing.append(ms)
            _,ms=timed(lambda:call(h,"list",path=str(files),limit=256,offset=256,snapshot=result["snapshot"]))
            paging.append(ms)
        call(h,"plugin_enable",id="official.search",enabled=True)
        build,build_ms=timed(lambda:call(h,"index_build",path=str(files),confirmed=True,maxEntries=args.files+1))
        assert build["report"]["indexed"]==args.files,build
        # Fixed unique file plus broader query (bounded first 100 results).
        unique="测试资料-0000042"
        queries={}
        for q,expected in [(unique,1),("测试资料",100)]:
            samples=[]
            for _ in range(args.samples):
                out,ms=timed(lambda:call(h,"index_query",query=q,maxResults=100))
                assert len(out["rows"])==expected
                samples.append(ms)
            queries[q]=stats(samples)
        report={"files":args.files,"measurement":"Python ctypes call through real DLL, includes serialization and decoding; excludes UI, OS cache uncontrolled","newListing256":stats(listing),"existingSnapshot256":stats(paging),"indexBuildMs":build_ms,"indexDatabaseBytes":call(h,"index_status")["databaseBytes"],"indexQueries":queries}
        args.output.write_text(json.dumps(report,ensure_ascii=False,indent=2),encoding="utf8")
        print(json.dumps(report,ensure_ascii=False,indent=2))
    finally:
        dll.fs_close(h)
