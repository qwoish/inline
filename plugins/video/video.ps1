# Video: runs ffmpeg for the action named in the first argument (make or audio) and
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

function Number($text, $label, $min, $max) {
    $n = 0.0
    if (-not [double]::TryParse("$text", [Globalization.NumberStyles]::Float, $inv, [ref]$n) -or $n -lt $min -or $n -gt $max) {
        Fail "$label is a number from $min to $max."
    }
    $n.ToString($inv)
}

$common = @('-hide_banner', '-loglevel', 'error', '-nostdin', '-n')
switch ($what) {
    'make' {
        $from = Number $env:INLINE_FIELD_TRIM_FROM 'The start' 0 360000
        $length = Number $env:INLINE_FIELD_TRIM_LENGTH 'The length' 0.1 3600
        if ($env:INLINE_FIELD_KIND -eq 'MP4') {
            $target = FreeName "$name-part" '.mp4'
            & $ffmpeg.Source @common -ss $from -t $length -i $video -vf "scale='min(1280,iw)':-2" -c:v libx264 -preset veryfast -crf 23 -pix_fmt yuv420p -c:a aac -b:a 128k -movflags +faststart $target
        }
        else {
            if ([double]$length -gt 60) { Fail 'A GIF is at most 60 seconds. Pick a shorter part, or make an MP4.' }
            $target = FreeName "$name-gif" '.gif'
            $filter = "fps=15,scale=480:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4"
            & $ffmpeg.Source @common -ss $from -t $length -i $video -filter_complex $filter -an $target
        }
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
