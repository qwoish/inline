# Units: reads INLINE_FIELD_WHAT, such as "5 ft in cm", and prints the answer.
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'
$inv = [Globalization.CultureInfo]::InvariantCulture

function Fail($message) {
    [Console]::Error.WriteLine($message)
    exit 1
}

# Each unit: its kind and how many base units one of it is (metres, kilograms, bytes, seconds).
$units = @{}
function Add($kind, $factor, [string[]]$names) {
    foreach ($n in $names) { $units[$n] = @{ Kind = $kind; Factor = [double]$factor; Name = $names[0] } }
}
Add length 0.001 mm, millimetre, millimetres, millimeter, millimeters
Add length 0.01 cm, centimetre, centimetres, centimeter, centimeters
Add length 1 m, metre, metres, meter, meters
Add length 1000 km, kilometre, kilometres, kilometer, kilometers
Add length 0.0254 in, inch, inches, '"'
Add length 0.3048 ft, foot, feet, "'"
Add length 0.9144 yd, yard, yards
Add length 1609.344 mi, mile, miles
Add length 1852 nmi, 'nautical mile', 'nautical miles'
Add weight 0.000001 mg, milligram, milligrams
Add weight 0.001 g, gram, grams
Add weight 1 kg, kilogram, kilograms, kilo, kilos
Add weight 1000 t, tonne, tonnes
Add weight 0.028349523125 oz, ounce, ounces
Add weight 0.45359237 lb, lbs, pound, pounds
Add weight 6.35029318 st, stone, stones
Add data 0.125 bit, bits
Add data 1 B, byte, bytes
Add data 1e3 kB, KB, kilobyte, kilobytes
Add data 1e6 MB, megabyte, megabytes
Add data 1e9 GB, gigabyte, gigabytes
Add data 1e12 TB, terabyte, terabytes
Add data 1024 KiB, kibibyte, kibibytes
Add data 1048576 MiB, mebibyte, mebibytes
Add data 1073741824 GiB, gibibyte, gibibytes
Add data 1099511627776 TiB, tebibyte, tebibytes
Add time 0.001 ms, millisecond, milliseconds
Add time 1 s, sec, secs, second, seconds
Add time 60 min, mins, minute, minutes
Add time 3600 h, hr, hrs, hour, hours
Add time 86400 day, days, d
Add time 604800 week, weeks, wk
Add time 31536000 year, years, yr
$deg = [char]0xB0
foreach ($t in @(@('C', 'c', "${deg}c", "${deg}C", 'celsius'), @('F', 'f', "${deg}f", "${deg}F", 'fahrenheit'), @('K', 'k', 'kelvin'))) {
    foreach ($n in $t) { $units[$n] = @{ Kind = 'temperature'; Factor = 0; Name = $t[0] } }
}

function Find($name) {
    $n = $name.Trim()
    # Data units keep their case (b, B, MB); everything else is found in any case.
    foreach ($key in @($n, $n.ToLowerInvariant())) {
        if ($units.ContainsKey($key)) {
            $u = $units[$key]
            if ($u.Kind -ne 'data' -or $key -ceq $n) { return $u }
        }
    }
    foreach ($key in $units.Keys) {
        if ($key -ieq $n -and $units[$key].Kind -ne 'data') { return $units[$key] }
    }
    if ($n -ieq 'b') { return $units['bit'] }
    if ($n -imatch '^(k|m|g|t)(i?)b$') { return $units[$n.Substring(0, $n.Length - 1).ToUpperInvariant().Replace('I', 'i') + 'B'] }
    $null
}

$what = "$env:INLINE_FIELD_WHAT".Trim()
if ($what -notmatch '^(-?[0-9][0-9.,_ ]*)\s*(.+?)\s+(?:in|to|into|as|->|\u2192)\s+(.+)$') {
    Fail 'Write it as a number, its unit, then the unit you want, such as 5 ft in cm.'
}
$numberText = $Matches[1] -replace '[,_ ]', ''
$value = 0.0
if (-not [double]::TryParse($numberText, [Globalization.NumberStyles]::Float, $inv, [ref]$value)) {
    Fail "`"$($Matches[1])`" isn't a number."
}
$from = Find $Matches[2]
$to = Find $Matches[3]
if ($null -eq $from) { Fail "I don't know the unit `"$($Matches[2])`"." }
if ($null -eq $to) { Fail "I don't know the unit `"$($Matches[3])`"." }
if ($from.Kind -ne $to.Kind) { Fail "$($from.Name) is $($from.Kind) and $($to.Name) is $($to.Kind), so one can't become the other." }

if ($from.Kind -eq 'temperature') {
    $c = switch ($from.Name) { 'C' { $value } 'F' { ($value - 32) * 5 / 9 } 'K' { $value - 273.15 } }
    $answer = switch ($to.Name) { 'C' { $c } 'F' { $c * 9 / 5 + 32 } 'K' { $c + 273.15 } }
}
else {
    $answer = $value * $from.Factor / $to.Factor
}

function Show($n) {
    if ($n -eq 0) { return '0' }
    $digits = [Math]::Max(0, 6 - [int][Math]::Floor([Math]::Log10([Math]::Abs($n))) - 1)
    $digits = [Math]::Min($digits, 12)
    [Math]::Round($n, $digits).ToString('#,0.############', $inv)
}
'{0} {1} = {2} {3}' -f (Show $value), $from.Name, (Show $answer), $to.Name
