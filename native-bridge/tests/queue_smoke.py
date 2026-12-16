"""Real transfer queue, conflict and cooperative pause/cancel ABI checks."""
import ctypes as C
import concurrent.futures
import json
import pathlib
import tempfile
import time
import hashlib
import os
import subprocess
import sys

dll=C.CDLL(str(pathlib.Path(__file__).resolve().parents[1]/"target/release/file_studio_native.dll"))
dll.fs_open.argtypes=[C.c_char_p,C.c_size_t]
dll.fs_open.restype=C.c_uint64
dll.fs_close.argtypes=[C.c_uint64]
dll.fs_call.argtypes=[C.c_uint64,C.c_char_p,C.c_size_t,C.POINTER(C.c_size_t)]
dll.fs_call.restype=C.c_void_p
dll.fs_free.argtypes=[C.c_void_p,C.c_size_t]
def open_host(p):
    b=str(p).encode("utf8")
    h=dll.fs_open(b,len(b));assert h
    return h
def call(h,op,ok=True,**kw):
    b=json.dumps(dict(op=op,**kw),ensure_ascii=False).encode("utf8")
    n=C.c_size_t()
    ptr=dll.fs_call(h,b,len(b),C.byref(n));assert ptr
    try:r=json.loads(C.string_at(ptr,n.value))
    finally:dll.fs_free(ptr,n.value)
    assert r["ok"]==ok,(op,r)
    return r.get("data") if ok else r["error"]
def enqueue(h,paths,dest,collision="skip"):
    p=call(h,"prepare",action="copy",paths=list(map(str,paths)),directory=str(dest),collision=collision)
    return call(h,"queue_add",token=p["token"])
def wait_for(fn,timeout=10):
    end=time.monotonic()+timeout
    while time.monotonic()<end:
        r=fn()
        if r:return r
        time.sleep(.001)
    raise AssertionError("condition timed out")
def fixture(p,count):
    # Actual files, not mocked transfer callbacks. Enough independent copies
    # to reliably reach a cooperative pause even on a fast SSD.
    p.mkdir()
    for i in range(count):(p/f"file-{i:04}.txt").write_bytes(b"x"*4096)
    return sorted(p.iterdir())
def hashfile(p):
    with p.open("rb") as f:return hashlib.file_digest(f,"sha256").hexdigest()
if len(sys.argv)>1 and sys.argv[1]=="--crash":
    root=pathlib.Path(sys.argv[2]);h=open_host(root/"profile")
    enqueue(h,[root/"source"/"a.txt"],root/"dest")
    os._exit(91)
if len(sys.argv)>1 and sys.argv[1]=="--crash-running":
    root=pathlib.Path(sys.argv[2]);h=open_host(pathlib.Path(sys.argv[3]) if len(sys.argv)>3 else root/"profile")
    task=enqueue(h,sorted((root/"bulk").iterdir()),root/"target")
    ex=concurrent.futures.ThreadPoolExecutor(max_workers=1)
    future=ex.submit(call,h,"queue_next")
    def state():
        return call(h,"queue_list")[0]["itemCounts"]
    wait_for(lambda:state().get("completed",0)>0)
    assert call(h,"pause")
    wait_for(lambda:call(h,"jobs")["paused"])
    assert state().get("pending",0)>0 and not future.done()
    os._exit(92)
if len(sys.argv)>1 and sys.argv[1]=="--inspect":
    h=open_host(pathlib.Path(sys.argv[2]))
    try:print(json.dumps(call(h,"queue_list"),ensure_ascii=True))
    finally:dll.fs_close(h)
    sys.exit(0)
if len(sys.argv)>1 and sys.argv[1]=="--failed-fixture":
    root=pathlib.Path(sys.argv[2]);h=open_host(pathlib.Path(sys.argv[3]))
    try:
        task=enqueue(h,[root/"bulk"/"a.txt",root/"bulk"/"b.txt"],root/"target")
        (root/"target"/"a.txt").write_text("late conflict")
        out=call(h,"queue_next")
        assert out["queueId"]==task and not out["records"][0]["success"] and out["records"][1]["success"]
    finally:dll.fs_close(h)
    sys.exit(0)

with tempfile.TemporaryDirectory(prefix="filestudio-queue-") as tmp:
    root=pathlib.Path(tmp).resolve(strict=True);src=root/"source";src.mkdir();dest=root/"dest";dest.mkdir()
    a=src/"a.txt";a.write_text("original")
    b=src/"b.txt";b.write_text("second")
    (dest/"a.txt").write_text("existing")
    h=open_host(root/"profile")
    try:
        id1=enqueue(h,[a,b],dest,"skip")
        id2=enqueue(h,[a],dest,"keepBoth")
        assert [q["state"] for q in call(h,"queue_list")]==["queued","queued"]
        assert call(h,"queue_schedule")==[id1,id2]
        call(h,"queue_next",False,expectedId=id2)
        assert call(h,"queue_schedule")==[id1,id2]
        assert call(h,"queue_next",expectedId=id1)["queueId"]==id1
        assert (dest/"a.txt").read_text()=="existing" and (dest/"b.txt").read_text()=="second"
        assert call(h,"queue_next",expectedId=id2)["queueId"]==id2
        assert (dest/"a (2).txt").read_text()=="original"
        row=next(x for x in call(h,"queue_list") if x["id"]==id2)
        assert row["result"]["aggregate"]=={"committedBytes":8,"plannedBytes":8}
        assert call(h,"queue_next") is None
        # New collision after approval: never overwrite; continue independent item.
        c=src/"c.txt";c.write_text("third");d=src/"d.txt";d.write_text("fourth")
        late=enqueue(h,[c,d],dest);(dest/"c.txt").write_text("late conflict")
        out=call(h,"queue_next")
        assert out["queueId"]==late and len(out["records"])==2
        assert not out["records"][0]["success"] and out["records"][1]["success"]
        assert (dest/"c.txt").read_text()=="late conflict" and (dest/"d.txt").read_text()=="fourth"
        assert call(h,"queue_list")[0]["itemCounts"]=={"failed":1,"completed":1}
        assert call(h,"queue_list")[0]["result"]["aggregate"]=={"committedBytes":6,"plannedBytes":11}
        call(h,"queue_retry_unstarted",False,id=late,confirmed=True)
        call(h,"queue_retry_failed",False,id=late,confirmed=True)
        assert (dest/"c.txt").read_text()=="late conflict"
        (dest/"c.txt").unlink() # explicit fixture conflict resolution
        call(h,"queue_retry_failed",False,id=late)
        retry_failed=call(h,"queue_retry_failed",id=late,confirmed=True)
        assert call(h,"queue_list")[0]["count"]==1
        assert call(h,"queue_next")["queueId"]==retry_failed
        assert (dest/"c.txt").read_text()=="third" and (dest/"d.txt").read_text()=="fourth"
        assert not next(x for x in call(h,"queue_list") if x["id"]==late)["canRetryFailed"]
        call(h,"queue_retry_failed",False,id=late,confirmed=True)
        # Resolve a real late collision without removing or overwriting the
        # unrelated destination. Explicitly confirm the exact fresh path.
        e=src/"e.txt";e.write_text("payload e")
        g=src/"g.txt";g.write_text("payload g")
        conflict=enqueue(h,[e,g],dest)
        (dest/"e.txt").write_text("external e");(dest/"g.txt").write_text("external g")
        assert all(not r["success"] for r in call(h,"queue_next")["records"])
        failed=call(h,"queue_failed_items",id=conflict)
        assert failed["total"]==2
        proposed=call(h,"queue_resolve_failed",id=conflict,ordinal=0,decision="keepBoth")
        assert pathlib.Path(proposed["destination"]).name=="e (2).txt"
        (dest/"e (2).txt").write_text("later conflict")
        call(h,"queue_resolve_failed",False,id=conflict,ordinal=0,decision="keepBoth",confirmed=True,expectedOriginal=proposed["original"],expectedDestination=proposed["destination"])
        proposed=call(h,"queue_resolve_failed",id=conflict,ordinal=0,decision="keepBoth")
        assert pathlib.Path(proposed["destination"]).name=="e (3).txt"
        resolved=call(h,"queue_resolve_failed",id=conflict,ordinal=0,decision="keepBoth",confirmed=True,expectedOriginal=proposed["original"],expectedDestination=proposed["destination"])
        assert call(h,"queue_next")["queueId"]==resolved["queueId"]
        assert (dest/"e.txt").read_text()=="external e" and (dest/"e (2).txt").read_text()=="later conflict" and (dest/"e (3).txt").read_text()=="payload e"
        proposed=call(h,"queue_resolve_failed",id=conflict,ordinal=1,decision="abandon")
        assert call(h,"queue_resolve_failed",id=conflict,ordinal=1,decision="abandon",confirmed=True,expectedOriginal=proposed["original"],expectedDestination=None)["state"]=="abandoned"
        assert call(h,"queue_failed_items",id=conflict)["total"]==0
        assert (dest/"g.txt").read_text()=="external g" and g.read_text()=="payload g"
        print("QUEUE PASS: per-item conflict center, stale preview rejected, keep-both and abandon preserve originals")
        # Actual pause/resume/cancel while a long batch runs.
        bulk=fixture(root/"bulk",300)
        other=root/"other";other.mkdir()
        job=enqueue(h,bulk,other)
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as ex:
            f=ex.submit(call,h,"queue_next")
            wait_for(lambda:(call(h,"jobs")["progress"] or {}).get("aggregate"))
            assert call(h,"pause")
            wait_for(lambda:call(h,"jobs")["paused"])
            aggregate=call(h,"jobs")["progress"]["aggregate"]
            assert aggregate["plannedBytes"]==300*4096
            assert 0<=aggregate["committedBytes"]+aggregate["stagedBytes"]<=aggregate["plannedBytes"]
            before=len(list(other.iterdir()))
            time.sleep(.15)
            assert len(list(other.iterdir()))==before and not f.done()
            assert call(h,"list",path=str(src),limit=10)["entries"]
            # Queue another task while paused without running it.
            extra=root/"extra";extra.mkdir();pending=enqueue(h,[a],extra)
            assert call(h,"resume")
            wait_for(lambda:not call(h,"jobs")["paused"])
            assert call(h,"pause")
            wait_for(lambda:call(h,"jobs")["paused"])
            assert call(h,"cancel")
            result=f.result(timeout=20)
            assert result["queueId"]==job and result["cancelled"] and (result["unstarted"]>0 or any(not r["success"] for r in result["records"]))
        q=next(x for x in call(h,"queue_list") if x["id"]==job)
        assert q["canRetryUnstarted"] and q["itemCounts"]["pending"]>0
        call(h,"queue_retry_unstarted",False,id=job)
        new_id=call(h,"queue_retry_unstarted",id=job,confirmed=True)
        assert not next(x for x in call(h,"queue_list") if x["id"]==job)["canRetryUnstarted"]
        assert call(h,"queue_remove",id=new_id,confirmed=True)
        assert not list(other.glob(".filestudio-stage-*"))
        assert call(h,"queue_remove",id=pending,confirmed=True)
        assert call(h,"queue_next") is None
        assert call(h,"recovery")["count"]==0
        assert all(x.exists() for x in bulk)
        print("QUEUE PASS: FIFO, skip/keep both, late conflict, real pause/resume/cancel, concurrent browse/queue, cleanup")
    finally:dll.fs_close(h)

    # Simulate unexpected host exit with persisted queued work.
    # Fresh destination ensures the queued task contains work.
    (dest/"a.txt").unlink()
    child=subprocess.run([sys.executable,__file__,"--crash",str(root)])
    assert child.returncode==91
    h=open_host(root/"profile")
    try:
        q=call(h,"queue_list")[0]
        assert q["state"]=="requires-review" and not q["runnable"]
        assert call(h,"queue_next") is None and not (dest/"a.txt").exists()
        assert q["canRecheck"]
        call(h,"queue_recheck",False,id=q["id"])
        assert call(h,"queue_recheck",id=q["id"],confirmed=True)
        assert call(h,"queue_next")["records"][0]["success"]
        assert (dest/"a.txt").read_text()=="original"
        (dest/"a.txt").unlink()
        stale=enqueue(h,[a],dest)
        print("QUEUE PASS: abrupt process exit, explicit recheck and safe execution; no blind replay")
    finally:dll.fs_close(h)
    a.write_text("changed source")
    h=open_host(root/"profile")
    try:
        assert call(h,"queue_list")[0]["canRecheck"]
        call(h,"queue_recheck",False,id=stale,confirmed=True)
        assert not (dest/"a.txt").exists()
        assert call(h,"queue_remove",id=stale,confirmed=True)
        print("QUEUE PASS: changed source refuses restart recovery")
    finally:dll.fs_close(h)

with tempfile.TemporaryDirectory(prefix="filestudio-queue-running-") as tmp:
    root=pathlib.Path(tmp).resolve(strict=True);bulk=fixture(root/"bulk",180);target=root/"target";target.mkdir()
    child=subprocess.run([sys.executable,__file__,"--crash-running",str(root)])
    assert child.returncode==92,child.returncode
    h=open_host(root/"profile")
    try:
        q=call(h,"queue_list")[0];old_id=q["id"]
        assert q["state"]=="requires-review" and q["canRetryUnstarted"]
        counts=q["itemCounts"];assert counts["completed"]>0 and counts["pending"]>0
        assert sum(counts.values())==len(bulk)
        assert call(h,"queue_next") is None
        # Completed targets must not be replayed (even if the destination is
        # subsequently removed); the attempted item is also excluded.
        before={p.name:hashfile(p) for p in target.iterdir() if p.is_file()}
        new_id=call(h,"queue_retry_unstarted",id=old_id,confirmed=True)
        new=call(h,"queue_list")[0]
        assert new["id"]==new_id and new["count"]==counts["pending"]
        assert all(pathlib.Path(x["destination"]).name not in before for x in new["items"])
        call(h,"queue_retry_unstarted",False,id=old_id,confirmed=True)
        out=call(h,"queue_next")
        assert out["queueId"]==new_id and all(x["success"] for x in out["records"])
        assert all(hashfile(target/name)==digest for name,digest in before.items())
        assert all(p.exists() for p in bulk)
        assert not next(x for x in call(h,"queue_list") if x["id"]==old_id)["canRetryUnstarted"]
        print("QUEUE PASS: real running-process termination, durable per-item admission, confirmed retry of never-started items only")
    finally:dll.fs_close(h)
