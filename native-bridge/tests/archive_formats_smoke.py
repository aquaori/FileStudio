"""Headless real ZIP/TAR/TAR.GZ worker and ABI verification.

Python's standard-library zipfile/tarfile/gzip are independent fixtures and
output oracles. No GUI, external archiver, network, or test-only product code.
"""
import argparse
import concurrent.futures
import ctypes as C
import gzip
import hashlib
import io
import json
import os
import pathlib
import subprocess
import tarfile
import tempfile
import time
import zipfile

parser = argparse.ArgumentParser()
parser.add_argument("--worker", type=pathlib.Path)
parser.add_argument("--dll", type=pathlib.Path)
args = parser.parse_args()
if not args.worker and not args.dll:
    args.dll = pathlib.Path(__file__).resolve().parents[1] / "target/release/file_studio_native.dll"

def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()

def worker(op, ok=True, **fields):
    raw = json.dumps(dict(op=op, **fields), ensure_ascii=False).encode("utf8")
    proc = subprocess.run([str(args.worker.resolve())], input=raw, capture_output=True, timeout=90)
    assert proc.returncode == 0, proc.stderr
    response = json.loads(proc.stdout)
    assert response["ok"] == ok, (op, fields, response)
    return response.get("data") if ok else response["error"]

def tar_fixture(path, members, compressed=False, fmt=tarfile.USTAR_FORMAT):
    with tarfile.open(path, "w:gz" if compressed else "w", format=fmt) as archive:
        for name, kind, content in members:
            entry = tarfile.TarInfo(name)
            entry.mode = 0o755 if kind == tarfile.DIRTYPE else 0o644
            entry.type = kind
            if kind == tarfile.REGTYPE:
                entry.size = len(content)
                archive.addfile(entry, io.BytesIO(content))
            else:
                if kind in (tarfile.LNKTYPE, tarfile.SYMTYPE):
                    entry.linkname = content
                archive.addfile(entry)

REG = tarfile.REGTYPE
DIR = tarfile.DIRTYPE
EXPECTED = {"目录/alpha.txt": b"alpha\0bytes", "目录/子目录/beta.txt": b"beta\n"}
MEMBERS = [("目录", DIR, None), ("目录/alpha.txt", REG, EXPECTED["目录/alpha.txt"]),
           ("目录/子目录", DIR, None), ("目录/子目录/beta.txt", REG, EXPECTED["目录/子目录/beta.txt"]),
           ("目录/empty", DIR, None)]

def verify_output(path, fmt):
    if fmt == "zip":
        with zipfile.ZipFile(path) as archive:
            assert archive.testzip() is None
            data = {n: archive.read(n) for n in archive.namelist() if not n.endswith("/")}
            assert "目录/empty/" in archive.namelist()
    else:
        with tarfile.open(path, "r:gz" if fmt == "tar.gz" else "r:") as archive:
            data = {m.name: archive.extractfile(m).read() for m in archive if m.isfile()}
            assert archive.getmember("目录/empty").isdir()
    assert data == EXPECTED, data

def bad_archives(root):
    cases = []
    for name, items in [
        ("traversal", [("../escaped.txt", REG, b"x")]),
        ("absolute", [("/escaped.txt", REG, b"x")]),
        ("drive", [("C:/escaped.txt", REG, b"x")]),
        ("backslash", [("safe\\..\\escaped.txt", REG, b"x")]),
        ("ads", [("safe.txt:secret", REG, b"x")]),
        ("device", [("NUL.txt", REG, b"x")]),
        ("trailing-dot", [("safe.", REG, b"x")]),
        ("trailing-space", [("safe ", REG, b"x")]),
        ("symlink", [("link", tarfile.SYMTYPE, "../escaped.txt")]),
        ("hardlink", [("hard", tarfile.LNKTYPE, "other")]),
        ("fifo", [("fifo", tarfile.FIFOTYPE, None)]),
        ("duplicate", [("same", REG, b"a"), ("same", REG, b"b")]),
        ("case", [("Abc", REG, b"a"), ("abc", REG, b"b")]),
        ("dir-case", [("Dir/a", REG, b"a"), ("dir/b", REG, b"b")]),
        ("file-directory", [("node", REG, b"a"), ("node/child", REG, b"b")]),
        ("pax", [("x" * 120, REG, b"x")]),
        ("gnu-long", [("x" * 120, REG, b"x")]),
    ]:
        p = root / (name + ".tar")
        fmt = tarfile.PAX_FORMAT if name == "pax" else tarfile.GNU_FORMAT if name == "gnu-long" else tarfile.USTAR_FORMAT
        tar_fixture(p, items, fmt=fmt)
        cases.append(p)
    valid = root / "valid.tar"
    tar_fixture(valid, MEMBERS)
    raw = valid.read_bytes()
    p = root / "header-corrupt.tar"; b = bytearray(raw); b[0] ^= 1; p.write_bytes(b); cases.append(p)
    p = root / "truncated.tar"; p.write_bytes(raw[:700]); cases.append(p)
    p = root / "no-end-marker.tar"; p.write_bytes(raw[:(5+2)*512]); cases.append(p)
    p = root / "trailing-data.tar"; p.write_bytes(raw + b"x" * 512); cases.append(p)
    p = root / "oversized-member.tar"
    header = tarfile.TarInfo("huge").tobuf(tarfile.USTAR_FORMAT)
    item = tarfile.TarInfo("huge"); item.size = 1024**3 + 1
    p.write_bytes(item.tobuf(tarfile.USTAR_FORMAT) + b"\0" * 1024); cases.append(p)
    # Tamper gzip trailer CRC and ISIZE, and truncate compressed payload.
    gz = gzip.compress(raw)
    p = root / "crc.tar.gz"; b = bytearray(gz); b[-8] ^= 1; p.write_bytes(b); cases.append(p)
    p = root / "isize.tar.gz"; b = bytearray(gz); b[-4] ^= 1; p.write_bytes(b); cases.append(p)
    p = root / "truncated.tar.gz"; p.write_bytes(gz[:-5]); cases.append(p)
    p = root / "not-tar.gz"; p.write_bytes(gzip.compress(b"not a tar")); cases.append(p)
    p = root / "ratio.tar.gz"
    with tarfile.open(p, "w:gz", format=tarfile.USTAR_FORMAT) as archive:
        m = tarfile.TarInfo("zeros.bin"); m.size = 32*1024*1024
        archive.addfile(m, io.BytesIO(b"\0" * m.size))
    cases.append(p)
    return cases

with tempfile.TemporaryDirectory(prefix="filestudio-archive-formats-") as tmp:
    root = pathlib.Path(tmp).resolve(strict=True)
    source = root / "目录"
    (source / "子目录").mkdir(parents=True)
    (source / "empty").mkdir()
    for name, data in EXPECTED.items():
        (root / name).write_bytes(data)
    hashes = {name: digest(root / name) for name in EXPECTED}
    fixtures = {"tar": root / "valid.tar", "tar.gz": root / "valid.tar.gz", "zip": root / "valid.zip"}
    tar_fixture(fixtures["tar"], MEMBERS)
    tar_fixture(fixtures["tar.gz"], MEMBERS, compressed=True)
    with zipfile.ZipFile(fixtures["zip"], "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for name, kind, data in MEMBERS:
            archive.writestr(name + ("/" if kind == DIR else ""), b"" if kind == DIR else data)
    malicious = bad_archives(root)
    # A same extension does not determine the format.
    renamed = root / "renamed.bin"
    renamed.write_bytes(fixtures["tar.gz"].read_bytes())
    assert all(digest(root / n) == h for n, h in hashes.items())

    if args.worker:
        for fmt, fixture in fixtures.items():
            before = digest(fixture)
            info = worker("inspect", archive=str(fixture))
            assert info["format"] == fmt and info["count"] == 5 and info["singleRoot"] == "目录"
            verified = worker("test", archive=str(fixture))
            assert verified["count"] == 5
            if fmt != "zip":
                assert all(row["compressedSize"] is None for row in verified["rows"])
                assert "crc32" in verified["integrity"] if fmt == "tar.gz" else "lengths-only" in verified["integrity"]
            out = root / ("worker-out-" + fmt); out.mkdir()
            worker("extract", archive=str(fixture), output=str(out))
            assert (out / "目录/empty").is_dir()
            for n, b in EXPECTED.items():
                assert (out / n).read_bytes() == b
            worker("extract", False, archive=str(fixture), output=str(out))
            created = root / ("worker-create." + fmt)
            plan = worker("plan_create", paths=[str(source)], format=fmt)
            req = dict(paths=[str(source)], format=fmt, compression={"zip":"deflate","tar":"store","tar.gz":"gzip"}[fmt],
                       fingerprint=plan["fingerprint"], output=str(created))
            result = worker("create", **req)
            if fmt != "zip":
                assert result["sourceBytesVerified"]
            verify_output(created, fmt)
            output_hash = digest(created)
            worker("create", False, **req)
            assert digest(created) == output_hash and digest(fixture) == before
        assert worker("inspect", archive=str(renamed))["format"] == "tar.gz"
        for bad in malicious:
            worker("inspect", False, archive=str(bad))
            worker("test", False, archive=str(bad))
        assert not (root / "escaped.txt").exists()
        print(f"ARCHIVE WORKER PASS: ZIP/TAR/TAR.GZ inspect/test/create/extract, Unicode and empty dirs, independent byte oracle, no overwrite, {len(malicious)} hostile/truncated/ratio cases", flush=True)

    if args.dll:
        lib = C.CDLL(str(args.dll.resolve()))
        lib.fs_open.argtypes = [C.c_char_p, C.c_size_t]; lib.fs_open.restype = C.c_uint64
        lib.fs_call.argtypes = [C.c_uint64, C.c_char_p, C.c_size_t, C.POINTER(C.c_size_t)]; lib.fs_call.restype = C.c_void_p
        lib.fs_free.argtypes = [C.c_void_p, C.c_size_t]; lib.fs_free.restype = None
        lib.fs_close.argtypes = [C.c_uint64]; lib.fs_close.restype = None
        def call(h, op, ok=True, **fields):
            raw = json.dumps(dict(op=op, **fields), ensure_ascii=False).encode("utf8")
            size = C.c_size_t()
            ptr = lib.fs_call(h, raw, len(raw), C.byref(size))
            assert ptr and 0 < size.value <= 32*1024*1024
            try: result = json.loads(C.string_at(ptr, size.value))
            finally: lib.fs_free(ptr, size.value)
            assert result["ok"] == ok, (op, fields, result)
            return result.get("data") if ok else result["error"]
        profile = str(root / "profile").encode("utf8")
        h = lib.fs_open(profile, len(profile)); assert h
        try:
            call(h, "archive_inspect", False, path=str(fixtures["tar"]))
            call(h, "plugin_enable", id="official.archive", enabled=True)
            assert call(h, "archive_inspect", path=str(renamed))["format"] == "tar.gz"
            for fmt, fixture in fixtures.items():
                before = digest(fixture)
                info = call(h, "archive_inspect", path=str(fixture))
                assert info["format"] == fmt and info["count"] == 5
                assert call(h, "archive_test", path=str(fixture))["logicalBytes"] == sum(map(len, EXPECTED.values()))
                out = root / ("abi-out-" + fmt); out.mkdir()
                plan = call(h, "archive_prepare_extract", path=str(fixture), directory=str(out))
                assert pathlib.Path(plan["target"]) == out / "目录"
                assert not (out / "目录").exists()
                assert call(h, "execute", token=plan["token"])["records"][0]["success"]
                for n,b in EXPECTED.items(): assert (out / n).read_bytes() == b
                assert (out / "目录/empty").is_dir()
                call(h, "execute", False, token=plan["token"])
                call(h, "archive_prepare_extract", False, path=str(fixture), directory=str(out))
                # Explicit folder mode uses the basename sans .tar.gz.
                folder = root / ("folder-out-" + fmt); folder.mkdir()
                plan = call(h, "archive_prepare_extract", path=str(fixture), directory=str(folder), mode="folder")
                assert pathlib.Path(plan["target"]).name == "valid"
                assert call(h, "execute", token=plan["token"])["records"][0]["success"]
                assert (folder / "valid/目录/alpha.txt").read_bytes() == EXPECTED["目录/alpha.txt"]
                created = root / ("abi-created." + ("tgz" if fmt == "tar.gz" else fmt))
                req = dict(paths=[str(source)], target=str(created))
                plan = call(h, "archive_prepare_create", **req)
                assert plan["archive"]["format"] == fmt
                assert not created.exists()
                assert call(h, "execute", token=plan["token"])["records"][0]["success"]
                verify_output(created, fmt)
                call(h, "archive_prepare_create", False, **req)
                assert digest(fixture) == before
            for bad in malicious:
                call(h, "archive_inspect", False, path=str(bad))
                call(h, "archive_prepare_extract", False, path=str(bad), directory=str(root), name="never-output")
            assert not (root/"never-output").exists()
            call(h, "archive_prepare_create", False, paths=[str(source)], target=str(root/"bad.tar"), format="zip")
            call(h, "archive_prepare_create", False, paths=[str(source)], target=str(root/"bad.tar"), compression="deflate")
            call(h, "archive_prepare_create", False, paths=[str(source)], target=str(source/"inside.tar"))
            # Actual collision / archive replacement / stale source / revoked generation.
            plan = call(h, "archive_prepare_extract", path=str(fixtures["tar"]), directory=str(root), name="collision")
            collision=root/"collision";collision.write_bytes(b"keep")
            call(h,"execute",False,token=plan["token"]); assert collision.read_bytes()==b"keep"
            stale=root/"stale.tar";stale.write_bytes(fixtures["tar"].read_bytes())
            plan=call(h,"archive_prepare_extract",path=str(stale),directory=str(root),name="stale-output")
            stale.unlink();tar_fixture(stale,[("different",REG,b"x")])
            call(h,"execute",False,token=plan["token"]);assert not (root/"stale-output").exists()
            changed=root/"changed-source.txt";changed.write_bytes(b"old")
            plan=call(h,"archive_prepare_create",paths=[str(changed)],target=str(root/"stale-create.tar.gz"))
            changed.write_bytes(b"different length")
            call(h,"execute",False,token=plan["token"]);assert not (root/"stale-create.tar.gz").exists()
            parent=root/"target-parent";parent.mkdir()
            plan=call(h,"archive_prepare_extract",path=str(fixtures["tar"]),directory=str(parent))
            parent.rename(root/"old-parent");parent.mkdir()
            call(h,"execute",False,token=plan["token"]);assert not list(parent.iterdir())
            plan=call(h,"archive_prepare_create",paths=[str(source)],target=str(root/"disabled.tar"))
            call(h,"plugin_enable",id="official.archive",enabled=False)
            call(h,"execute",False,token=plan["token"]);assert not (root/"disabled.tar").exists()
            call(h,"plugin_enable",id="official.archive",enabled=True)
            # A real large TAR create has a tracked stage before work completes.
            big=root/"big.bin"
            with big.open("wb") as f:
                block=os.urandom(1024*1024)
                for _ in range(128): f.write(block)
            dest=root/"cancelled.tar.gz"
            plan=call(h,"archive_prepare_create",paths=[str(big)],target=str(dest))
            with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                future=pool.submit(call,h,"execute",False,token=plan["token"])
                deadline=time.monotonic()+15
                while not list(root.glob(".filestudio-stage-*/payload")) and not future.done() and time.monotonic()<deadline:
                    time.sleep(.005)
                assert not future.done() and list(root.glob(".filestudio-stage-*/payload")),"worker did not reach active stage"
                assert call(h,"cancel")
                assert "cancel" in future.result(timeout=20).lower()
            assert not dest.exists() and not list(root.glob(".filestudio-stage-*"))
            assert call(h,"recovery")["count"] == 0
            assert all(digest(root / n) == hsh for n,hsh in hashes.items())
            print(f"ARCHIVE ABI PASS: ZIP/TAR/TAR.GZ actual create/inspect/test/extract, {len(malicious)} malformed/unsafe fixtures, smart/folder names, stale source/parent/disabled generation, collision, active cancellation, recovery=0", flush=True)
        finally:
            lib.fs_close(h)
