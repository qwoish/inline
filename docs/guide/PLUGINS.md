# Building an Inline plugin

This guide is all you need to build a plugin for Inline. You don't need to read Inline's
code. Print it any time with `inl plugin guide`.

Inline is a desktop app on Windows that holds a person's guidance for their AI agents, plus
their notes and saved things. A plugin adds something to it: a small tool for the person,
a command for agents, or both.

## Pick a tier

- **Tier 1, a folder.** A `plugin.md` that declares actions, and a program or script that
  does the work. Inline draws each action as a form in its own style and offers it to
  agents as a command. Use Tier 1 unless the plugin needs to draw its own screen. Most
  plugins are Tier 1: converters, lookups, file tools, anything that takes some values and
  gives back text or a file.
- **Tier 2, a Rust crate** that draws its own screens inside Inline. It's built into the app
  with one command. Use it only for things a form can't do, such as an image editor or a
  recorder. See [Tier 2](#tier-2) at the end.

## Quick start (Tier 1)

```powershell
inl plugin new word-count            # writes plugins/word-count/ in the vault
inl plugin check word-count          # says what's wrong, in plain words
inl plugin run word-count change-case text="hello there"
```

The starter runs as it is. Its `run.ps1` comment names each variable it reads, and it reads
its short text from the environment. Then make it yours:

1. Edit `plugin.md`: its name, `about`, `when`, and the action's fields and `run`.
2. Edit or replace `run.ps1`: the program that does the work.
3. `inl plugin check <name>` until it says **ready**, then try every action with
   `inl plugin run`.
4. Hand it over (see [Handing it to the person](#handing-it-to-the-person)).

`inl` finds the vault from `INLINE_VAULT`, else `%USERPROFILE%\Inline`, and creates it if
it's missing. Pass `--vault <folder>` to work in another one, such as a test vault. If
`inl` isn't on PATH, run it by its full path.

## The folder

```
plugins/word-count/
  plugin.md      what it is and what it can do (required)
  run.ps1        the program; any name, any language
  data/          files your program keeps for itself (optional; Inline creates it)
```

The folder name is the plugin's id: lowercase letters, digits and dashes, such as
`colour-codes`. Keep the folder small (under 32 MB): big tools live elsewhere and are run
from PATH.

## plugin.md

YAML frontmatter between `---` lines, then plain text for agents.

```markdown
---
name: Word count
about: Counts the words, lines and characters in some text.
when: Counting the words in a piece of text.
actions:
  - id: count
    label: Count
    fields:
      - id: text
        label: Text
        type: long-text
    run: [count.ps1]
    result: text
---
Prints three lines: words, lines and characters. Words are separated by spaces and line
breaks.
```

Plugin keys:

| Key | Required | What it is |
|---|---|---|
| `name` | yes | What the person sees. |
| `about` | yes | One sentence on what it does. |
| `when` | for agents | One line telling agents when to use it. It's their only hint in their start-up guidance, so make it specific. |
| `needs` | no | Programs your scripts run that `run` doesn't show, such as `[ffmpeg]`. The person sees them before keeping the plugin, and the check warns when one isn't installed. |
| `tier` | no | `1` (the default) or `2`. |
| `actions` | yes | A list of actions, below. |

The text after the frontmatter is what agents read before using the plugin (`load_plugin`).
A few lines: when it helps, what the results look like, anything surprising. Don't list the
fields there: `load_plugin` and `inl plugin show` list them for you.

### Actions

| Key | Required | What it is |
|---|---|---|
| `id` | yes | Lowercase letters, digits, `-` and `_`, starting with a letter. |
| `label` | no | The button and the form's title. Default: from the id. |
| `about` | no | One sentence for this action. Default: the plugin's `about`. |
| `for` | no | `[you, agents]` (the default), `[you]` or `[agents]`. `you` means the person, in Inline. |
| `fields` | no | The values it takes, below. |
| `run` | yes | The program and its arguments, as a list. |
| `result` | no | `text` (the default), `image`, `file` or `saved`. |
| `timeout` | no | Seconds before Inline stops it: 1 to 3600, default 60. |

### Fields

| Key | Required | What it is |
|---|---|---|
| `id` | yes | Lowercase letters, digits, `-` and `_`, starting with a letter. Not `output`, `data`, `cache` or `plugin`. |
| `label` | no | What the form shows above it. Default: the id. |
| `type` | no | One of the types below. Default: `text`. |
| `help` | no | One line under the field: an example or the unit. |
| `default` | no | Its value when none is given. |
| `optional` | no | `true` lets it be empty. Fields are required otherwise, unless they have a default. |
| `options` | for `choice` | The choices, such as `[PNG, JPEG]`. |
| `min`, `max` | no | For a `number`: the lowest and highest it may be. |

Types: `text` (one line), `long-text`, `number`, `choice`, `file`, `folder` and `toggle`
(on or off).

Inline checks every value before your program runs, so your program doesn't need to:

- A `number` is any number, with decimals or a minus sign, within `min` and `max` if
  given. If it must be whole, check that yourself.
- A `choice` matches one of its options in any case (`png` for `PNG`) and arrives spelled as
  in `options`.
- A `file` or `folder` exists. It arrives as an absolute path; a relative one is taken from
  the folder `inl` runs in.
- A `toggle` arrives as `true` or `false`.

Every field arrives, with its default filled in. An optional field left empty arrives as
an empty value.

### run

`run` is the program and its arguments as a list. Inline starts it directly, never through
a shell, so a value can't turn into extra arguments or commands.

- **A script in the folder** needs no interpreter: `run: [count.ps1]`. Inline knows `.ps1`
  (Windows PowerShell 5.1, always installed), `.py` (`python`) and `.js` (`node`).
- **A program in the folder:** `run: [tool.exe, --fast]`.
- **A program on PATH:** `run: [ffmpeg, -i, "{video}", "{output}/out.gif"]`.
- **Placeholders:** `{field-id}` is replaced by that field's value, also inside a longer
  argument (`"scale={width}:-1"`). An argument that is only an empty optional field is left
  out. `{{` and `}}` are literal braces. Inline also fills `{output}` (this run's output
  folder), `{data}`, `{cache}` and `{plugin}` (the plugin's folder).

Prefer reading values from environment variables (below) in scripts: PowerShell treats an
argument starting with `-` as a parameter name.

**Several actions, one script:** pass the action's name as an argument, `run: [tool.ps1,
resize]` and `run: [tool.ps1, rotate]`, and read it with `param([string]$what)`.

**An action with no fields** just leaves `fields` out:

```yaml
  - id: now
    label: Current time
    run: [time.ps1, now]
```

## What your program gets

- **Working folder:** the plugin's folder.
- **No window.** It runs hidden, with nothing on stdin. Don't ask for input.
- **Field values** as environment variables: `INLINE_FIELD_` plus the field id in capitals,
  `-` as `_`. Field `long-side` is `INLINE_FIELD_LONG_SIDE`. A value over 30,000 characters
  is only in the fields file.
- **`INLINE_FIELDS`:** the path of a JSON file with every field value, by id, as strings.
  Read it for a `long-text` that may be very long; the environment is fine for the rest.
- **`INLINE_OUTPUT_DIR`:** an empty folder for this run's result file.
- **`INLINE_PLUGIN_DIR`**, **`INLINE_PLUGIN_DATA`** (`data/`, kept), **`INLINE_PLUGIN_CACHE`**
  (safe to delete any time), **`INLINE_VAULT`**, and **`INLINE_CALLER`**: `you` when the
  person runs it in Inline, else the agent's name.

Everything your program starts is stopped when it ends, or when the time limit runs out.

### What it gives back

- **Success:** exit code 0.
  - `text`: everything printed is the result.
  - `image` or `file`: either write it into `INLINE_OUTPUT_DIR` as the only file there,
    or print its full path as the **last line** (needed when it's saved elsewhere, or when
    you left several files in `INLINE_OUTPUT_DIR`). Anything printed before the path is
    shown with it: one sentence, such as "Saved next to the original." An `image` must be
    PNG, JPEG, GIF or WebP.
  - `saved`: your program saved something itself. Print one sentence saying where; a path
    on the last line is shown as a file.
- **Failure:** a non-zero exit code and **one plain sentence on stderr** saying what went
  wrong and what to do: "That isn't a colour I can read. Try #3b4fd8." Inline shows it as it
  is, so no stack traces. Only stderr is shown (stdout if stderr is empty), so put anything
  useful into that sentence: "Doesn't match. The file's SHA-256 is a94…47."

### Windows PowerShell notes

Scripts run in Windows PowerShell 5.1, which has two traps:

- **Output encoding.** Start every script with
  `[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)`, or accented
  letters come out wrong.
- **Script encoding.** 5.1 reads a `.ps1` without a byte order mark in the old Windows code
  page. Keep scripts to plain ASCII (write `[char]0xD7` for ×), or save them as UTF-8 with
  BOM. `inl plugin check` refuses a non-ASCII script without one.

Also: `$ErrorActionPreference = 'Stop'` makes any error end the script with a non-zero
code; `[Math]::Min(1, $x)` picks the integer version, so write `[Math]::Min(1.0, $x)`.

## Where data goes

- **The result** of one run: `INLINE_OUTPUT_DIR`. Run folders are removed after a day.
- **Next to the person's file** when the result belongs with it (a resized photo next to
  the photo). Never overwrite: add ` (2)` to the name.
- **Durable plugin data:** `INLINE_PLUGIN_DATA` (`data/` in the plugin's folder).
- **Caches:** `INLINE_PLUGIN_CACHE`.
- **Big media:** a folder the person picks, through a `folder` field.

## Testing it off-screen

Everything can be tested from a terminal, with nothing on screen:

```powershell
inl plugin check word-count
inl plugin run word-count count text="one two three"
inl --json plugin run word-count count text="one two"     # the result as JSON
```

`inl plugin run` runs a plugin before it's kept, so you can develop it freely; with
`--json` the answer adds a `note` saying it isn't kept yet. Try every action, a wrong value
for each field, and a missing tool if it `needs` one. To keep tests
away from the person's own vault, set `INLINE_VAULT` (and `INLINE_CACHE`) to a scratch
folder, or pass `--vault`.

## Handing it to the person

A new plugin waits in Inline's inbox. The row names every program it runs, and the person
keeps or discards it. Nothing runs for agents or appears in Inline until they keep it.

- **Built in the vault** with `inl plugin new`: it's already waiting.
- **Built elsewhere:** `inl plugin add <folder>` copies it into the vault, where it waits.
  `inl plugin add <folder> --replace` updates it later.
- Tell the person what it does and that it's waiting in the inbox. If it's an idea you
  want an answer on first, write it up in a file and send it with
  `inl review submit --kind plugin --title "<name>" --file <file>`.

Keeping is the person's call: `inl plugin keep` only works in their own terminal, so don't
try to run it yourself. If any file of a kept plugin changes (other than in `data/`), it
goes back to waiting until they keep it again.

## How agents use a live plugin

- Their start-up guidance lists it under **Plugins**, with its `when` line.
- MCP: `load_plugin` (name) gives its usage; `run_plugin` (plugin, action, fields as an
  object) runs it. A picture result comes back as an image.
- CLI: `inl plugin show <name>` and `inl plugin run <name> <action> field=value ...`.

Only actions `for: [agents]` (the default includes agents) can be run by agents.

## Rules

- **No AI models.** A plugin never calls an AI model or service. Inline doesn't, and a
  plugin runs as part of it.
- **Nothing leaves the PC** unless that is the plugin's whole point, and its `about` says so.
- **No secrets** in the plugin's files. Inline refuses to write files that look like keys
  or passwords.
- **Plain words** in every message the person sees.

## Worked examples

### A text result

Colour codes (`plugins/colour-codes` in Inline's repository) prints one colour in every
format. The same shape works for any converter.

```markdown
---
name: Colour codes
about: One colour in every format, hex, RGB and HSL.
when: Converting a colour between hex, rgb() and hsl().
actions:
  - id: convert
    label: Convert
    fields:
      - id: colour
        label: Colour
        help: Hex such as #3b4fd8, rgb(59, 79, 216) or hsl(232, 67%, 54%).
    run: [convert.ps1]
    result: text
---
```

```powershell
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'Stop'
$raw = "$env:INLINE_FIELD_COLOUR".Trim()
if ($raw -notmatch '^#?([0-9a-fA-F]{6})$') {
    [Console]::Error.WriteLine("That isn't a colour I can read. Try #3b4fd8.")
    exit 1
}
$hex = $Matches[1]
$r, $g, $b = 0, 2, 4 | ForEach-Object { [Convert]::ToInt32($hex.Substring($_, 2), 16) }
"Hex #$($hex.ToLowerInvariant())"
"RGB rgb($r, $g, $b)"
```

### A file next to the person's file

Image size (`plugins/image-size`) saves a smaller copy next to the original and prints a
sentence, then the new path on the last line:

```markdown
actions:
  - id: resize
    label: Convert
    fields:
      - id: picture
        label: Picture
        type: file
      - id: side
        label: Longest side
        type: number
        default: 1280
    run: [resize.ps1]
    result: image
```

```powershell
# ...resize into $target, never over an existing file...
"Saved next to the original. 1280 $([char]0xD7) 720, 42 KB."
$target
```

### A program on PATH, with long-running work

Video (`plugins/video`) declares `needs: [ffmpeg]`, passes the action as an argument
(`run: [video.ps1, gif]`), raises `timeout` to 600 seconds, and fails with an install hint
when ffmpeg is missing:

```powershell
param([string]$what)
$ffmpeg = Get-Command ffmpeg -ErrorAction SilentlyContinue
if (-not $ffmpeg) {
    [Console]::Error.WriteLine("This needs ffmpeg, which isn't on this PC. Install it with: winget install Gyan.FFmpeg")
    exit 1
}
& $ffmpeg.Source -hide_banner -loglevel error -nostdin -n -i $env:INLINE_FIELD_VIDEO ... $target
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
```

ffmpeg's own error lines reach Inline through stderr; `-loglevel error` keeps them short.

### Python

```markdown
    run: [count.py]
```

```python
import json, os, sys
fields = json.load(open(os.environ["INLINE_FIELDS"], encoding="utf-8"))
text = fields["text"]
if not text.strip():
    print("Give it some text to count.", file=sys.stderr)
    sys.exit(1)
print(f"{len(text.split())} words")
```

Inline sets `PYTHONUTF8=1`, so printing any text works.

## When the check complains

| It says | Do this |
|---|---|
| needs a name / `about` / `actions` | Add the key to the frontmatter. |
| runs x.ps1, which isn't in the plugin's folder | Fix the name in `run`, or add the file. |
| run uses {x}, but there's no field called x | Add the field, or fix the placeholder. |
| has non-ASCII characters but no UTF-8 byte order mark | Keep the script ASCII, or save it as UTF-8 with BOM. |
| isn't on this PC's PATH | A warning: the plugin works once that program is installed. |
| Inline doesn't know "x", so it's ignored | A typo, usually: check the key against the tables above. |

## Tier 2

Tier 2 plugins are Rust crates with their own screens, built into Inline. Their starter
and this section are still being written; build a Tier 1 plugin for now.
