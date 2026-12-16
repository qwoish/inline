# Colour codes: reads INLINE_FIELD_COLOUR and prints it as hex, RGB and HSL.
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'
$inv = [Globalization.CultureInfo]::InvariantCulture

function Fail($message) {
    [Console]::Error.WriteLine($message)
    exit 1
}

function Num($text) {
    $n = 0.0
    if (-not [double]::TryParse($text.Trim(), [Globalization.NumberStyles]::Float, $inv, [ref]$n)) {
        Fail "`"$text`" isn't a number."
    }
    $n
}

function Part($text, $max) {
    $t = $text.Trim()
    if ($t.EndsWith('%')) { return (Num $t.TrimEnd('%')) / 100 * $max }
    Num $t
}

function HslToRgb($h, $s, $l) {
    $h = (($h % 360) + 360) % 360 / 360
    if ($s -eq 0) { return @($l, $l, $l) }
    $q = if ($l -lt 0.5) { $l * (1 + $s) } else { $l + $s - $l * $s }
    $p = 2 * $l - $q
    $f = {
        param($t)
        if ($t -lt 0) { $t += 1 }
        if ($t -gt 1) { $t -= 1 }
        if ($t -lt 1 / 6) { return $p + ($q - $p) * 6 * $t }
        if ($t -lt 1 / 2) { return $q }
        if ($t -lt 2 / 3) { return $p + ($q - $p) * (2 / 3 - $t) * 6 }
        $p
    }
    @((& $f ($h + 1 / 3)), (& $f $h), (& $f ($h - 1 / 3)))
}

$raw = "$env:INLINE_FIELD_COLOUR".Trim().ToLowerInvariant()
$alpha = $null
if ($raw -match '^#?([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$') {
    $hex = $Matches[1]
    if ($hex.Length -le 4) { $hex = -join ($hex.ToCharArray() | ForEach-Object { "$_$_" }) }
    $rgb = @(0, 2, 4) | ForEach-Object { [Convert]::ToInt32($hex.Substring($_, 2), 16) }
    if ($hex.Length -eq 8) { $alpha = [Convert]::ToInt32($hex.Substring(6, 2), 16) / 255 }
}
elseif ($raw -match '^rgba?\((.*)\)$') {
    $parts = $Matches[1] -split '[,/\s]+' | Where-Object { $_ }
    if ($parts.Count -lt 3) { Fail 'rgb() needs three numbers, such as rgb(59, 79, 216).' }
    $rgb = @(0, 1, 2) | ForEach-Object { [Math]::Round((Part $parts[$_] 255)) }
    if ($parts.Count -ge 4) { $alpha = Part $parts[3] 1 }
}
elseif ($raw -match '^hsla?\((.*)\)$') {
    $parts = $Matches[1] -split '[,/\s]+' | Where-Object { $_ }
    if ($parts.Count -lt 3) { Fail 'hsl() needs three values, such as hsl(232, 67%, 54%).' }
    $h = Num ($parts[0] -replace 'deg$', '')
    $s = (Num $parts[1].TrimEnd('%')) / 100
    $l = (Num $parts[2].TrimEnd('%')) / 100
    $rgb = HslToRgb $h $s $l | ForEach-Object { [Math]::Round($_ * 255) }
    if ($parts.Count -ge 4) { $alpha = Part $parts[3] 1 }
}
else {
    Fail "That isn't a colour I can read. Try #3b4fd8, rgb(59, 79, 216) or hsl(232, 67%, 54%)."
}

$rgb = $rgb | ForEach-Object { [int][Math]::Max(0, [Math]::Min(255, $_)) }
if ($null -ne $alpha) { $alpha = [Math]::Max(0.0, [Math]::Min(1.0, [double]$alpha)) }

$r, $g, $b = $rgb | ForEach-Object { $_ / 255 }
$max = [Math]::Max($r, [Math]::Max($g, $b))
$min = [Math]::Min($r, [Math]::Min($g, $b))
$l = ($max + $min) / 2
$h = 0; $s = 0
if ($max -ne $min) {
    $d = $max - $min
    $s = if ($l -gt 0.5) { $d / (2 - $max - $min) } else { $d / ($max + $min) }
    if ($max -eq $r) { $h = ($g - $b) / $d + $(if ($g -lt $b) { 6 } else { 0 }) }
    elseif ($max -eq $g) { $h = ($b - $r) / $d + 2 }
    else { $h = ($r - $g) / $d + 4 }
    $h *= 60
}

$hexOut = '#' + (-join ($rgb | ForEach-Object { $_.ToString('x2') }))
"Hex $hexOut"
"RGB rgb($($rgb -join ', '))"
'HSL hsl({0}, {1}%, {2}%)' -f [Math]::Round($h), [Math]::Round($s * 100), [Math]::Round($l * 100)
if ($null -ne $alpha) { 'Alpha ' + [Math]::Round($alpha, 2).ToString($inv) }
