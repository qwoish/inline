# Inline runs this with no window, in this folder. Each field arrives as an environment
# variable: INLINE_FIELD_TEXT and INLINE_FIELD_CASE here. Print the result. On failure,
# write a plain sentence to stderr and exit with a non-zero code.
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'

$text = $env:INLINE_FIELD_TEXT
switch ($env:INLINE_FIELD_CASE) {
    'UPPER' { $text.ToUpperInvariant() }
    'lower' { $text.ToLowerInvariant() }
    'Title' { (Get-Culture).TextInfo.ToTitleCase($text.ToLowerInvariant()) }
    default {
        [Console]::Error.WriteLine("Pick UPPER, lower or Title.")
        exit 1
    }
}
