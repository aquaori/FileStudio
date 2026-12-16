"""Local AV worker smoke. FFmpeg is used only to generate synthetic test video;
the shipped worker uses Windows Media APIs, not FFmpeg."""
import argparse
import hashlib
import json
import math
import pathlib
import struct
import subprocess
import tempfile
import wave

parser=argparse.ArgumentParser()
parser.add_argument("--worker",type=pathlib.Path,default=pathlib.Path(__file__).resolve().parent/"bin/Release/net8.0-windows10.0.19041.0/win-x64/file-studio-av-worker.exe")
parser.add_argument("--ffmpeg",type=pathlib.Path,default=pathlib.Path(r"D:\Program Files (x86)\ffmpeg\bin\ffmpeg.exe"))
args=parser.parse_args()
def call(op, path, success=True, **kw):
    r=subprocess.run([str(args.worker.resolve())], input=json.dumps(dict(op=op,path=str(path),**kw),ensure_ascii=False).encode("utf-8"),capture_output=True,timeout=90)
    assert r.returncode==0,r.stderr
    data=json.loads(r.stdout)
    print(json.dumps(data,ensure_ascii=False),flush=True)
    assert data["ok"]==success,data
    return data.get("data") if success else data["error"]
def digest(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def audio_fixture(path,seconds=2):
    with wave.open(str(path),"wb") as out:
        out.setparams((1,2,16000,0,"NONE",""))
        out.writeframes(b"".join(struct.pack("<h",round(math.sin(i*2*math.pi*440/16000)*15000)) for i in range(16000*seconds)))

with tempfile.TemporaryDirectory(prefix="filestudio-av-worker-") as temp:
    root=pathlib.Path(temp)
    src=root/"声音 & space.wav";audio_fixture(src)
    video=root/"视频.mp4"
    assert args.ffmpeg.is_absolute() and args.ffmpeg.is_file()
    subprocess.run([str(args.ffmpeg),"-hide_banner","-loglevel","error","-nostdin",
        "-f","lavfi","-i","testsrc2=size=320x180:rate=25:duration=2","-i",str(src),
        "-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-shortest","-n",str(video)],check=True,timeout=30)
    original=digest(src);original_video=digest(video)
    info=call("inspect",src)
    assert info["container"]=="wav" and abs(info["durationMs"]-2000)<100
    assert len(info["audio"])==1 and info["audio"][0]["sampleRate"]==16000 and not info["video"]
    info=call("inspect",video)
    assert info["container"]=="mp4" and len(info["video"])==len(info["audio"])==1
    assert info["video"][0]["width"]==320 and info["video"][0]["height"]==180
    converted=root/"转换.m4a"
    call("convert",src,False,output=str(converted),format="m4a")
    assert not converted.exists()
    info=call("convert",src,output=str(converted),format="m4a",allowReencode=True)
    assert info["format"]=="m4a" and info["reencoded"] and not info["videoDiscarded"]
    before=digest(converted)
    call("convert",src,False,output=str(converted),format="m4a",allowReencode=True)
    assert digest(converted)==before
    actual=call("inspect",converted)
    assert len(actual["audio"])==1 and not actual["video"]
    extracted=root/"提取.wav"
    call("convert",video,False,output=str(extracted),format="wav",allowReencode=True)
    assert not extracted.exists()
    info=call("convert",video,output=str(extracted),format="wav",allowReencode=True,allowVideoLoss=True)
    assert info["videoDiscarded"] and info["reencoded"]
    with wave.open(str(extracted),"rb") as w:
        assert w.getnframes()>0 and w.getframerate()>0
        samples=struct.unpack("<"+"h"*min(w.getnframes()*w.getnchannels(),16000),w.readframes(min(w.getnframes(),16000//w.getnchannels())))
        assert max(map(abs,samples))>1000,"extraction is silent"
    assert digest(src)==original and digest(video)==original_video
    invalid=root/"playlist.m3u8";invalid.write_text("#EXTM3U\nhttps://invalid.example/video.mp4\n")
    call("inspect",invalid,False)
    external=root/"external.mp4"
    raw=video.read_bytes()
    mark=raw.index(b"url \0\0\0\1")
    external.write_bytes(raw[:mark+7]+b"\0"+raw[mark+8:])
    assert "reference" in call("inspect",external,False)
    call("inspect",root/"missing.wav",False)
    print("AV WORKER PASS: WAV/MP4 metadata, WAV->M4A, MP4 audio extraction->WAV with non-silent samples, original hashes, collision and explicit loss guards, playlist/external reference rejection")
