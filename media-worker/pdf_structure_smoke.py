"""Real structure editing fixture. PyMuPDF is independent test oracle ONLY,
already installed on the developer machine; not a production dependency.
"""
import argparse,hashlib,json,pathlib,subprocess,tempfile
import pymupdf as fitz
parser=argparse.ArgumentParser()
parser.add_argument("--worker",type=pathlib.Path,default=pathlib.Path(__file__).parent/"bin/Release/net8.0-windows10.0.19041.0/win-x64/file-studio-media-worker.exe")
args=parser.parse_args()
def call(op,ok=True,**req):
    p=subprocess.run([str(args.worker.resolve())],input=json.dumps(dict(op=op,**req),ensure_ascii=False).encode(),capture_output=True,timeout=60)
    assert p.returncode==0,p.stderr
    j=json.loads(p.stdout);assert j["ok"]==ok,j
    print(op,j,flush=True)
    return j.get("data") if ok else j["error"]
def fixture(path,texts):
    with fitz.open() as doc:
        for i,text in enumerate(texts):
            page=doc.new_page(width=200+i*20,height=300+i*10)
            page.insert_text((20,40),text,fontsize=14)
            page.draw_rect(fitz.Rect(20,60,80,100),color=(1,0,0),fill=(1,0,0))
        doc.save(str(path))
def verify(p,texts,rotations):
    with fitz.open(str(p)) as doc:
        assert len(doc)==len(texts)
        for page,text,rotation in zip(doc,texts,rotations):
            assert page.get_text().strip()==text,(page.get_text(),text)
            assert page.rotation==rotation,(page.rotation,rotation)
            assert len(page.get_drawings())==1 and not page.get_images()
def digest(p):return hashlib.sha256(p.read_bytes()).hexdigest()
with tempfile.TemporaryDirectory(prefix="fs-pdf-structure-") as tmp:
    root=pathlib.Path(tmp);a=root/"文档 A.pdf";b=root/"文档 B.pdf"
    fixture(a,["alpha","bravo","charlie"]);fixture(b,["delta","echo"])
    hashes=[digest(a),digest(b)]
    req=dict(paths=[str(a)],action="extract",pages=[2,0],allowDocumentLoss=True)
    assert call("pdf_structure_probe",**req)["pages"]==2
    dest=root/"提取.pdf"
    call("pdf_structure_edit",**req,output=str(dest))
    verify(dest,["charlie","alpha"],[0,0])
    before=digest(dest);call("pdf_structure_edit",False,**req,output=str(dest));assert digest(dest)==before
    dest=root/"merged.pdf"
    call("pdf_structure_edit",paths=[str(b),str(a)],action="merge",allowDocumentLoss=True,output=str(dest))
    verify(dest,["delta","echo","alpha","bravo","charlie"],[0]*5)
    dest=root/"rotated.pdf"
    call("pdf_structure_edit",paths=[str(a)],action="rotate",pages=[1],rotation=90,allowDocumentLoss=True,output=str(dest))
    verify(dest,["alpha","bravo","charlie"],[0,90,0])
    dest2=root/"rotated-again.pdf"
    call("pdf_structure_edit",paths=[str(dest)],action="rotate",pages=[1],rotation=270,allowDocumentLoss=True,output=str(dest2))
    verify(dest2,["alpha","bravo","charlie"],[0,0,0])
    assert [digest(a),digest(b)]==hashes
    call("pdf_structure_probe",False,**dict(req,allowDocumentLoss=False))
    call("pdf_structure_probe",False,**dict(req,pages=[3]))
    call("pdf_structure_probe",False,**dict(req,pages=[1,1]))
    annot=root/"annotation.pdf"
    with fitz.open(str(a)) as doc:
        doc[0].add_text_annot((30,40),"test");doc.save(str(annot))
    assert "Annots" in call("pdf_structure_probe",False,**dict(req,paths=[str(annot)]))
    for enc in [fitz.PDF_ENCRYPT_RC4_40,fitz.PDF_ENCRYPT_RC4_128,fitz.PDF_ENCRYPT_AES_128,fitz.PDF_ENCRYPT_AES_256]:
        for i,(owner,user) in enumerate([("owner",""),("",""),("owner","user")]):
            encrypted=root/f"encrypted-{enc}-{i}.pdf"
            with fitz.open(str(a)) as doc:
                doc.save(str(encrypted),encryption=enc,owner_pw=owner,user_pw=user)
            err=call("pdf_structure_probe",False,**dict(req,paths=[str(encrypted)]))
            assert "ncrypt" in err or "assword" in err,err
    broken=root/"broken.pdf";broken.write_bytes(b"%PDF-1.7\nnot a pdf")
    call("pdf_structure_probe",False,**dict(req,paths=[str(broken)]))
    print("PDF STRUCTURE PASS: reorder/extract/merge/rotate/re-rotate, independent vector/text/rotation validation, immutable inputs, overwrite/invalid pages/annotations/encryption/corrupt refusal")
