using System.Text.Json;
using PdfSharp.Pdf;
using PdfSharp.Pdf.Advanced;
using PdfSharp.Pdf.IO;

// Structure manipulation uses PDFsharp's parsed document graph and page
// importer. Never reconstruct pages from raster images.
internal static class PdfStructure
{
    private const int MaxDocuments=16;
    private const int MaxPages=1000;
    private const long MaxBytes=128L*1024*1024;
    private static readonly HashSet<string> ForbiddenKeys=new(StringComparer.Ordinal){
        "/AcroForm","/Annots","/AA","/OpenAction","/JavaScript","/JS","/EmbeddedFiles","/EmbeddedFile",
        "/AF","/RichMedia","/XFA","/ByteRange","/Perms","/DSS","/StructTreeRoot","/OCProperties",
        "/FFilter","/FDecodeParms","/Collection","/PresSteps","/Encrypt","/EncryptMetadata"
    };
    private static readonly HashSet<string> ForbiddenNames=new(StringComparer.Ordinal){
        "/Sig","/DocTimeStamp","/Action","/Launch","/JavaScript","/URI","/GoToR","/GoToE","/SubmitForm",
        "/ImportData","/Rendition","/RichMedia","/EmbeddedFile","/Filespec","/Movie","/Sound","/3D"
    };

    private static string Required(JsonElement r,string key) =>
        r.TryGetProperty(key,out var v)&&v.ValueKind==JsonValueKind.String&&!string.IsNullOrEmpty(v.GetString())
            ? v.GetString()! : throw new InvalidDataException($"Missing string: {key}");

    private static string LocalPath(string path)
    {
        if(path.Length<3||path.Length>32767||!char.IsAsciiLetter(path[0])||path[1]!=':'||
           (path[2]!='\\'&&path[2]!='/')||path[2..].Contains(':')||path.Contains('\0'))
            throw new InvalidDataException("PDF editing requires ordinary local drive paths");
        path=Path.GetFullPath(path);
        if(new DriveInfo(Path.GetPathRoot(path)!).DriveType!=DriveType.Fixed)
            throw new InvalidDataException("PDF editing supports fixed local drives only");
        for(DirectoryInfo? d=Directory.GetParent(path);d!=null;d=d.Parent){
            if(((uint)d.Attributes&(0x400|0x1000|0x40000|0x400000))!=0)
                throw new InvalidDataException("PDF editing rejects reparse/offline directories");
        }
        return path;
    }

    private static FileStream OpenInput(string path)
    {
        var flags=File.GetAttributes(path);
        if((flags&(FileAttributes.Directory|FileAttributes.Device|FileAttributes.ReparsePoint|FileAttributes.Offline))!=0||
            ((uint)flags&(0x40000|0x400000))!=0)
            throw new InvalidDataException("PDF input must be an available physical file");
        var file=new FileStream(path,FileMode.Open,FileAccess.Read,FileShare.Read);
        if(file.Length<5||file.Length>MaxBytes){
            file.Dispose();throw new InvalidDataException("PDF file exceeds structure-editing size limit");
        }
        return file;
    }

    // Examine objects using the library, not an independent PDF parser.
    // This intentionally rejects complex/active documents rather than
    // pretending to preserve forms, signatures, annotations and layers.
    private static void CheckDocument(PdfDocument document)
    {
        if(document.SecuritySettings.IsEncrypted)
            throw new InvalidDataException("Encrypted PDFs cannot be edited");
        if(document.PageCount<1||document.PageCount>MaxPages)
            throw new InvalidDataException("PDF page count exceeds 1000");
        var seen=new HashSet<PdfItem>(ReferenceEqualityComparer.Instance);
        var pending=new Stack<PdfItem>();
        foreach(var item in document.Internals.GetAllObjects())pending.Push(item);
        var visited=0;
        while(pending.Count!=0){
            var item=pending.Pop();
            if(!seen.Add(item))continue;
            if(++visited>500_000||pending.Count>500_000)
                throw new InvalidDataException("PDF object graph exceeds editing budget");
            if(item is PdfReference reference){
                if(reference.Value is PdfItem value)pending.Push(value);
            }else if(item is PdfDictionary dictionary){
                var elements=dictionary.Elements;
                if(elements.ContainsKey("/Filter")&&elements.GetName("/Filter") is "/Standard" or "/Adobe.PubSec")
                    throw new InvalidDataException("Encrypted PDFs cannot be edited");
                foreach(var key in elements.Keys){
                    if(ForbiddenKeys.Contains(key))
                        throw new InvalidDataException($"PDF contains unsupported interactive, signed, embedded or structured content: {key}");
                    if(elements[key] is PdfItem value)pending.Push(value);
                }
                if(dictionary.Stream!=null&&elements.ContainsKey("/F"))
                    throw new InvalidDataException("External PDF streams are unsupported");
                foreach(var key in new[]{"/Type","/Subtype","/FT","/S"}){
                    if(elements.ContainsKey(key)&&ForbiddenNames.Contains(elements.GetName(key)))
                        throw new InvalidDataException($"PDF contains unsupported active or signed content: {elements.GetName(key)}");
                }
            }else if(item is PdfArray array){
                foreach(var child in array.Elements)if(child is PdfItem value)pending.Push(value);
            }
        }
    }

    private sealed record PageSpec(double Width,double Height,int Rotation);
    // PDFsharp 6.2.4's reader clears its active encryption state after
    // import. Its parsed trailer retains the Encrypt entry (see upstream
    // PdfReader.OpenFromStream and PdfTrailer.Finish at tag v6.2.4).
    // No public trailer accessor exists in this version. Pin the package,
    // read this one library-owned property, and fail closed if it changes.
    // This is not a byte-level PDF parser or password bypass.
    private static void RequireUnencryptedTrailer(PdfDocument document)
    {
        var property=typeof(PdfDocument).GetProperty("Trailer",
            System.Reflection.BindingFlags.Instance|System.Reflection.BindingFlags.NonPublic);
        if(property?.GetValue(document) is not PdfDictionary trailer)
            throw new InvalidDataException("PDFsharp trailer compatibility check failed; editing unavailable");
        if(trailer.Elements.ContainsKey("/Encrypt"))
            throw new InvalidDataException("Encrypted/password-required PDFs cannot be edited");
    }
    private static PdfDocument OpenPlain(FileStream file)
    {
        // PDFsharp resets the encryption handler on import. Require the
        // independent Windows PDF engine to recognize an unprotected PDF
        // before import. Do not prompt for, accept or retry passwords.
        using (var handle=OpenInput(file.Name))
        using (var stream=handle.AsRandomAccessStream()){
            Windows.Data.Pdf.PdfDocument probe;
            try { probe=Windows.Data.Pdf.PdfDocument.LoadFromStreamAsync(stream).AsTask().GetAwaiter().GetResult(); }
            catch(Exception e){throw new InvalidDataException("Encrypted/password-required, corrupt or unsupported PDF cannot be edited",e);}
            if(probe.IsPasswordProtected)throw new InvalidDataException("Encrypted/password-required PDFs cannot be edited");
        }
        file.Position=0;
        var document=PdfReader.Open(file,PdfDocumentOpenMode.Import,args=>args.Abort=true)
            ?? throw new InvalidDataException("Encrypted/password-required PDFs cannot be edited");
        try {RequireUnencryptedTrailer(document);return document;}
        catch {document.Dispose();throw;}
    }
    private static PageSpec Spec(PdfPage page,int delta=0){
        var box=page.MediaBox;
        double w=box.Width,h=box.Height;
        if(!double.IsFinite(w)||!double.IsFinite(h)||w<=0||h<=0||w>14400||h>14400)
            throw new InvalidDataException("PDF media box outside supported dimensions");
        int angle=page.Rotate;
        if(angle%90!=0)throw new InvalidDataException("Unsupported PDF page rotation");
        return new PageSpec(w,h,((angle+delta)%360+360)%360);
    }
    private static int[] ReadPages(JsonElement request,int count,bool required){
        if(!request.TryGetProperty("pages",out var pages)){
            if(required)throw new InvalidDataException("Explicit pages required");
            return Enumerable.Range(0,count).ToArray();
        }
        if(pages.ValueKind!=JsonValueKind.Array||pages.GetArrayLength()==0||pages.GetArrayLength()>MaxPages)
            throw new InvalidDataException("Invalid page selection");
        var result=pages.EnumerateArray().Select(p=>p.TryGetInt32(out var n)&&n>=0&&n<count?n:
            throw new InvalidDataException("PDF page index out of range")).ToArray();
        if(result.Distinct().Count()!=result.Length)throw new InvalidDataException("Duplicate PDF pages are not supported");
        return result;
    }

    public static object Run(JsonElement request,bool execute)
    {
        string action=Required(request,"action");
        if(action is not ("extract" or "rotate" or "merge"))throw new InvalidDataException("Unknown PDF structure action");
        if(!request.TryGetProperty("allowDocumentLoss",out var consent)||consent.ValueKind!=JsonValueKind.True)
            throw new InvalidDataException("Acknowledge loss of document-level metadata, outlines and signatures before editing");
        if(!request.TryGetProperty("paths",out var paths)||paths.ValueKind!=JsonValueKind.Array||
            paths.GetArrayLength()<1||paths.GetArrayLength()>MaxDocuments)
            throw new InvalidDataException("PDF source count must be 1-16");
        var names=paths.EnumerateArray().Select(p=>p.ValueKind==JsonValueKind.String?
            LocalPath(p.GetString()!):throw new InvalidDataException("Invalid PDF path")).ToArray();
        if(names.Distinct(StringComparer.OrdinalIgnoreCase).Count()!=names.Length||
           (action=="merge"?names.Length<2:names.Length!=1))
            throw new InvalidDataException("Invalid or duplicate PDF source selection");
        var handles=new List<FileStream>();
        var documents=new List<PdfDocument>();
        try{
            long bytes=0;
            int totalPages=0;
            foreach(var name in names){
                var file=OpenInput(name);handles.Add(file);
                bytes+=file.Length;
                if(bytes>MaxBytes)throw new InvalidDataException("Combined PDF inputs exceed 128 MiB");
                // Import mode is read-only, with no password entry or
                // signature-validation network activity.
                var document=OpenPlain(file);
                documents.Add(document);
                CheckDocument(document);
                totalPages+=document.PageCount;
                if(totalPages>MaxPages)throw new InvalidDataException("Combined PDF pages exceed 1000");
            }
            var pages=new List<(PdfPage Source,int Delta,PageSpec Expected)>();
            if(action=="merge"){
                if(request.TryGetProperty("pages",out _)||request.TryGetProperty("rotation",out _))
                    throw new InvalidDataException("Merge takes whole documents in input order");
                foreach(var doc in documents)
                    foreach(var page in doc.Pages)pages.Add((page,0,Spec(page)));
            }else{
                var doc=documents[0];
                var selected=ReadPages(request,doc.PageCount,action=="extract");
                if(action=="extract"){
                    if(request.TryGetProperty("rotation",out _))throw new InvalidDataException("Extraction does not rotate");
                    foreach(int n in selected){var page=doc.Pages[n];pages.Add((page,0,Spec(page)));}
                }else{
                    if(!request.TryGetProperty("rotation",out var angle)||!angle.TryGetInt32(out int rotation)||rotation is not (90 or 180 or 270))
                        throw new InvalidDataException("Rotation must be 90, 180 or 270 degrees clockwise");
                    var chosen=selected.ToHashSet();
                    for(int i=0;i<doc.PageCount;i++){
                        var page=doc.Pages[i];int delta=chosen.Contains(i)?rotation:0;
                        pages.Add((page,delta,Spec(page,delta)));
                    }
                }
            }
            var counts=documents.Select(d=>d.PageCount).ToArray();
            if(!execute)return new {format="pdf",action,sourcePages=counts,pages=pages.Count,inputBytes=bytes,engine="PDFsharp 6.2.4"};
            string output=LocalPath(Required(request,"output"));
            using(var result=new PdfDocument()){
                foreach(var item in pages){
                    var page=result.AddPage(item.Source);
                    if(item.Delta!=0)page.Rotate=item.Expected.Rotation;
                }
                using var file=new FileStream(output,FileMode.CreateNew,FileAccess.ReadWrite,FileShare.None);
                result.Save(file,false);file.Flush(true);
                if(file.Length<5||file.Length>MaxBytes)throw new InvalidDataException("Generated PDF exceeds 128 MiB");
            }
            using var verifyFile=OpenInput(output);
            using var verified=OpenPlain(verifyFile);
            CheckDocument(verified);
            if(verified.PageCount!=pages.Count)throw new InvalidDataException("Generated PDF page count mismatch");
            for(int i=0;i<pages.Count;i++){
                var expected=pages[i].Expected;var actual=Spec(verified.Pages[i]);
                if(Math.Abs(expected.Width-actual.Width)>0.01||Math.Abs(expected.Height-actual.Height)>0.01||expected.Rotation!=actual.Rotation)
                    throw new InvalidDataException($"Generated PDF page geometry mismatch at index {i}");
            }
            return new {format="pdf",action,sourcePages=counts,pages=pages.Count,bytes=verifyFile.Length,engine="PDFsharp 6.2.4",rasterized=false,sourceModified=false};
        }finally{
            foreach(var doc in documents)doc.Dispose();
            foreach(var handle in handles)handle.Dispose();
        }
    }
}
