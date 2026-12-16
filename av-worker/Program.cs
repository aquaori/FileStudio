using System.Buffers.Binary;
using System.Text.Json;
using Windows.Media.Core;
using Windows.Media.MediaProperties;
using Windows.Media.Playback;
using Windows.Media.Transcoding;
using Windows.Storage.Streams;

internal static class Program
{
    private const int MaxRequest = 128 * 1024;
    private const long MaxInput = 512L * 1024 * 1024;
    private const long MaxOutput = 256L * 1024 * 1024;
    private const long MaxDurationMs = 10 * 60 * 1000;

    public static async Task Main()
    {
        object response;
        try
        {
            using var input = Console.OpenStandardInput();
            using var req = new MemoryStream();
            byte[] buffer = new byte[8192];
            int n;
            while ((n = await input.ReadAsync(buffer)) > 0)
            {
                if (req.Length + n > MaxRequest) throw new InvalidDataException("Request exceeds 128 KiB");
                req.Write(buffer, 0, n);
            }
            using var json = JsonDocument.Parse(req.ToArray());
            response = new { ok = true, data = await Run(json.RootElement) };
        }
        catch (Exception e)
        {
            response = new { ok = false, error = string.IsNullOrWhiteSpace(e.Message) ? "Windows media engine failed" : e.Message, hresult = $"0x{e.HResult:X8}" };
        }
        await Console.Out.WriteAsync(JsonSerializer.Serialize(response));
    }

    private static string StringField(JsonElement r, string key) =>
        r.TryGetProperty(key, out var v) && v.ValueKind == JsonValueKind.String && !string.IsNullOrEmpty(v.GetString())
            ? v.GetString()! : throw new InvalidDataException($"Missing string: {key}");

    private static string LocalPath(JsonElement r, string key)
    {
        string s = StringField(r, key);
        if (s.Length < 3 || s.Length > 32767 || !char.IsAsciiLetter(s[0]) || s[1] != ':' ||
            (s[2] != '\\' && s[2] != '/') || s[2..].Contains(':') || s.Contains('\0'))
            throw new InvalidDataException("Local absolute drive path required");
        string path = Path.GetFullPath(s);
        if (new DriveInfo(Path.GetPathRoot(path)!).DriveType != DriveType.Fixed)
            throw new InvalidDataException("AV supports local fixed drives only");
        // Reject reparse ancestors as well as the file itself. The source
        // and stage can still be changed by an adversarial same-user process.
        for (DirectoryInfo? d = Directory.GetParent(path); d != null; d = d.Parent)
        {
            if ((d.Attributes & FileAttributes.ReparsePoint) != 0)
                throw new InvalidDataException("Reparse directory is unsupported");
        }
        return path;
    }

    private static FileStream OpenInput(string path)
    {
        var flags = File.GetAttributes(path);
        if ((flags & (FileAttributes.Directory | FileAttributes.ReparsePoint | FileAttributes.Offline | FileAttributes.Device)) != 0 ||
            ((uint)flags & (0x40000 | 0x400000)) != 0)
            throw new InvalidDataException("Input must be an available physical file");
        var f = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        if (f.Length < 12 || f.Length > MaxInput)
        {
            f.Dispose();
            throw new InvalidDataException("Input size must be between 12 bytes and 512 MiB");
        }
        return f;
    }

    // Explicit local container allowlist. Reject playlists, manifests and
    // reference movies rather than letting a generic source resolver follow them.
    private static string Container(FileStream file)
    {
        Span<byte> header = stackalloc byte[12];
        try
        {
            file.ReadExactly(header);
            if (header[..4].SequenceEqual("RIFF"u8) && header[8..].SequenceEqual("WAVE"u8))
            {
                CheckWave(file, header);
                return "wav";
            }
            if (header[4..8].SequenceEqual("ftyp"u8))
            {
                file.Position = 0;
                int boxes = 0, refs = 0, movies = 0, tracks = 0, descriptions = 0;
                ScanBoxes(file, file.Length, 0, ref boxes, ref refs, ref movies, ref tracks, ref descriptions);
                if (movies != 1 || tracks == 0 || tracks > 32 || refs != tracks || descriptions != tracks)
                    throw new InvalidDataException("Only self-contained non-reference ISO BMFF files are supported");
                return "mp4";
            }
            throw new InvalidDataException("Only local RIFF/WAVE and self-contained ISO BMFF (MP4/M4A) inputs are supported");
        }
        finally { file.Position = 0; }
    }

    private static void CheckWave(FileStream f, ReadOnlySpan<byte> header)
    {
        long end=8L+BinaryPrimitives.ReadUInt32LittleEndian(header[4..8]);
        if (end!=f.Length) throw new InvalidDataException("Invalid RIFF length");
        Span<byte> h=stackalloc byte[8];
        int count=0, formats=0, data=0;
        while (f.Position<end)
        {
            if (++count>100_000||end-f.Position<8) throw new InvalidDataException("Invalid RIFF chunks");
            f.ReadExactly(h);
            long size=BinaryPrimitives.ReadUInt32LittleEndian(h[4..8]);
            long next=f.Position+size+(size&1);
            if (next>end) throw new InvalidDataException("Invalid RIFF chunk bounds");
            if (h[..4].SequenceEqual("fmt "u8))
            {
                if (++formats!=1||size<16) throw new InvalidDataException("Invalid WAVE format");
                f.ReadExactly(h[..2]);
                ushort tag=BinaryPrimitives.ReadUInt16LittleEndian(h[..2]);
                if (tag!=1&&tag!=3) throw new InvalidDataException("Only PCM or IEEE float WAVE is supported");
            }
            else if (h[..4].SequenceEqual("data"u8)) data++;
            f.Position=next;
        }
        if (formats!=1||data!=1) throw new InvalidDataException("Invalid WAVE format or data count");
    }

    private static void ScanBoxes(FileStream f, long end, int depth, ref int boxes, ref int refs, ref int movies,
        ref int tracks, ref int descriptions)
    {
        if (depth > 8) throw new InvalidDataException("ISO BMFF nesting limit");
        Span<byte> h = stackalloc byte[16];
        while (f.Position < end)
        {
            if (++boxes > 100_000 || end-f.Position < 8)
                throw new InvalidDataException("Invalid or excessive ISO BMFF boxes");
            long start = f.Position;
            f.ReadExactly(h[..8]);
            ulong size = BinaryPrimitives.ReadUInt32BigEndian(h[..4]);
            string type = System.Text.Encoding.ASCII.GetString(h[4..8]);
            if (size == 1)
            {
                if (end-f.Position < 8) throw new InvalidDataException("Invalid extended box size");
                f.ReadExactly(h[..8]);
                size = BinaryPrimitives.ReadUInt64BigEndian(h[..8]);
            }
            else if (size == 0) size = (ulong)(end-start);
            if (size > (ulong)(end-start) || size < (ulong)(f.Position-start))
                throw new InvalidDataException("Invalid ISO BMFF box length");
            long next = start+(long)size;
            if (type is "rmra" or "rmda" or "rdrf" or "moof" or "mvex" or "pssh")
                throw new InvalidDataException("Reference movies, fragmented or protected ISO BMFF are unsupported");
            if (type == "moov") movies++;
            if (type == "trak") tracks++;
            if (type is "moov" or "trak" or "mdia" or "minf" or "dinf" or "stbl")
                ScanBoxes(f,next,depth+1,ref boxes,ref refs,ref movies,ref tracks,ref descriptions);
            else if (type == "dref")
            {
                if (next-f.Position < 8) throw new InvalidDataException("Invalid data reference table");
                f.ReadExactly(h[..8]);
                uint count = BinaryPrimitives.ReadUInt32BigEndian(h[4..8]);
                if (count != 1) throw new InvalidDataException("Only one self-contained data reference per track is supported");
                for (uint i=0;i<count;i++)
                {
                    if (next-f.Position < 12) throw new InvalidDataException("Invalid data reference");
                    f.ReadExactly(h[..12]);
                    // Only the empty, self-contained URL reference is allowed.
                    if (BinaryPrimitives.ReadUInt32BigEndian(h[..4])!=12 ||
                        !h[4..8].SequenceEqual("url "u8) || BinaryPrimitives.ReadUInt32BigEndian(h[8..12])!=1)
                        throw new InvalidDataException("External or unsupported ISO BMFF data reference");
                    refs++;
                }
                if (f.Position!=next) throw new InvalidDataException("Invalid data reference length");
            }
            else if (type == "stsd")
            {
                if (next-f.Position<8) throw new InvalidDataException("Invalid sample description");
                f.ReadExactly(h[..8]);
                uint count=BinaryPrimitives.ReadUInt32BigEndian(h[4..8]);
                if (count!=1||next-f.Position<16) throw new InvalidDataException("Only one sample description per track is supported");
                long entry=f.Position;
                f.ReadExactly(h);
                uint length=BinaryPrimitives.ReadUInt32BigEndian(h[..4]);
                if (length<16||entry+length!=next||BinaryPrimitives.ReadUInt16BigEndian(h[14..16])!=1)
                    throw new InvalidDataException("Invalid sample entry or external data reference");
                // Encrypted sample entry types (enca/encv) and unknown codecs
                // never reach the OS media engine.
                if (!h[4..8].SequenceEqual("avc1"u8)&&!h[4..8].SequenceEqual("avc3"u8)&&!h[4..8].SequenceEqual("mp4a"u8))
                    throw new InvalidDataException("Only unprotected H.264 and MPEG-4 audio sample entries are supported");
                descriptions++;
            }
            f.Position=next;
        }
        if (f.Position!=end) throw new InvalidDataException("Invalid ISO BMFF container bounds");
    }

    private sealed record AudioInfo(string Codec, uint Channels, uint SampleRate, uint Bitrate, uint BitsPerSample);
    private sealed record VideoInfo(string Codec, uint Width, uint Height, uint Bitrate, uint FrameRateNumerator, uint FrameRateDenominator);
    private sealed record Info(string Container, long DurationMs, long Bytes, AudioInfo[] Audio, VideoInfo[] Video, int TimedMetadataTracks);
    private static readonly JsonSerializerOptions Camel = new() { PropertyNamingPolicy = JsonNamingPolicy.CamelCase };

    private static async Task<Info> Inspect(FileStream file)
    {
        string container=Container(file);
        using var stream=file.AsRandomAccessStream();
        using var source=MediaSource.CreateFromStream(stream,container=="wav"?"audio/wav":"video/mp4");
        var item=new MediaPlaybackItem(source);
        await source.OpenAsync();
        if (!source.IsOpen) throw new InvalidDataException("Windows media source could not open");
        if (item.AudioTracks.Count > 16 || item.VideoTracks.Count > 16 || item.TimedMetadataTracks.Count > 32)
            throw new InvalidDataException("Media track count exceeds limit");
        var audio=item.AudioTracks.Select(t => {
            var a=t.GetEncodingProperties();
            return new AudioInfo(a.Subtype,a.ChannelCount,a.SampleRate,a.Bitrate,a.BitsPerSample);
        }).ToArray();
        var video=item.VideoTracks.Select(t => {
            var v=t.GetEncodingProperties();
            return new VideoInfo(v.Subtype,v.Width,v.Height,v.Bitrate,v.FrameRate.Numerator,v.FrameRate.Denominator);
        }).ToArray();
        if (audio.Length==0 && video.Length==0) throw new InvalidDataException("No audio or video tracks recognized");
        long duration=(long)Math.Round(source.Duration?.TotalMilliseconds ?? 0);
        if (duration<=0) throw new InvalidDataException("Unknown or nonpositive duration");
        return new Info(container,duration,file.Length,audio,video,item.TimedMetadataTracks.Count);
    }

    private static async Task<object> Run(JsonElement r)
    {
        string op=StringField(r,"op");
        string path=LocalPath(r,"path");
        // Keep a read-only handle alive for the entire operation, denying
        // ordinary concurrent write/delete opens while separate WinRT streams
        // are inspected and consumed.
        using var sourceGuard=OpenInput(path);
        Info before;
        using (var file=OpenInput(path)) before=await Inspect(file);
        if (op=="inspect") return JsonSerializer.SerializeToElement(before,Camel);
        if (op!="convert") throw new InvalidDataException("Unsupported operation");
        string format=StringField(r,"format");
        if (format is not ("m4a" or "wav")) throw new InvalidDataException("Output format must be m4a or wav");
        if (before.DurationMs>MaxDurationMs) throw new InvalidDataException("Conversion limit is 10 minutes");
        if (before.Audio.Length!=1 || before.Video.Length>1 || before.TimedMetadataTracks!=0)
            throw new InvalidDataException("Conversion supports exactly one audio track, at most one video track and no timed metadata tracks");
        if (before.Audio[0].Channels is 0 or >2 || before.Audio[0].SampleRate is 0 or >96000)
            throw new InvalidDataException("Only mono/stereo audio up to 96 kHz is supported");
        if (before.Video.Any(v=>v.Width==0||v.Height==0||v.Width>4096||v.Height>4096||(ulong)v.Width*v.Height>8_400_000))
            throw new InvalidDataException("Video dimensions exceed conversion budget");
        if (!r.TryGetProperty("allowReencode",out var reencode)||reencode.ValueKind!=JsonValueKind.True)
            throw new InvalidDataException("Re-encoding and metadata loss require acknowledgement");
        if (before.Video.Length!=0 && (!r.TryGetProperty("allowVideoLoss",out var loss)||loss.ValueKind!=JsonValueKind.True))
            throw new InvalidDataException("Video will be discarded; acknowledgement required");
        string output=LocalPath(r,"output");
        // One audio-only output: Windows AAC/M4A or PCM/WAVE. Force an
        // audio-only encoding profile, even for video inputs.
        var profile=format=="m4a"?MediaEncodingProfile.CreateM4a(AudioEncodingQuality.Medium):
            MediaEncodingProfile.CreateWav(AudioEncodingQuality.Medium);
        profile.Video=null;
        using (var source=OpenInput(path))
        using (var src=source.AsRandomAccessStream())
        using (var dest=new FileStream(output,FileMode.CreateNew,FileAccess.ReadWrite,FileShare.None))
        using (var dst=dest.AsRandomAccessStream())
        {
            var transcoder=new MediaTranscoder{AlwaysReencode=true,HardwareAccelerationEnabled=false};
            var prepared=await transcoder.PrepareStreamTranscodeAsync(src,dst,profile);
            if (!prepared.CanTranscode) throw new InvalidDataException($"Windows codec cannot transcode: {prepared.FailureReason}");
            await prepared.TranscodeAsync();
            await dst.FlushAsync();
            dest.Flush(true);
            if (dest.Length<=0||dest.Length>MaxOutput)
                throw new InvalidDataException("Output exceeds 256 MiB limit");
        }
        using var generated=OpenInput(output);
        Info after=await Inspect(generated);
        if (after.Audio.Length!=1||after.Video.Length!=0 ||
            (format=="wav" ? after.Container!="wav" : after.Container!="mp4") ||
            Math.Abs(after.DurationMs-before.DurationMs)>Math.Max(500,before.DurationMs/20))
            throw new InvalidDataException("Generated audio stream or duration does not match source");
        return new { format, bytes=after.Bytes, durationMs=after.DurationMs, audio=JsonSerializer.SerializeToElement(after.Audio,Camel),
            metadataPreserved=false, videoDiscarded=before.Video.Length!=0, reencoded=true };
    }
}
