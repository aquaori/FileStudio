"""Real Windows media ABI smoke. The .NET worker must be deployed beside the DLL.
Uses only Python stdlib and disposable files; never starts the UI."""
import argparse
import base64
import concurrent.futures
import ctypes as C
import hashlib
import json
import pathlib
import struct
import tempfile
import time
import zlib

parser = argparse.ArgumentParser()
parser.add_argument("--dll", type=pathlib.Path, default=pathlib.Path(__file__).resolve().parents[1] / "target/release/file_studio_native.dll")
args = parser.parse_args()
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
    req = json.dumps(dict(op=op, **fields), ensure_ascii=False).encode("utf-8")
    size = C.c_size_t()
    ptr = lib.fs_call(h, req, len(req), C.byref(size))
    assert ptr and 0 < size.value <= 32 * 1024 * 1024
    try:
        value = json.loads(C.string_at(ptr, size.value))
    finally:
        lib.fs_free(ptr, size.value)
    assert value["ok"] == success, (op, value)
    return value.get("data") if success else value["error"]

def png(path, width, height):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind+data))
    raw = b"".join(b"\x00" + b"\xff\x00\x00\x80" * width for _ in range(height))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width,height,8,6,0,0,0))
                     + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))

def pdf(path):
    contents = b"1 0 0 rg 0 0 200 100 re f"
    objs = [b"<< /Type /Catalog /Pages 2 0 R >>",
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>",
            b"<< /Length %d >>\nstream\n%s\nendstream" % (len(contents),contents)]
    raw = b"%PDF-1.4\n"
    offsets = []
    for i, obj in enumerate(objs,1):
        offsets.append(len(raw))
        raw += b"%d 0 obj\n%s\nendobj\n" % (i,obj)
    xref = len(raw)
    raw += b"xref\n0 5\n0000000000 65535 f \n"
    raw += b"".join(b"%010d 00000 n \n" % offset for offset in offsets)
    raw += b"trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % xref
    path.write_bytes(raw)

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

with tempfile.TemporaryDirectory(prefix="filestudio-media-abi-") as tmp:
    root = pathlib.Path(tmp).resolve(strict=True)
    src = root / "图像.png"
    png(src, 30, 20)
    doc = root / "文档.pdf"
    pdf(doc)
    original, original_pdf = digest(src), digest(doc)
    profile = str(root / "profile").encode("utf8")
    h = lib.fs_open(profile, len(profile))
    assert h
    try:
        plugin = next(p for p in call(h,"plugins") if p["id"] == "official.media")
        assert plugin["available"] and not plugin["enabled"]
        assert plugin["units"][0]["initializationCount"] == 0
        call(h,"media_image_inspect",False,path=str(src))
        call(h,"plugin_enable",id="official.media",enabled=True)
        assert next(p for p in call(h,"plugins") if p["id"] == "official.media")["units"][0]["initializationCount"] == 0
        info = call(h,"media_image_inspect",path=str(src))
        assert (info["width"],info["height"],info["format"]) == (30,20,"png")
        dest = root / "转换.tiff"
        req = dict(path=str(src),target=str(dest),format="tiff",width=60,height=40,rotation=90,allowMetadataLoss=True)
        call(h,"media_prepare_image",False,**dict(req,allowMetadataLoss=False))
        call(h,"media_prepare_image",False,**dict(req,format="jpeg"))
        plan = call(h,"media_prepare_image",**req)
        assert plan["output"] == {"format":"tiff","width":40,"height":60}
        assert not dest.exists()
        result = call(h,"execute",token=plan["token"])
        assert result["records"][0]["success"] and result["records"][0]["action"] == "PublishGenerated"
        assert digest(src) == original
        assert call(h,"media_image_inspect",path=str(dest))["width"] == 40
        call(h,"execute",False,token=plan["token"])
        call(h,"media_prepare_image",False,**req)
        # A collision introduced after approval must not overwrite.
        collision = root / "collision.tiff"
        plan = call(h,"media_prepare_image",**dict(req,target=str(collision)))
        collision.write_bytes(b"keep existing")
        call(h,"execute",False,token=plan["token"])
        assert collision.read_bytes() == b"keep existing"
        # Source identity and generation invalidate an approved plan.
        changed = root / "changed.png"
        png(changed,30,20)
        changed_dest = root / "changed.tiff"
        plan = call(h,"media_prepare_image",**dict(req,path=str(changed),target=str(changed_dest)))
        png(changed,31,21)
        call(h,"execute",False,token=plan["token"])
        assert not changed_dest.exists()
        blocked = root / "disabled.tiff"
        plan = call(h,"media_prepare_image",**dict(req,target=str(blocked)))
        call(h,"plugin_enable",id="official.media",enabled=False)
        call(h,"execute",False,token=plan["token"])
        assert not blocked.exists()
        call(h,"plugin_enable",id="official.media",enabled=True)
        info = call(h,"media_pdf_inspect",path=str(doc))
        assert info["pages"] == 1 and info["widthDip"] > info["heightDip"]
        page = root / "页面.png"
        call(h,"media_prepare_pdf",False,path=str(doc),target=str(page),page=1)
        plan = call(h,"media_prepare_pdf",path=str(doc),target=str(page),width=200,page=0)
        assert plan["output"] == {"format":"png","width":200,"height":100}
        assert call(h,"execute",token=plan["token"])["records"][0]["success"]
        assert digest(doc) == original_pdf
        assert struct.unpack(">II",page.read_bytes()[16:24]) == (200,100)
        # Start a real 16-megapixel conversion, wait until its staged payload
        # exists (worker launched), then cancel before publication.
        large = root / "large.png"
        png(large,4000,4000)
        cancelled = root / "cancelled.tiff"
        plan = call(h,"media_prepare_image",path=str(large),target=str(cancelled),
                    format="tiff",rotation=90,allowMetadataLoss=True)
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as executor:
            future = executor.submit(call,h,"execute",False,token=plan["token"])
            deadline = time.monotonic() + 5
            while not list(root.glob(".filestudio-stage-*/payload")) and not future.done() and time.monotonic() < deadline:
                time.sleep(.005)
            assert not future.done(), "conversion finished before cancellation test"
            assert call(h,"cancel")
            error = future.result(timeout=10)
            assert "cancel" in error.lower(), error
        assert not cancelled.exists()
        assert not list(root.glob(".filestudio-stage-*"))
        assert call(h,"recovery")["count"] == 0
        print("MEDIA ABI PASS: disabled/dormant gate, real WIC + PDF, preview, collision, stale source, disabled generation, active cancellation, tracked publication/cleanup")
    finally:
        lib.fs_close(h)
