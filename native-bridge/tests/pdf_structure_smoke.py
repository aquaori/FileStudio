"""Actual PDF ABI / staged publication tests, using independently installed
PyMuPDF as fixture maker and text/vector verification oracle only."""
import argparse,concurrent.futures,ctypes as C,hashlib,json,os,pathlib,tempfile,time
import pymupdf as pdf
parser=argparse.ArgumentParser()
parser.add_argument("--dll",type=pathlib.Path,default=pathlib.Path(__file__).resolve().parents[1]/"target/release/file_studio_native.dll")
args=parser.parse_args()
lib=C.CDLL(str(args.dll.resolve()))
lib.fs_open.argtypes=[C.c_char_p,C.c_size_t];lib.fs_open.restype=C.c_uint64
lib.fs_call.argtypes=[C.c_uint64,C.c_char_p,C.c_size_t,C.POINTER(C.c_size_t)];lib.fs_call.restype=C.c_void_p
lib.fs_free.argtypes=[C.c_void_p,C.c_size_t];lib.fs_free.restype=None
lib.fs_close.argtypes=[C.c_uint64];lib.fs_close.restype=None
def call(h,op,ok=True,**fields):
    raw=json.dumps(dict(op=op,**fields),ensure_ascii=False).encode("utf-8")
    size=C.c_size_t();ptr=lib.fs_call(h,raw,len(raw),C.byref(size))
    assert ptr and 0<size.value<=32*1024*1024
    try:result=json.loads(C.string_at(ptr,size.value))
    finally:lib.fs_free(ptr,size.value)
    assert result["ok"]==ok,(op,result)
    return result.get("data") if ok else result["error"]
def fixture(path,texts):
    with pdf.open() as d:
        for i,text in enumerate(texts):
            p=d.new_page(width=200+i%3*20,height=300+i%3*10)
            p.insert_text((20,40),text,fontsize=14)
            p.draw_rect(pdf.Rect(20,60,80,100),color=(1,0,0),fill=(1,0,0))
        d.save(str(path))
def verify(path,texts,rotations):
    with pdf.open(str(path)) as d:
        assert len(d)==len(texts)
        for page,text,rotation in zip(d,texts,rotations):
            assert page.get_text().strip()==text,(page.get_text(),text)
            assert page.rotation==rotation and len(page.get_drawings())==1 and not page.get_images()
def digest(path):return hashlib.sha256(path.read_bytes()).hexdigest()
with tempfile.TemporaryDirectory(prefix="fs-pdf-abi-") as tmp:
    root=pathlib.Path(tmp).resolve(strict=True);a=root/"一号.pdf";b=root/"二号.pdf"
    fixture(a,["alpha","bravo","charlie"]);fixture(b,["delta","echo"])
    original=(digest(a),digest(b))
    profile=str(root/"profile").encode("utf8");h=lib.fs_open(profile,len(profile));assert h
    try:
        dest=root/"提取.pdf"
        req=dict(paths=[str(a)],target=str(dest),action="extract",pages=[2,0],allowDocumentLoss=True)
        plugin=next(p for p in call(h,"plugins") if p["id"]=="official.media")
        assert plugin["available"] and not plugin["enabled"] and plugin["units"][0]["initializationCount"]==0
        call(h,"media_prepare_pdf",False,**req)
        call(h,"plugin_enable",id="official.media",enabled=True)
        assert next(p for p in call(h,"plugins") if p["id"]=="official.media")["units"][0]["initializationCount"]==0
        for bad in [dict(allowDocumentLoss=False),dict(pages=[]),dict(pages=[1,1]),dict(pages=[3]),dict(pages=[-1]),dict(pages=[0.5]),dict(action="unknown"),dict(rotation=90),dict(paths=[]),dict(target=str(root/"wrong.png")),dict(path=str(a))]:
            call(h,"media_prepare_pdf",False,**dict(req,**bad))
        plan=call(h,"media_prepare_pdf",**req)
        assert plan["output"]==dict(format="pdf",pages=2,action="extract",rasterized=False)
        assert not dest.exists() and not list(root.glob(".filestudio-stage-*"))
        result=call(h,"execute",token=plan["token"])
        assert result["records"][0]["success"] and result["records"][0]["action"]=="PublishGenerated"
        verify(dest,["charlie","alpha"],[0,0])
        call(h,"execute",False,token=plan["token"])
        call(h,"media_prepare_pdf",False,**req)
        merged=root/"merged.pdf"
        merge=dict(paths=[str(b),str(a)],target=str(merged),action="merge",allowDocumentLoss=True)
        hard=root/"hardlink.pdf";os.link(a,hard)
        call(h,"media_prepare_pdf",False,**dict(merge,paths=[str(a),str(hard)]))
        call(h,"media_prepare_pdf",False,**dict(merge,pages=[0]))
        call(h,"media_prepare_pdf",False,**dict(merge,paths=[str(a)]))
        plan=call(h,"media_prepare_pdf",**merge);assert plan["output"]["pages"]==5
        assert call(h,"execute",token=plan["token"])["records"][0]["success"]
        verify(merged,["delta","echo","alpha","bravo","charlie"],[0]*5)
        rotated=root/"rotated.pdf"
        rotate=dict(paths=[str(a)],target=str(rotated),action="rotate",pages=[1],rotation=90,allowDocumentLoss=True)
        call(h,"media_prepare_pdf",False,**dict(rotate,rotation=45))
        plan=call(h,"media_prepare_pdf",**rotate)
        assert call(h,"execute",token=plan["token"])["records"][0]["success"]
        verify(rotated,["alpha","bravo","charlie"],[0,90,0])
        assert (digest(a),digest(b))==original
        collision=root/"collision.pdf"
        plan=call(h,"media_prepare_pdf",**dict(req,target=str(collision)));collision.write_bytes(b"keep")
        call(h,"execute",False,token=plan["token"]);assert collision.read_bytes()==b"keep"
        changed=root/"changed.pdf";fixture(changed,["old"])
        stale=root/"stale.pdf"
        plan=call(h,"media_prepare_pdf",**dict(merge,paths=[str(a),str(changed)],target=str(stale)))
        changed.unlink();fixture(changed,["new","different"])
        call(h,"execute",False,token=plan["token"]);assert not stale.exists()
        parent=root/"parent";parent.mkdir()
        plan=call(h,"media_prepare_pdf",**dict(req,target=str(parent/"out.pdf")))
        parent.rename(root/"original-parent");parent.mkdir()
        call(h,"execute",False,token=plan["token"]);assert not (parent/"out.pdf").exists()
        disabled=root/"disabled.pdf"
        plan=call(h,"media_prepare_pdf",**dict(req,target=str(disabled)))
        call(h,"plugin_enable",id="official.media",enabled=False)
        call(h,"execute",False,token=plan["token"]);assert not disabled.exists()
        call(h,"plugin_enable",id="official.media",enabled=True)
        for enc in [pdf.PDF_ENCRYPT_RC4_40,pdf.PDF_ENCRYPT_RC4_128,pdf.PDF_ENCRYPT_AES_128,pdf.PDF_ENCRYPT_AES_256]:
            encfile=root/f"encrypted-{enc}.pdf"
            with pdf.open(str(a)) as d:d.save(str(encfile),encryption=enc,owner_pw="owner",user_pw="")
            error=call(h,"media_prepare_pdf",False,**dict(req,paths=[str(encfile)],target=str(root/"encrypted-out.pdf")))
            assert "ncrypt" in error or "assword" in error,error
        annot=root/"annot.pdf"
        with pdf.open(str(a)) as d:d[0].add_text_annot((30,30),"test");d.save(str(annot))
        call(h,"media_prepare_pdf",False,**dict(req,paths=[str(annot)],target=str(root/"annot-out.pdf")))
        # Wait until an actual tracked staging directory is present. 600 pages
        # gives the real parser/importer time to receive cancellation.
        large=root/"large.pdf";fixture(large,[f"page {i}" for i in range(600)])
        cancelled=root/"cancelled.pdf"
        plan=call(h,"media_prepare_pdf",paths=[str(large)],target=str(cancelled),action="rotate",rotation=90,allowDocumentLoss=True)
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as executor:
            future=executor.submit(call,h,"execute",False,token=plan["token"])
            deadline=time.monotonic()+15
            while not list(root.glob(".filestudio-stage-*")) and not future.done() and time.monotonic()<deadline:time.sleep(.005)
            assert not future.done() and list(root.glob(".filestudio-stage-*")),"staged worker did not become active"
            assert call(h,"cancel")
            assert "cancel" in future.result(timeout=15).lower()
        assert not cancelled.exists() and not list(root.rglob(".filestudio-stage-*"))
        assert call(h,"recovery")["count"]==0
        print("PDF STRUCTURE ABI PASS: disabled/dormant, extract/reorder/merge/rotate, text/vector/rotation verification, hardlink duplicate, immutable input, stale secondary source/parent/generation, collision, encryption/annotation refusal, active stage cancellation and recovery=0")
    finally:lib.fs_close(h)
