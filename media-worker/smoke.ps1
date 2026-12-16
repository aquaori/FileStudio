param([string]$Worker = (Join-Path $PSScriptRoot 'bin/Release/net8.0-windows10.0.19041.0/win-x64/file-studio-media-worker.exe'))
$ErrorActionPreference = 'Stop'
$Worker = (Resolve-Path -LiteralPath $Worker).Path
$root = Join-Path $PSScriptRoot ('test-results/' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $root | Out-Null
function Assert($condition, [string]$message) {
    if (!$condition) { throw $message }
}
function Run([hashtable]$request, [bool]$success=$true) {
    $psi = [Diagnostics.ProcessStartInfo]::new()
    $psi.FileName = $Worker
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardInput = $true
    $psi.RedirectStandardOutput = $true
    $process = [Diagnostics.Process]::Start($psi)
    try {
        $process.StandardInput.Write(($request | ConvertTo-Json -Compress))
        $process.StandardInput.Close()
        $read = $process.StandardOutput.ReadToEndAsync()
        if (!$process.WaitForExit(30000)) { $process.Kill(); throw 'Worker timeout' }
        $result = $read.GetAwaiter().GetResult() | ConvertFrom-Json
        Write-Host ($result | ConvertTo-Json -Compress -Depth 8)
        Assert ($process.ExitCode -eq 0) 'Worker terminated'
        Assert ($result.ok -eq $success) ("Unexpected worker result for " + $request.op)
        return $result.data
    } finally { $process.Dispose() }
}
Add-Type -AssemblyName System.Drawing
$source = Join-Path $root 'source.png'
$image = [Drawing.Bitmap]::new(3,2)
try {
    $image.SetPixel(0,0,[Drawing.Color]::Red)
    $image.SetPixel(2,0,[Drawing.Color]::Blue)
    $image.SetPixel(0,1,[Drawing.Color]::Green)
    $image.SetPixel(2,1,[Drawing.Color]::FromArgb(128,255,255,255))
    $image.Save($source,[Drawing.Imaging.ImageFormat]::Png)
} finally { $image.Dispose() }
$originalHash = (Get-FileHash $source).Hash
$info = Run @{op='image_inspect';path=$source}
Assert ($info.width -eq 3 -and $info.height -eq 2 -and $info.format -eq 'png') 'PNG metadata'
foreach ($format in @('png','jpeg','bmp','tiff')) {
    $out = Join-Path $root ('converted.' + $format)
    $req = @{op='image_convert';path=$source;output=$out;format=$format;width=6;height=4;rotation=90;allowMetadataLoss=$true;allowAlphaLoss=$true}
    $null = Run $req
    $actual = Run @{op='image_inspect';path=$out}
    Assert ($actual.width -eq 4 -and $actual.height -eq 6 -and $actual.format -eq $format) 'Transformed dimensions or codec wrong'
    if ($format -in @('png','tiff')) {
        $bitmap = [Drawing.Bitmap]::new($out)
        try {
            Assert ($bitmap.GetPixel(3,0).R -gt 245 -and $bitmap.GetPixel(3,0).G -lt 10) 'Rotation: red top-left should move to top-right'
            Assert ($bitmap.GetPixel(0,5).A -eq 128) 'Alpha not preserved'
        } finally { $bitmap.Dispose() }
    }
    $hash = (Get-FileHash $out).Hash
    $null = Run $req $false
    Assert ((Get-FileHash $out).Hash -eq $hash) 'Existing output changed'
}
$null = Run @{op='image_convert';path=$source;output=(Join-Path $root 'missing.png');format='png'} $false
$null = Run @{op='image_convert';path=$source;output=(Join-Path $root 'missing.jpg');format='jpeg';allowMetadataLoss=$true} $false
$null = Run @{op='image_convert';path=$source;output=(Join-Path $root 'too-big.png');format='png';width=16000;height=16000;allowMetadataLoss=$true} $false
Assert ((Get-FileHash $source).Hash -eq $originalHash) 'Input modified'
# Known two-frame synthetic GIF/APNG. APNG requires an independent check
# because the Windows decoder may expose only the default PNG frame.
$animatedGif = Join-Path $root 'animated.gif'
[IO.File]::WriteAllBytes($animatedGif,[Convert]::FromBase64String('R0lGODlhAwACAIEAAP8AAAAAAAAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQACgAAACwAAAAAAwACAAAIBgABCBwYEAAh+QQBCgABACwAAAAAAwACAIEAAP8AAAAAAAAAAAAIBgABCBwYEAA7'))
$info = Run @{op='image_inspect';path=$animatedGif}
Assert ($info.frames -eq 2 -and !$info.conversionSupported) 'GIF animation status'
$null = Run @{op='image_convert';path=$animatedGif;output=(Join-Path $root 'gif-lost.png');format='png';allowMetadataLoss=$true} $false
$animatedPng = Join-Path $root 'animated.png'
[IO.File]::WriteAllBytes($animatedPng,[Convert]::FromBase64String('iVBORw0KGgoAAAANSUhEUgAAAAMAAAACCAYAAACddGYaAAAACGFjVEwAAAACAAAAAPONk3AAAAAaZmNUTAAAAAAAAAADAAAAAgAAAAAAAAAAAAEACgAAP7ZcWAAAABNJREFUeJxj/M/A8J8BCpgYkAAALx8CAqGwS3sAAAAaZmNUTAAAAAEAAAADAAAAAgAAAAAAAAAAAAEACgAApMW2jAAAABdmZEFUAAAAAnicY2Rg+P+fAQqYGJAAAC0hAgJ2PFovAAAAAElFTkSuQmCC'))
$info = Run @{op='image_inspect';path=$animatedPng}
Assert ($info.animationStatus -eq 'apng' -and !$info.conversionSupported) 'APNG animation status'
$null = Run @{op='image_convert';path=$animatedPng;output=(Join-Path $root 'apng-lost.png');format='png';allowMetadataLoss=$true} $false
# 6x4 JPEG with EXIF orientation 6 (90 degrees clockwise).
$oriented = Join-Path $root 'oriented.jpg'
[IO.File]::WriteAllBytes($oriented,[Convert]::FromBase64String('/9j/4AAQSkZJRgABAQAAAQABAAD/4QAiRXhpZgAATU0AKgAAAAgAAQESAAMAAAABAAYAAAAAAAD/2wBDAAgGBgcGBQgHBwcJCQgKDBQNDAsLDBkSEw8UHRofHh0aHBwgJC4nICIsIxwcKDcpLDAxNDQ0Hyc5PTgyPC4zNDL/2wBDAQkJCQwLDBgNDRgyIRwhMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjIyMjL/wAARCAAEAAYDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDi6KKK+ZP3E//Z'))
$info = Run @{op='image_inspect';path=$oriented}
Assert ($info.width -eq 6 -and $info.height -eq 4 -and $info.orientedWidth -eq 4 -and $info.orientedHeight -eq 6) 'EXIF orientation metadata'
$normalized = Join-Path $root 'normalized.png'
$null = Run @{op='image_convert';path=$oriented;output=$normalized;format='png';allowMetadataLoss=$true}
$actual = Run @{op='image_inspect';path=$normalized}
Assert ($actual.width -eq 4 -and $actual.height -eq 6 -and $actual.orientedWidth -eq 4) 'EXIF normalization'
# Minimal two-page standards-compliant PDF fixture; deliberately construct a
# valid xref instead of depending on a PDF application or a generated preview.
$pdfPath = Join-Path $root 'two-pages.pdf'
$ascii = [Text.Encoding]::ASCII
$content = '1 0 0 rg 0 0 200 100 re f'
$objects = @(
    '<< /Type /Catalog /Pages 2 0 R >>',
    '<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R >>',
    ("<< /Length " + $content.Length + " >>`nstream`n" + $content + "`nendstream"),
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] /Contents 4 0 R >>'
)
$pdf = "%PDF-1.4`n"
$offsets = @()
for ($i=0; $i -lt $objects.Count; $i++) {
    $offsets += $ascii.GetByteCount($pdf)
    $pdf += "$($i+1) 0 obj`n$($objects[$i])`nendobj`n"
}
$xref = $ascii.GetByteCount($pdf)
$pdf += "xref`n0 6`n0000000000 65535 f `n"
foreach ($offset in $offsets) { $pdf += ("{0:D10} 00000 n `n" -f $offset) }
$pdf += "trailer`n<< /Size 6 /Root 1 0 R >>`nstartxref`n$xref`n%%EOF`n"
[IO.File]::WriteAllText($pdfPath,$pdf,$ascii)
$pdfHash = (Get-FileHash $pdfPath).Hash
$info = Run @{op='pdf_inspect';path=$pdfPath;page=1}
Assert ($info.pages -eq 2 -and $info.widthDip -lt $info.heightDip) 'PDF page metadata'
$render = Join-Path $root 'page.png'
$null = Run @{op='pdf_render';path=$pdfPath;page=0;width=200;output=$render}
$actual = Run @{op='image_inspect';path=$render}
Assert ($actual.width -eq 200 -and $actual.height -eq 100 -and $actual.format -eq 'png') 'PDF actual output dimensions'
$bitmap = [Drawing.Bitmap]::new($render)
try { Assert ($bitmap.GetPixel(100,50).R -gt 240 -and $bitmap.GetPixel(100,50).G -lt 15) 'PDF content did not render' } finally { $bitmap.Dispose() }
$null = Run @{op='pdf_render';path=$pdfPath;page=2;width=100;output=(Join-Path $root 'invalid.png')} $false
Assert ((Get-FileHash $pdfPath).Hash -eq $pdfHash) 'PDF modified'
$corrupt = Join-Path $root 'corrupt.pdf'
[IO.File]::WriteAllText($corrupt,'not a PDF')
$null = Run @{op='pdf_inspect';path=$corrupt} $false
# Synthetic AES-128 encrypted single-page PDF (password required).
$encrypted = Join-Path $root 'encrypted.pdf'
[IO.File]::WriteAllBytes($encrypted,[Convert]::FromBase64String('JVBERi0xLjcKJcK1wrYKCjEgMCBvYmoKPDwvVHlwZS9DYXRhbG9nL1BhZ2VzIDIgMCBSPj4KZW5kb2JqCgoyIDAgb2JqCjw8L1R5cGUvUGFnZXMvQ291bnQgMS9LaWRzWzQgMCBSXT4+CmVuZG9iagoKMyAwIG9iago8PD4+CmVuZG9iagoKNCAwIG9iago8PC9UeXBlL1BhZ2UvTWVkaWFCb3hbMCAwIDIwMCAxMDBdL1JvdGF0ZSAwL1Jlc291cmNlcyAzIDAgUi9QYXJlbnQgMiAwIFI+PgplbmRvYmoKCnhyZWYKMCA1CjAwMDAwMDAwMDAgNjU1MzUgZiAKMDAwMDAwMDAxNiAwMDAwMCBuIAowMDAwMDAwMDYyIDAwMDAwIG4gCjAwMDAwMDAxMTQgMDAwMDAgbiAKMDAwMDAwMDEzNSAwMDAwMCBuIAoKdHJhaWxlcgo8PC9TaXplIDUvUm9vdCAxIDAgUi9JRFs8QzM4RUMzOTdDMjlGQzM4QkMyQjlDM0IxQzM4NjExQzI+PDA0Mzc3REVGNUE1OEE2ODA0Qjg0MUY3RkZCMTgxN0YxPl0vRW5jcnlwdDw8L0ZpbHRlci9TdGFuZGFyZC9SIDQvViA0L0xlbmd0aCAxMjgvUCAtNC9FbmNyeXB0TWV0YWRhdGEgdHJ1ZS9TdG1GL1N0ZENGL1N0ckYvU3RkQ0YvQ0Y8PC9TdGRDRjw8L0F1dGhFdmVudC9Eb2NPcGVuL0NGTS9BRVNWMi9MZW5ndGggMTY+Pj4+L088Q0FFMTJBMTM3MDY0MzdCMkExMzNBMjAyMUMyQzdGMUYxQjA2OTJEODcwNjZFRkRCRUY3QjFCMDBFNkM2MDc1OD4vVTwzMzk5MjVBMTFEMUVGMkNGMTgxN0FFRENDNDkzNThDQjI4QkY0RTVFNEU3NThBNDE2NDAwNEU1NkZGRkEwMTA4Pj4+Pj4Kc3RhcnR4cmVmCjIyNgolJUVPRgo='))
$null = Run @{op='pdf_inspect';path=$encrypted} $false
Write-Host "PASS: media smoke $root"
