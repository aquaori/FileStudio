using System.Text.Json;
using System.Buffers.Binary;
using Windows.Data.Pdf;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;
using Windows.UI;

internal static class Program
{
    private const int MaxRequest = 128 * 1024;
    private const long MaxInput = 256L * 1024 * 1024;
    private const long MaxOutput = 128L * 1024 * 1024;
    private const uint MaxSide = 16384;
    private const ulong MaxPixels = 16_000_000;
    private const uint MaxPdfPages = 10000;

    // Do not initialize the parsers until the host has assigned the job
    // object and sent the request. Exactly one request per process.
    public static async Task Main()
    {
        object response;
        try
        {
            using var input = Console.OpenStandardInput();
            using var request = new MemoryStream();
            byte[] buffer = new byte[8192];
            int read;
            while ((read = await input.ReadAsync(buffer)) != 0)
            {
                if (request.Length + read > MaxRequest) throw new InvalidDataException("Request exceeds 128 KiB");
                request.Write(buffer, 0, read);
            }
            using var json = JsonDocument.Parse(request.ToArray());
            response = new { ok = true, data = await Run(json.RootElement) };
        }
        catch (Exception e)
        {
            response = new { ok = false, error = string.IsNullOrWhiteSpace(e.Message) ? "The Windows media engine could not open or process this file" : e.Message, hresult = $"0x{e.HResult:X8}" };
        }
        await Console.Out.WriteAsync(JsonSerializer.Serialize(response));
    }

    private static string Required(JsonElement r, string key) =>
        r.TryGetProperty(key, out var v) && v.ValueKind == JsonValueKind.String && !string.IsNullOrEmpty(v.GetString())
            ? v.GetString()! : throw new InvalidDataException($"Missing string: {key}");
    private static uint Number(JsonElement r, string key, uint fallback)
    {
        if (!r.TryGetProperty(key, out var v)) return fallback;
        return v.TryGetUInt32(out var n) ? n : throw new InvalidDataException($"Invalid unsigned integer: {key}");
    }
    private static bool Flag(JsonElement r, string key) =>
        r.TryGetProperty(key, out var v) && v.ValueKind switch
        { JsonValueKind.True => true, JsonValueKind.False => false, _ => throw new InvalidDataException($"Invalid boolean: {key}") };

    private static string Absolute(JsonElement r, string key)
    {
        var s = Required(r, key);
        if (s.Contains('\0') || s.Length > 32767 || !Path.IsPathFullyQualified(s))
            throw new InvalidDataException("Absolute file path required");
        return Path.GetFullPath(s);
    }
    private static FileStream OpenInput(string path)
    {
        var flags = File.GetAttributes(path);
        if ((flags & (FileAttributes.Directory | FileAttributes.ReparsePoint | FileAttributes.Offline | FileAttributes.Device)) != 0
            || ((uint)flags & (0x40000 | 0x400000)) != 0)
            throw new InvalidDataException("Input must be an available physical file");
        var f = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read);
        if (f.Length == 0 || f.Length > MaxInput)
        {
            f.Dispose();
            throw new InvalidDataException("Input must be between 1 byte and 256 MiB");
        }
        return f;
    }

    private static void Dimensions(uint w, uint h)
    {
        if (w == 0 || h == 0 || w > MaxSide || h > MaxSide || (ulong)w * h > MaxPixels)
            throw new InvalidDataException("Image dimensions exceed limits (16384 per side, 16 megapixels)");
    }

    private static string Codec(BitmapDecoder d)
    {
        Guid id = d.DecoderInformation.CodecId;
        if (id == BitmapDecoder.PngDecoderId) return "png";
        if (id == BitmapDecoder.JpegDecoderId) return "jpeg";
        if (id == BitmapDecoder.BmpDecoderId) return "bmp";
        if (id == BitmapDecoder.GifDecoderId) return "gif";
        if (id == BitmapDecoder.TiffDecoderId) return "tiff";
        if (id == BitmapDecoder.IcoDecoderId) return "ico";
        if (id == BitmapDecoder.JpegXRDecoderId) return "jpegxr";
        return d.DecoderInformation.FriendlyName;
    }

    // WIC can expose only the default image of APNG. Detect the standardized
    // animation chunks independently so conversion never silently drops frames.
    private static bool AnimatedPng(FileStream stream)
    {
        Span<byte> signature = stackalloc byte[8];
        try
        {
            if (stream.Length < 8) return false;
            stream.ReadExactly(signature);
            if (!signature.SequenceEqual(new byte[] {137,80,78,71,13,10,26,10})) return false;
            Span<byte> header = stackalloc byte[8];
            for (int count = 0; count < 100_000; count++)
            {
                stream.ReadExactly(header);
                uint len = BinaryPrimitives.ReadUInt32BigEndian(header[..4]);
                if ((long)len + 4 > stream.Length - stream.Position)
                    throw new InvalidDataException("Truncated PNG chunk");
                var type = header[4..];
                if (type.SequenceEqual("acTL"u8) || type.SequenceEqual("fcTL"u8) || type.SequenceEqual("fdAT"u8))
                    return true;
                if (type.SequenceEqual("IEND"u8)) return false;
                stream.Seek((long)len + 4, SeekOrigin.Current);
            }
            throw new InvalidDataException("PNG chunk count exceeds inspection limit");
        }
        finally { stream.Position = 0; }
    }
    private static bool Convertible(BitmapDecoder d, bool apng) =>
        !apng && d.FrameCount == 1 && Codec(d) is "png" or "jpeg" or "bmp" or "tiff" or "gif";

    private static object ImageInfo(BitmapDecoder d, long bytes, bool apng) => new
    {
        format = Codec(d), width = d.PixelWidth, height = d.PixelHeight,
        orientedWidth = d.OrientedPixelWidth, orientedHeight = d.OrientedPixelHeight,
        frames = d.FrameCount, dpiX = d.DpiX, dpiY = d.DpiY,
        pixelFormat = d.BitmapPixelFormat.ToString(), alphaMode = d.BitmapAlphaMode.ToString(),
        bytes, animationStatus = apng ? "apng" : d.FrameCount > 1 ? "multi-frame" : "not detected by codec",
        conversionSupported = Convertible(d, apng), exif = "not enumerated", colorProfile = "not enumerated"
    };

    private static Guid Encoder(string format) => format switch
    {
        "png" => BitmapEncoder.PngEncoderId, "jpeg" => BitmapEncoder.JpegEncoderId,
        "bmp" => BitmapEncoder.BmpEncoderId, "tiff" => BitmapEncoder.TiffEncoderId,
        _ => throw new InvalidDataException("Output format must be png, jpeg, bmp or tiff")
    };

    private static async Task<object> Image(JsonElement r, FileStream source, bool convert)
    {
        bool apng = AnimatedPng(source);
        using var stream = source.AsRandomAccessStream();
        var d = await BitmapDecoder.CreateAsync(stream);
        if (!convert) return ImageInfo(d, source.Length, apng);

        Dimensions(d.PixelWidth, d.PixelHeight);
        if (!Convertible(d, apng))
            throw new InvalidDataException("Multi-frame, animated or unsupported source codec cannot be converted by this version");
        if (!Flag(r, "allowMetadataLoss"))
            throw new InvalidDataException("Conversion re-encodes pixels and does not preserve EXIF, ICC profiles or other source metadata; acknowledgement required");
        var format = Required(r, "format");
        var codec = Encoder(format);
        var w = Number(r, "width", d.OrientedPixelWidth);
        var h = Number(r, "height", d.OrientedPixelHeight);
        Dimensions(w, h);
        var angle = Number(r, "rotation", 0);
        var rotation = angle switch
        {
            0 => BitmapRotation.None, 90 => BitmapRotation.Clockwise90Degrees,
            180 => BitmapRotation.Clockwise180Degrees, 270 => BitmapRotation.Clockwise270Degrees,
            _ => throw new InvalidDataException("Rotation must be 0, 90, 180 or 270")
        };
        if ((format is "jpeg" or "bmp") && !Flag(r, "allowAlphaLoss"))
            throw new InvalidDataException("JPEG/BMP output flattens alpha on white; acknowledgement required");
        // Decode EXIF-normalized BGRA in sRGB; use the WIC encoder transform
        // for user resize and rotation. Flatten only formats without alpha.
        var pixels = await d.GetPixelDataAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Straight,
            new BitmapTransform(), ExifOrientationMode.RespectExifOrientation, ColorManagementMode.ColorManageToSRgb);
        byte[] raw = pixels.DetachPixelData();
        if ((ulong)raw.Length != (ulong)d.OrientedPixelWidth * d.OrientedPixelHeight * 4)
            throw new InvalidDataException("Unexpected decoded pixel size");
        bool flatten = format is "jpeg" or "bmp";
        if (flatten)
            for (int i = 0; i < raw.Length; i += 4)
            {
                int a = raw[i+3];
                for (int k = 0; k < 3; k++)
                    raw[i+k] = (byte)((raw[i+k]*a + 255*(255-a) + 127)/255);
                raw[i+3] = 255;
            }
        var finalW = angle is 90 or 270 ? h : w;
        var finalH = angle is 90 or 270 ? w : h;
        var output = Absolute(r, "output");
        using var file = new FileStream(output, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None);
        using var target = file.AsRandomAccessStream();
        var encoder = await BitmapEncoder.CreateAsync(codec, target);
        encoder.SetPixelData(BitmapPixelFormat.Bgra8, flatten ? BitmapAlphaMode.Ignore : BitmapAlphaMode.Straight,
            d.OrientedPixelWidth, d.OrientedPixelHeight, 96, 96, raw);
        encoder.BitmapTransform.ScaledWidth = w;
        encoder.BitmapTransform.ScaledHeight = h;
        encoder.BitmapTransform.Rotation = rotation;
        encoder.BitmapTransform.InterpolationMode = BitmapInterpolationMode.Fant;
        await encoder.FlushAsync();
        await target.FlushAsync();
        file.Flush(true);
        if (file.Length <= 0 || file.Length > MaxOutput) throw new InvalidDataException("Generated image exceeds output limit");
        target.Seek(0);
        var verified = await BitmapDecoder.CreateAsync(target);
        if (Codec(verified) != format || verified.PixelWidth != finalW || verified.PixelHeight != finalH)
            throw new InvalidDataException("Encoded image format or dimensions do not match the request");
        return new { format, width = finalW, height = finalH, bytes = file.Length, metadataPreserved = false, colorSpace = "sRGB" };
    }

    private static async Task<object> Pdf(JsonElement r, FileStream source, bool render)
    {
        using var stream = source.AsRandomAccessStream();
        PdfDocument doc;
        try { doc = await PdfDocument.LoadFromStreamAsync(stream); }
        catch (Exception e)
        {
            throw new InvalidDataException($"Unable to open PDF (password-required, corrupt or unsupported PDF; engine code 0x{e.HResult:X8}). Password entry is not supported.", e);
        }
        if (doc.PageCount == 0 || doc.PageCount > MaxPdfPages)
            throw new InvalidDataException("PDF page count exceeds supported range");
        var pageIndex = Number(r, "page", 0);
        if (pageIndex >= doc.PageCount) throw new InvalidDataException("PDF page index out of range (zero-based)");
        using var page = doc.GetPage(pageIndex);
        var size = page.Size;
        if (!double.IsFinite(size.Width) || !double.IsFinite(size.Height) || size.Width <= 0 || size.Height <= 0)
            throw new InvalidDataException("Invalid PDF page size");
        if (!render) return new { format = "pdf", pages = doc.PageCount, passwordProtected = doc.IsPasswordProtected,
            page = pageIndex, widthDip = size.Width, heightDip = size.Height, rotation = page.Rotation.ToString(),
            bytes = source.Length, signature = "not inspected", metadata = "not enumerated" };
        var width = Number(r, "width", 1024);
        double calculated = Math.Round(width * size.Height / size.Width);
        if (!double.IsFinite(calculated) || calculated < 1 || calculated > MaxSide)
            throw new InvalidDataException("PDF render dimensions out of range");
        var height = (uint)calculated;
        Dimensions(width, height);
        var output = Absolute(r, "output");
        using var file = new FileStream(output, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None);
        using var target = file.AsRandomAccessStream();
        await page.RenderToStreamAsync(target, new PdfPageRenderOptions
        {
            DestinationWidth = width, DestinationHeight = height, BitmapEncoderId = BitmapEncoder.PngEncoderId,
            BackgroundColor = Color.FromArgb(255,255,255,255)
        });
        await target.FlushAsync();
        file.Flush(true);
        if (file.Length <= 0 || file.Length > MaxOutput) throw new InvalidDataException("PDF render output exceeds limit");
        target.Seek(0);
        var verified = await BitmapDecoder.CreateAsync(target);
        if (Codec(verified) != "png" || verified.PixelWidth != width || verified.PixelHeight != height)
            throw new InvalidDataException("Rendered page format or dimensions do not match the request");
        return new { format = "png", page = pageIndex, width, height, bytes = file.Length,
            sourceModified = false, signature = "not inspected" };
    }

    private static async Task<object> Run(JsonElement r)
    {
        var op = Required(r, "op");
        if (op == "pdf_structure_probe") return PdfStructure.Run(r, false);
        if (op == "pdf_structure_edit") return PdfStructure.Run(r, true);
        using var source = OpenInput(Absolute(r, "path"));
        return op switch
        {
            "image_inspect" => await Image(r, source, false),
            "image_convert" => await Image(r, source, true),
            "pdf_inspect" => await Pdf(r, source, false),
            "pdf_render" => await Pdf(r, source, true),
            _ => throw new InvalidDataException("Unknown media worker operation")
        };
    }
}
