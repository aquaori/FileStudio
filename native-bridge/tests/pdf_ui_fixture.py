"""Independent PDF fixture and verification for real WinUI UIA smoke."""
import pathlib
import sys
import pymupdf as pdf

mode, folder = sys.argv[1:]
root = pathlib.Path(folder)
if mode == "create":
    for name, texts in [("a.pdf", ["alpha", "bravo", "charlie"]), ("b.pdf", ["delta", "echo"])]:
        with pdf.open() as document:
            for text in texts:
                page = document.new_page(width=200, height=300)
                page.insert_text((20, 40), text, fontsize=14)
                page.draw_rect(pdf.Rect(20,60,80,100), color=(1,0,0), fill=(1,0,0))
            document.save(str(root / name))
elif mode == "verify":
    for name, texts, rotations in [
        ("a-extracted.pdf", ["charlie","alpha"], [0,0]),
        ("a-rotated.pdf", ["alpha","bravo","charlie"], [0,90,0]),
        ("merged.pdf", ["delta","echo","alpha","bravo","charlie"], [0]*5),
    ]:
        with pdf.open(str(root / name)) as document:
            assert len(document) == len(texts)
            for page, content, rotation in zip(document, texts, rotations):
                assert page.get_text().strip() == content
                assert page.rotation == rotation
                assert len(page.get_drawings()) == 1 and not page.get_images()
else:
    raise ValueError(mode)
