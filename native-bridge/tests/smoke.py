"""Actual Windows native ABI integration test; all mutations use disposable fixtures."""
import ctypes as C
import json
import pathlib
import tempfile
import time
import os
import zipfile
import stat
import concurrent.futures

root = pathlib.Path(__file__).resolve().parents[1]
lib = C.CDLL(str(root / "target/release/file_studio_native.dll"))
lib.fs_open.argtypes = [C.c_char_p, C.c_size_t]
lib.fs_open.restype = C.c_uint64
lib.fs_call.argtypes = [C.c_uint64, C.c_char_p, C.c_size_t, C.POINTER(C.c_size_t)]
lib.fs_call.restype = C.c_void_p
lib.fs_free.argtypes = [C.c_void_p, C.c_size_t]
lib.fs_free.restype = None
lib.fs_close.argtypes = [C.c_uint64]
lib.fs_close.restype = None

def open_host(profile):
    raw = str(profile).encode("utf8")
    return lib.fs_open(raw, len(raw))

def call(handle, op, success=True, **kwargs):
    raw = json.dumps(dict(op=op, **kwargs), ensure_ascii=False).encode("utf8")
    n = C.c_size_t()
    ptr = lib.fs_call(handle, raw, len(raw), C.byref(n))
    assert ptr and 0 < n.value <= 32 * 1024 * 1024
    try:
        result = json.loads(C.string_at(ptr, n.value))
    finally:
        lib.fs_free(ptr, n.value)
    assert result["ok"] == success, result
    return result.get("data") if success else result["error"]

with tempfile.TemporaryDirectory(prefix="filestudio-native-abi-") as tmp:
    base = pathlib.Path(tmp).resolve(strict=True)
    source = base / "源目录"
    dest = base / "目标"
    profile = base / "profile"
    source.mkdir()
    dest.mkdir()
    for i in range(12):
        (source / f"文件{i:02}.txt").write_text(str(i), encoding="utf8")
    h = open_host(profile)
    assert h
    try:
        assert open_host(profile) == 0
        assert call(h, "bootstrap")["recovery"] == 0
        assert all(not p["enabled"] for p in call(h, "plugins"))
        call(h,"apps_list",False)
        call(h,"plugin_enable",id="official.apps",enabled=True)
        apps=call(h,"apps_list")
        assert isinstance(apps["apps"],list) and all(a["name"] and a["scope"] in ("user","machine") and not a["systemComponent"] for a in apps["apps"])
        assert all("UninstallString" not in a for a in apps["apps"])
        assert not call(h,"apps_list",query="FileStudio_nonexistent_fixture_7cc53e5c")["apps"]
        call(h,"plugin_enable",id="official.apps",enabled=False)
        call(h,"apps_list",False)
        print(f"ABI PASS: read-only Windows application inventory ({len(apps['apps'])} registrations), filter and disabled gate")
        call(h,"organize_list",False)
        call(h,"plugin_enable",id="official.organize",enabled=True)
        assert call(h,"organize_list")==[]
        assert not (profile/"organization.sqlite3").exists()
        group=call(h,"organize_create",kind="collection",name="资料")
        tag=call(h,"organize_create",kind="tag",name="待审核",color="#2050A0")
        workspace=call(h,"organize_create",kind="workspace",name="研发")
        ref=source/"文件01.txt"
        assert call(h,"organize_add",id=group,paths=[str(ref),str(ref)])==1
        assert call(h,"organize_add",id=tag,paths=[str(ref)])==1
        assert call(h,"organize_add",id=workspace,paths=[str(source),str(dest)])==2
        call(h,"organize_add",False,id=workspace,paths=[str(ref)])
        assert call(h,"organize_members",id=group)[0]["available"]
        assert call(h,"organize_rename",id=tag,name="已审核",color="#20A050")==1
        ref.rename(base/"reference-original")
        ref.write_text("replacement",encoding="utf8")
        member=call(h,"organize_members",id=group)[0]
        assert not member["available"] and member["entry"] is None
        assert call(h,"organize_remove",id=group,members=[member["id"]])==1
        call(h,"organize_delete",False,id=tag)
        assert call(h,"organize_delete",id=tag,confirmed=True)==1
        assert ref.read_text(encoding="utf8")=="replacement"
        assert (base/"reference-original").read_text(encoding="utf8")=="1"
        stable=source/"stable-reference.txt"
        stable.write_text("stable",encoding="utf8")
        assert call(h,"organize_add",id=group,paths=[str(stable)])==1
        prepared=call(h,"prepare",action="rename",paths=[str(stable)],name="stable-moved.txt")
        assert call(h,"execute",token=prepared["token"])["records"][0]["success"]
        relocated=call(h,"organize_members",id=group)[0]
        assert relocated["available"] and relocated["path"].endswith("stable-moved.txt")
        (source/"stable-moved.txt").unlink()
        assert call(h,"organize_remove",id=group,members=[relocated["id"]])==1
        call(h,"plugin_enable",id="official.organize",enabled=False)
        call(h,"organize_list",False)
        call(h,"plugin_enable",id="official.organize",enabled=True)
        print("ABI PASS: persisted collection/tag/workspace, identity deduplication, stale reference, metadata-only removal")
        start = time.perf_counter()
        page = call(h, "list", path=str(source), limit=5)
        duration = (time.perf_counter() - start) * 1000
        assert page["total"] == 12 and len(page["entries"]) == 5
        page2 = call(h, "list", path=str(source), snapshot=page["snapshot"], offset=5, limit=20)
        assert len(page2["entries"]) == 7
        second = call(h,"list",path=str(dest),view="right")
        assert second["total"] == 0
        assert call(h,"list",path=str(source),snapshot=page["snapshot"],offset=5)["total"] == 12
        selected_path = page["entries"][0]["path"]
        call(h,"selection_capture",snapshot=page["snapshot"],paths=[selected_path])
        assert call(h,"selection_restore",snapshot=page["snapshot"])["paths"] == [selected_path]
        # Test an actual external rename and a same-name replacement, preserving
        # the original object's identity on the new path.
        selected=pathlib.Path(selected_path)
        moved=selected.with_name("selection-renamed.txt")
        call(h,"selection_capture",snapshot=page["snapshot"],selectionKey="rename-identity",paths=[selected_path])
        selected.rename(moved)
        selected.write_text("replacement",encoding="utf8")
        call(h,"confirm_selection",False,selectionKey="rename-identity",paths=[selected_path])
        fresh=call(h,"list",path=str(source))
        assert call(h,"selection_restore",snapshot=fresh["snapshot"],selectionKey="rename-identity")["paths"]==[str(moved)]
        assert call(h,"confirm_selection",selectionKey="rename-identity",paths=[str(moved)])>0
        selected.unlink()
        moved.rename(selected)
        assert not set(e["name"] for e in page["entries"]) & set(e["name"] for e in page2["entries"])
        assert call(h, "list", path=str(source), filter="文件0")["total"] == 10
        call(h, "list", False, path=str(source), snapshot=page["snapshot"], offset=5)
        item = source / "文件00.txt"
        (dest / item.name).write_text("existing", encoding="utf8")
        call(h, "prepare", False, action="copy", paths=[str(item)], directory=str(dest))
        prep = call(h, "prepare", action="copy", paths=[str(item)], directory=str(dest), collision="keepBoth")
        assert prep["items"][0]["destination"].endswith("文件00 (2).txt")
        assert call(h, "execute", token=prep["token"])["records"][0]["success"]
        call(h, "execute", False, token=prep["token"])
        assert (dest / item.name).read_text() == "existing"
        assert (dest / "文件00 (2).txt").read_text() == "0"
        prep = call(h, "prepare", action="rename", paths=[str(item)], name="renamed.txt")
        item.rename(source / "old.txt")
        item.write_text("replacement")
        assert not call(h, "execute", token=prep["token"])["records"][0]["success"]
        assert item.read_text() == "replacement" and not (source / "renamed.txt").exists()
        assert len(call(h, "history")) == 3
        call(h, "lock_inspect", False, paths=[str(item)])
        call(h, "plugin_enable", id="official.locks", enabled=True)
        # A separate handle with share mode zero is an actual Windows occupancy fixture.
        kernel = C.WinDLL("kernel32", use_last_error=True)
        kernel.CreateFileW.argtypes = [C.c_wchar_p,C.c_uint32,C.c_uint32,C.c_void_p,C.c_uint32,C.c_uint32,C.c_void_p]
        kernel.CreateFileW.restype = C.c_void_p
        kernel.CloseHandle.argtypes = [C.c_void_p]
        kernel.CloseHandle.restype = C.c_int
        lock_handle = kernel.CreateFileW(str(item),0x80000000,0,None,3,0x80,None)
        assert lock_handle not in (None,C.c_void_p(-1).value)
        try:
            locks = call(h,"lock_inspect",paths=[str(item)])
            assert any(p["pid"] == os.getpid() for p in locks["processes"]),locks
        finally:
            kernel.CloseHandle(lock_handle)
        print("ABI PASS: real Windows Restart Manager file occupancy")
        call(h, "plugin_storage", False, path=str(source))
        call(h, "plugin_enable", id="official.storage", enabled=True)
        assert call(h, "plugin_storage", path=str(source))["scan"]["files"] == 13
        call(h, "plugin_enable", id="official.search", enabled=True)
        assert call(h, "plugin_search", path=str(source), query="文件")["matches"] == 12
        assert call(h, 'index_status')['roots'] == []
        assert not (profile / 'index.sqlite3').exists()
        (source / 'private').mkdir()
        (source / 'private' / '秘密文件.txt').write_text('not indexed',encoding='utf8')
        call(h,'index_build',False,path=str(source))
        built = call(h,'index_build',path=str(source),exclude=['private'],confirmed=True)
        assert built['state'] == 'ready-snapshot' and built['report']['indexed'] == 13
        result = call(h,'index_query',query='文件0',extension='txt')
        assert len(result['rows']) == 10 and result['roots'][0]['state'] == 'ready-snapshot'
        assert call(h,'index_query',query='秘密文件')['rows'] == []
        item.unlink()
        result = call(h,'index_query',query='文件00')
        assert result['rows'] == [] and result['staleCandidates'] == 1
        item.write_text('replacement')
        assert call(h,'index_status')['databaseBytes'] > 0
        call(h,'plugin_enable',id='official.search',enabled=False)
        call(h,'index_query',False,query='文件')
        call(h,'plugin_enable',id='official.search',enabled=True)
        assert call(h,'index_query',query='文件')['rows']
        concurrent_root=base / "concurrent-index"
        concurrent_root.mkdir()
        for i in range(1500):
            (concurrent_root / f"concurrency-marker-{i:05}.txt").touch()
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            work=pool.submit(call,h,"index_build",path=str(concurrent_root),confirmed=True)
            until=time.monotonic()+5
            while not call(h,"jobs")["active"] and not work.done() and time.monotonic()<until:
                time.sleep(0.001)
            assert call(h,"jobs")["active"],"index job completed before concurrency test"
            rows=call(h,"list",path=str(source),view="left",limit=5)
            assert len(rows["entries"])==5
            assert work.result()["report"]["indexed"]==1500
        assert call(h,"index_clear",path=str(concurrent_root),confirmed=True)==1
        long_root=base / "long named directory for DOS alias"
        long_root.mkdir()
        (long_root/"alias-marker.txt").write_text("name only")
        short=C.create_unicode_buffer(32768)
        fn=C.windll.kernel32.GetShortPathNameW
        fn.argtypes=[C.c_wchar_p,C.c_wchar_p,C.c_uint32]
        fn.restype=C.c_uint32
        length=fn(str(long_root),short,len(short))
        if 0<length<len(short) and short.value.casefold()!=str(long_root).casefold():
            assert call(h,"index_build",path=short.value,confirmed=True)["report"]["indexed"]==1
            assert len(call(h,"index_query",query="alias-marker")["rows"])==1
            assert call(h,"index_clear",path=short.value,confirmed=True)==1
            print("ABI PASS: actual DOS short-name root, canonical query and clear")
        else:
            print("ABI INFO: DOS short-name spelling not available on fixture volume")
        print("ABI PASS: browsing during index maintenance")
        print('ABI PASS: SQLite FTS literal Chinese search, scope exclusion, stale result revalidation and disabled gate')
        call(h, "plugin_enable", id="official.compare", enabled=True)
        assert call(h, "plugin_compare", left=str(source), right=str(dest))["rows"]
        call(h, "plugin_enable", id="official.shelf", enabled=True)
        shelf = call(h, "shelf_add", paths=[str(item)])
        assert shelf[0]["available"]
        assert call(h, "shelf_list")[0]["id"] == shelf[0]["id"]
        assert call(h, "shelf_remove", ids=[shelf[0]["id"]]) == 1
        assert item.exists()
        call(h, "plugin_enable", id="official.batch", enabled=True)
        batch = call(h, "batch_prepare", items=[{"path":str(item),"name":"renamed.txt"}])
        assert call(h, "execute", token=batch["token"])["records"][0]["success"]
        assert (source / "renamed.txt").read_text() == "replacement"
        out = base / "save-result.json"
        call(h, "picker_begin", args=["save",str(dest),str(out),"--name","draft","--ext","txt"])
        assert not call(h, "picker_choose", directory=str(dest), paths=[], name="draft")["needsConfirmation"]
        # Picker returns the canonical parent spelling. Keep the exact leaf,
        # cardinality and destination assertions, including on 8.3 TEMP paths.
        assert json.loads(out.read_text(encoding="utf-8"))["paths"] == [str(dest.resolve(strict=True) / "draft.txt")]
        assert not (dest / "draft.txt").exists()
        assert call(h,"jobs")["progress"] is None
        cancel = base / "cancel.json"
        call(h, "picker_begin", args=["open",str(dest),str(cancel)])
        call(h, "picker_cancel")
        assert not cancel.exists()
        # Real isolated parser process, including malicious archives and output collisions.
        z = base / 'single.zip'
        with zipfile.ZipFile(z, 'w', zipfile.ZIP_DEFLATED) as f:
            f.writestr('资料/one.txt', 'archive payload')
            f.writestr('资料/empty/', '')
        call(h, 'archive_inspect', False, path=str(z))
        call(h, 'plugin_enable', id='official.archive', enabled=True)
        info = call(h, 'archive_inspect', path=str(z))
        assert info['singleRoot'] == '资料' and info['count'] == 2
        assert call(h, 'archive_test', path=str(z))['count'] == 2
        p = call(h, 'archive_prepare_extract', path=str(z), directory=str(dest))
        assert p['target'] == str(dest / '资料')
        assert call(h, 'execute', token=p['token'])['records'][0]['success']
        assert (dest / '资料/one.txt').read_text() == 'archive payload'
        assert (dest / '资料/empty').is_dir() and z.exists()
        call(h, 'archive_prepare_extract', False, path=str(z), directory=str(dest))
        p = call(h, 'archive_prepare_extract', path=str(z), directory=str(dest), name='collision')
        (dest / 'collision').mkdir()
        call(h, 'execute', False, token=p['token'])
        assert not list((dest / 'collision').iterdir())
        for index, bad in enumerate(('../escape.txt','/escape.txt','C:/escape.txt','NUL.txt','x:ads','a/../escape.txt')):
            malicious = base / f'bad-{index}.zip'
            with zipfile.ZipFile(malicious, 'w') as f:
                f.writestr(bad, 'bad')
            call(h, 'archive_inspect', False, path=str(malicious))
        malicious = base / 'symlink.zip'
        with zipfile.ZipFile(malicious,'w') as f:
            entry = zipfile.ZipInfo('link')
            entry.create_system = 3
            entry.external_attr = (stat.S_IFLNK | 0o777) << 16
            f.writestr(entry, '../escape.txt')
        call(h, 'archive_inspect', False, path=str(malicious))
        duplicate = base / 'duplicate.zip'
        with zipfile.ZipFile(duplicate,'w') as f:
            f.writestr('A.txt','one'); f.writestr('a.txt','two')
        call(h, 'archive_inspect', False, path=str(duplicate))
        assert not (base / 'escape.txt').exists()
        target = base / 'created.zip'
        p = call(h, 'archive_prepare_create', paths=[str(source)], target=str(target))
        assert call(h, 'execute', token=p['token'])['records'][0]['success']
        with zipfile.ZipFile(target) as f:
            assert f.read('源目录/renamed.txt') == b'replacement'
            assert f.testzip() is None
        changed = base / 'changed.zip'
        p = call(h, 'archive_prepare_create', paths=[str(source)], target=str(changed))
        (source / 'renamed.txt').write_text('modified after preview')
        call(h, 'execute', False, token=p['token'])
        assert not changed.exists()
        p = call(h, 'archive_prepare_extract', path=str(z), directory=str(dest), name='disabled')
        call(h, 'plugin_enable', id='official.archive', enabled=False)
        call(h, 'execute', False, token=p['token'])
        assert not (dest / 'disabled').exists()
        assert not list(dest.glob('.filestudio-stage-*'))
        print('ABI PASS: isolated ZIP inspect/test/extract/create, malicious members, collisions, stale preview and disabled gate')
        assert call(h,"recovery")["count"] == 0
        print(f"ABI PASS: pagination, stale snapshot/selection, no overwrite, one-shot token, all five plugins, save/cancel; first page {duration:.3f} ms")
    finally:
        lib.fs_close(h)
    call(h,"history",False)
    h = open_host(profile)
    assert h
    try:
        assert any(p["enabled"] for p in call(h,"plugins"))
        assert all(u["initializationCount"] == 0 for p in call(h,"plugins") for u in p["units"])
        assert any(g["kind"]=="workspace" and g["count"]==2 for g in call(h,"organize_list"))
        assert call(h,'index_status')['roots']
        call(h,'index_clear',False)
        assert call(h,'index_clear',confirmed=True) == 1
        assert call(h,'index_query',query='文件')['rows'] == []
        print("ABI PASS: restart preserves settings without engine activation")
    finally:
        lib.fs_close(h)
