# Video: runs ffmpeg for the action named in the first argument (gif, mp4 or audio) and
# saves the result next to the video. Prints a sentence, then the new file's path.
param([string]$what)
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'
$inv = [Globalization.CultureInfo]::InvariantCulture

function Fail($message) {
    [Console]::Error.WriteLine($message)
    exit 1
}

$ffmpeg = Get-Command ffmpeg -ErrorAction SilentlyContinue
if (-not $ffmpeg) { Fail "This needs ffmpeg, which isn't on this PC. Install it with: winget install Gyan.FFmpeg" }

$video = $env:INLINE_FIELD_VIDEO
$folder = [IO.Path]::GetDirectoryName($video)
$name = [IO.Path]::GetFileNameWithoutExtension($video)

function FreeName($base, $ext) {
    $target = Join-Path $folder ($base + $ext)
    $n = 2
    while (Test-Path -LiteralPath $target) {
        $target = Join-Path $folder ("$base ($n)" + $ext)
        $n++
    }
    $target
}

function Seconds($text, $label) {
    $t = "$text".Trim()
    if ($t -notmatch '^\d+(:\d{1,2}){0,2}(\.\d+)?$') { Fail "$label is seconds, or m:ss such as 1:05." }
    $t
}

function Number($text, $label, $min, $max) {
    $n = 0.0
    if (-not [double]::TryParse("$text", [Globalization.NumberStyles]::Float, $inv, [ref]$n) -or $n -lt $min -or $n -gt $max) {
        Fail "$label is a number from $min to $max."
    }
    $n.ToString($inv)
}

$common = @('-hide_banner', '-loglevel', 'error', '-nostdin', '-n')
switch ($what) {
    'gif' {
        $from = Seconds $env:INLINE_FIELD_FROM 'From'
        $length = Number $env:INLINE_FIELD_LENGTH 'Length' 0.1 60
        $width = [int](Number $env:INLINE_FIELD_WIDTH 'Width' 16 1920)
        $target = FreeName "$name-gif" '.gif'
        $filter = "fps=15,scale=${width}:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4"
        & $ffmpeg.Source @common -ss $from -t $length -i $video -filter_complex $filter -an $target
    }
    'mp4' {
        $from = Seconds $env:INLINE_FIELD_FROM 'From'
        $length = Number $env:INLINE_FIELD_LENGTH 'Length' 0.1 3600
        $width = [int](Number $env:INLINE_FIELD_WIDTH 'Largest width' 16 7680)
        $target = FreeName "$name-part" '.mp4'
        & $ffmpeg.Source @common -ss $from -t $length -i $video -vf "scale='min($width,iw)':-2" -c:v libx264 -preset veryfast -crf 23 -pix_fmt yuv420p -c:a aac -b:a 128k -movflags +faststart $target
    }
    'audio' {
        $target = FreeName $name '.mp3'
        & $ffmpeg.Source @common -i $video -vn -c:a libmp3lame -q:a 2 $target
    }
    default { Fail "Unknown action $what." }
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
if (-not (Test-Path -LiteralPath $target)) { Fail 'ffmpeg finished but made nothing. Does the video have that part, or any sound?' }

$size = (Get-Item -LiteralPath $target).Length
$shown = if ($size -ge 1MB) { '{0:0.0} MB' -f ($size / 1MB) } else { '{0} KB' -f [Math]::Max(1, [Math]::Round($size / 1KB)) }
"Saved next to the video. $shown."
$target
