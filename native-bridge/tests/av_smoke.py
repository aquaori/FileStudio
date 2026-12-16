"""Real AV ABI smoke. FFmpeg is used only to generate synthetic MP4 fixtures.

The deployed product uses Windows Media Foundation and does not need FFmpeg.
Requires native DLL with the official.media AV unit and both workers installed.
"""
import argparse
import concurrent.futures
import ctypes as C
import hashlib
import json
import math
import pathlib
import shutil
import struct
import subprocess
import tempfile
import time
import wave

parser=argparse.ArgumentParser()
parser.add_argument("--dll",type=pathlib.Path,default=pathlib.Path(__file__).resolve().parents[1]/"target/release/file_studio_native.dll")
parser.add_argument("--ffmpeg",type=pathlib.Path,help="Optional trusted encoder to regenerate the synthetic fixture")
args=parser.parse_args()
lib=C.CDLL(str(args.dll.resolve()))
lib.fs_open.argtypes=[C.c_char_p,C.c_size_t]
lib.fs_open.restype=C.c_uint64
lib.fs_call.argtypes=[C.c_uint64,C.c_char_p,C.c_size_t,C.POINTER(C.c_size_t)]
lib.fs_call.restype=C.c_void_p
lib.fs_free.argtypes=[C.c_void_p,C.c_size_t]
lib.fs_free.restype=None
lib.fs_close.argtypes=[C.c_uint64]
lib.fs_close.restype=None

def call(h,op,success=True,**fields):
    raw=json.dumps(dict(op=op,**fields),ensure_ascii=False).encode("utf-8")
    size=C.c_size_t()
    ptr=lib.fs_call(h,raw,len(raw),C.byref(size))
    assert ptr and 0<size.value<=32*1024*1024
    try:
        result=json.loads(C.string_at(ptr,size.value))
    finally:
        lib.fs_free(ptr,size.value)
    assert result["ok"]==success,(op,result)
    return result.get("data") if success else result["error"]

def digest(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()

def wav(path,seconds=2):
    tone=b"".join(struct.pack("<h",round(math.sin(i*2*math.pi*440/16000)*15000)) for i in range(16000))
    with wave.open(str(path),"wb") as out:
        out.setparams((1,2,16000,0,"NONE",""))
        for _ in range(seconds):
            out.writeframesraw(tone)

def video(path,audio):
    if args.ffmpeg is None:
        shutil.copyfile(pathlib.Path(__file__).resolve().parent/"fixtures/av-h264-aac.mp4",path)
        return
    assert args.ffmpeg.is_absolute() and args.ffmpeg.is_file(), "Supply a trusted installed FFmpeg for fixture generation only"
    subprocess.run([str(args.ffmpeg),"-hide_banner","-loglevel","error","-nostdin",
        "-f","lavfi","-i","testsrc2=size=320x180:rate=25:duration=2","-i",str(audio),
        "-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-shortest","-n",str(path)],check=True,timeout=30)

def check_wave(path):
    with wave.open(str(path),"rb") as w:
        assert w.getsampwidth()==2 and w.getframerate()>0 and w.getnframes()>0
        frames=w.readframes(min(w.getnframes(),8000))
        assert max(map(abs,struct.unpack("<"+"h"*(len(frames)//2),frames)))>1000

with tempfile.TemporaryDirectory(prefix="filestudio-av-abi-") as tmp:
    root=pathlib.Path(tmp).resolve(strict=True)
    sound=root/"声音 & test.wav";wav(sound)
    clip=root/"视频 & test.mp4";video(clip,sound)
    original_sound,original_clip=digest(sound),digest(clip)
    profile=str(root/"profile").encode("utf-8")
    h=lib.fs_open(profile,len(profile))
    assert h
    try:
        def av_unit():
            plugin=next(p for p in call(h,"plugins") if p["id"]=="official.media")
            return plugin,next(u for u in plugin["units"] if u["id"]=="av")
        plugin,unit=av_unit()
        assert not plugin["enabled"] and plugin["available"] and unit["initializationCount"]==0
        call(h,"media_av_inspect",False,path=str(sound))
        call(h,"plugin_enable",id="official.media",enabled=True)
        assert av_unit()[1]["initializationCount"]==0
        info=call(h,"media_av_inspect",path=str(sound))
        assert info["container"]=="wav" and info["durationMs"]==2000
        assert info["audio"][0]["codec"]=="PCM" and info["audio"][0]["sampleRate"]==16000
        assert not info["video"]
        info=call(h,"media_av_inspect",path=str(clip))
        assert info["video"][0]["codec"]=="H264"
        assert (info["video"][0]["width"],info["video"][0]["height"])==(320,180)
        assert info["audio"][0]["codec"]=="AAC"
        dest=root/"转换.m4a"
        req=dict(path=str(sound),target=str(dest),operation="convert",format="m4a",allowReencode=True)
        call(h,"media_prepare_av",False,**dict(req,allowReencode=False))
        call(h,"media_prepare_av",False,**dict(req,target=str(root/"wrong.wav")))
        call(h,"media_prepare_av",False,**dict(req,operation="extract"))
        plan=call(h,"media_prepare_av",**req)
        assert not dest.exists() and plan["output"]["audioOnly"] and plan["output"]["format"]=="m4a"
        records=call(h,"execute",token=plan["token"])["records"]
        assert records[0]["success"] and records[0]["action"]=="PublishGenerated"
        actual=call(h,"media_av_inspect",path=str(dest))
        assert actual["container"]=="mp4" and not actual["video"] and actual["audio"][0]["codec"]=="AAC"
        assert abs(actual["durationMs"]-2000)<=500
        assert digest(sound)==original_sound
        call(h,"execute",False,token=plan["token"])
        call(h,"media_prepare_av",False,**req)

        extracted=root/"提取.wav"
        extract=dict(path=str(clip),target=str(extracted),operation="extract",format="wav",allowReencode=True,allowVideoLoss=True)
        call(h,"media_prepare_av",False,**dict(extract,allowVideoLoss=False))
        call(h,"media_prepare_av",False,**dict(extract,operation="convert"))
        plan=call(h,"media_prepare_av",**extract)
        assert call(h,"execute",token=plan["token"])["records"][0]["success"]
        check_wave(extracted)
        assert digest(clip)==original_clip

        collision=root/"collision.m4a"
        plan=call(h,"media_prepare_av",**dict(req,target=str(collision)))
        collision.write_bytes(b"keep existing")
        call(h,"execute",False,token=plan["token"])
        assert collision.read_bytes()==b"keep existing"

        changed=root/"changed.wav";wav(changed)
        changed_target=root/"changed.m4a"
        plan=call(h,"media_prepare_av",**dict(req,path=str(changed),target=str(changed_target)))
        changed.unlink();wav(changed,3)
        call(h,"execute",False,token=plan["token"])
        assert not changed_target.exists()

        blocked=root/"disabled.m4a"
        plan=call(h,"media_prepare_av",**dict(req,target=str(blocked)))
        call(h,"plugin_enable",id="official.media",enabled=False)
        call(h,"execute",False,token=plan["token"])
        assert not blocked.exists()
        call(h,"plugin_enable",id="official.media",enabled=True)

        playlist=root/"network.m3u8";playlist.write_text("#EXTM3U\nhttps://invalid.example/a.mp4\n")
        call(h,"media_av_inspect",False,path=str(playlist))
        external=root/"external.mp4"
        raw=clip.read_bytes()
        mark=raw.index(b"url \0\0\0\1")
        external.write_bytes(raw[:mark+7]+b"\0"+raw[mark+8:])
        assert "reference" in call(h,"media_av_inspect",False,path=str(external)).lower()
        protected=root/"protected.mp4"
        mark=raw.index(b"avc1",raw.index(b"stsd"))
        protected.write_bytes(raw[:mark]+b"encv"+raw[mark+4:])
        assert "unprotected" in call(h,"media_av_inspect",False,path=str(protected)).lower()
        call(h,"media_av_inspect",False,path=r"https://invalid.example/a.mp4")

        long=root/"long.wav";wav(long,300)
        canceled=root/"cancelled.m4a"
        plan=call(h,"media_prepare_av",**dict(req,path=str(long),target=str(canceled)))
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as executor:
            future=executor.submit(call,h,"execute",False,token=plan["token"])
            deadline=time.monotonic()+15
            while not list(root.glob(".filestudio-stage-*/payload")) and not future.done() and time.monotonic()<deadline:
                time.sleep(.01)
            assert not future.done() and list(root.glob(".filestudio-stage-*/payload")), "worker did not reach staged payload"
            assert call(h,"cancel")
            assert "cancel" in future.result(timeout=15).lower()
        assert not canceled.exists()
        assert not list(root.glob(".filestudio-stage-*"))
        assert call(h,"recovery")["count"]==0
        print("AV ABI PASS: dormant/disabled unit, real WAV/MP4 metadata, WAV->M4A, MP4->WAV non-silent extraction, new-file publication, collision and stale-source/disabled-generation rejection, external/protected rejection, active cancel and zero recovery")
    finally:
        lib.fs_close(h)
