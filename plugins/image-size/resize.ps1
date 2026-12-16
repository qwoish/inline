# Image size: resizes INLINE_FIELD_PICTURE with Windows' own System.Drawing and saves the
# result next to it. Prints a sentence, then the new file's path as the last line.
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$inv = [Globalization.CultureInfo]::InvariantCulture

function Fail($message) {
    [Console]::Error.WriteLine($message)
    exit 1
}

$source = $env:INLINE_FIELD_PICTURE
$side = [int][Math]::Round([double]::Parse($env:INLINE_FIELD_SIDE, $inv))
if ($side -lt 1 -or $side -gt 20000) { Fail 'Longest side is a number of pixels from 1 to 20000.' }

try { $image = [System.Drawing.Image]::FromFile($source) }
catch { Fail "Windows can't read that as a picture. Use PNG, JPEG, GIF, BMP or TIFF." }

try {
    # Photos carry their orientation separately; apply it so the result stands upright.
    if ($image.PropertyIdList -contains 0x0112) {
        $turn = @{ 2 = 'RotateNoneFlipX'; 3 = 'Rotate180FlipNone'; 4 = 'Rotate180FlipX'; 5 = 'Rotate90FlipX'; 6 = 'Rotate90FlipNone'; 7 = 'Rotate270FlipX'; 8 = 'Rotate270FlipNone' }
        $o = [int]$image.GetPropertyItem(0x0112).Value[0]
        if ($turn.ContainsKey($o)) { $image.RotateFlip($turn[$o]) }
    }
    $w = $image.Width
    $h = $image.Height
    $scale = [Math]::Min(1.0, $side / [double][Math]::Max($w, $h))
    $nw = [Math]::Max(1, [int][Math]::Round($w * $scale))
    $nh = [Math]::Max(1, [int][Math]::Round($h * $scale))

    $ext = [IO.Path]::GetExtension($source).ToLowerInvariant()
    $format = $env:INLINE_FIELD_FORMAT
    if ($format -eq 'Same') { $format = if ($ext -in '.jpg', '.jpeg') { 'JPEG' } else { 'PNG' } }
    $newExt = if ($format -eq 'JPEG') { '.jpg' } else { '.png' }

    $folder = [IO.Path]::GetDirectoryName($source)
    $base = [IO.Path]::GetFileNameWithoutExtension($source) + '-' + [Math]::Max($nw, $nh)
    $target = Join-Path $folder ($base + $newExt)
    $n = 2
    while (Test-Path -LiteralPath $target) {
        $target = Join-Path $folder ("$base ($n)" + $newExt)
        $n++
    }

    $bitmap = New-Object System.Drawing.Bitmap $nw, $nh
    $g = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $g.InterpolationMode = 'HighQualityBicubic'
        $g.PixelOffsetMode = 'HighQuality'
        $g.CompositingQuality = 'HighQuality'
        $g.SmoothingMode = 'HighQuality'
        if ($format -eq 'JPEG') { $g.Clear([System.Drawing.Color]::White) }
        $wrap = New-Object System.Drawing.Imaging.ImageAttributes
        $wrap.SetWrapMode('TileFlipXY')
        $g.DrawImage($image, (New-Object System.Drawing.Rectangle 0, 0, $nw, $nh), 0, 0, $w, $h, 'Pixel', $wrap)
    }
    finally { $g.Dispose() }

    if ($format -eq 'JPEG') {
        $codec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' }
        $params = New-Object System.Drawing.Imaging.EncoderParameters 1
        $params.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter ([System.Drawing.Imaging.Encoder]::Quality), 90L
        $bitmap.Save($target, $codec, $params)
    }
    else {
        $bitmap.Save($target, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    $bitmap.Dispose()
}
finally { $image.Dispose() }

$kb = [Math]::Max(1, [Math]::Round((Get-Item -LiteralPath $target).Length / 1KB))
"Saved next to the original. $nw $([char]0xD7) $nh, $kb KB."
$target
