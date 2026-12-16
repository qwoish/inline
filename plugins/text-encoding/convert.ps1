# Text encoding: reads the fields from the INLINE_FIELDS file, since text can be long.
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'

function Fail($message) {
    [Console]::Error.WriteLine($message)
    exit 1
}

$fields = [IO.File]::ReadAllText($env:INLINE_FIELDS, [Text.Encoding]::UTF8) | ConvertFrom-Json
$text = [string]$fields.text
$utf8 = [System.Text.UTF8Encoding]::new($false, $true)

function AsText([byte[]]$bytes) {
    try { $utf8.GetString($bytes) }
    catch { Fail "That decodes to $($bytes.Length) $(if ($bytes.Length -eq 1) { 'byte' } else { 'bytes' }) that aren't UTF-8 text." }
}

switch ($fields.how) {
    'To Base64' { [Convert]::ToBase64String($utf8.GetBytes($text)) }
    'From Base64' {
        $clean = ($text -replace '\s', '').Replace('-', '+').Replace('_', '/')
        while ($clean.Length % 4) { $clean += '=' }
        try { $bytes = [Convert]::FromBase64String($clean) }
        catch { Fail "That isn't Base64." }
        AsText $bytes
    }
    'URL-encode' {
        # EscapeDataString has a length limit on .NET Framework, so go in pieces.
        $out = [Text.StringBuilder]::new()
        for ($i = 0; $i -lt $text.Length; $i += 30000) {
            $end = [Math]::Min($text.Length, $i + 30000)
            if ($end -lt $text.Length -and [char]::IsHighSurrogate($text[$end - 1])) { $end-- }
            [void]$out.Append([Uri]::EscapeDataString($text.Substring($i, $end - $i)))
            $i = $end - 30000
        }
        $out.ToString()
    }
    'URL-decode' { [System.Net.WebUtility]::UrlDecode($text) }
    'To hex' { -join ($utf8.GetBytes($text) | ForEach-Object { $_.ToString('x2') }) }
    'From hex' {
        $clean = ($text -replace '0x|\\x|[\s,:-]', '')
        if ($clean.Length % 2 -or $clean -notmatch '^[0-9a-fA-F]*$') { Fail "That isn't hex: use pairs of 0-9 and a-f." }
        $bytes = [byte[]]::new($clean.Length / 2)
        for ($i = 0; $i -lt $bytes.Length; $i++) { $bytes[$i] = [Convert]::ToByte($clean.Substring($i * 2, 2), 16) }
        AsText $bytes
    }
    default { Fail 'Pick one of the ways in How.' }
}
