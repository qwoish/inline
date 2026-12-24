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
| `example` | no | What goes in, a `\|`, then what comes out, such as `5 ft \| 152.4 cm`. It's the face of the tool's tile, so you know the tool without reading its name. Without one, Inline draws the tile from the fields: a colour, a picture at two sizes, a strip of film, or your `about` sentence. |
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
| `sentence` | no | How the choices read on the tool's screen: `Make a {kind} of {trim}`. Each `{field-id}` becomes that field's control. |
| `live` | no | `true` runs the action shortly after each change and shows no button. Only for quick programs that save nothing. |
| `preview` | no | A second `run` line whose first printed line shows large while the person chooses, such as `1920 × 1280`. It must be quick (15 seconds at most) and save nothing. Its program is checked and named to the person like `run`'s. |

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
| `of` | for `range` | The id of the `file` field in the same action that the range is part of. |

Types: `text` (one line), `long-text`, `number`, `choice`, `file`, `folder`, `toggle` (on or
off), `colour` and `range` (a part of a video or sound, in seconds).

Inline checks every value before your program runs, so your program doesn't need to:

- A `number` is any number, with decimals or a minus sign, within `min` and `max` if
  given. If it must be whole, check that yourself.
- A `choice` matches one of its options in any case (`png` for `PNG`) and arrives spelled as
  in `options`.
- A `file` or `folder` exists. It arrives as an absolute path; a relative one is taken from
  the folder `inl` runs in.
- A `toggle` arrives as `true` or `false`.
- A `colour` isn't empty, and arrives **as the person typed it**: hex, `rgb()`, `hsl()` or
  anything else. Read the formats you support and fail with one sentence on the rest.
- A `range` is a start and an end, with the end later: `4-10`, `4.5-10` or `0:04-0:10`. It
  arrives in plain seconds, `4-10`.

Every field arrives, with its default filled in. An optional field left empty arrives as
an empty value.

### How Inline draws it

You describe the fields and Inline draws the screen, so there's nothing to lay out. The thing
being worked on comes first and big: a picture or video from a `file` field, the colour itself
from a `colour` field, or a `long-text` box. Short `choice`s become buttons. A `range` `of` a
video becomes a strip of frames to drag on.

That works best when the choices are the ones people actually make. `options: [1×, 2×, 3×]`
beats a `number` field called "Width in pixels".

This action cuts a part out of a video, and reads "Make a GIF of 0:04 to 0:10" on screen:

```yaml
  - id: make
    label: Make it
    sentence: Make a {kind} of {trim}
    fields:
      - id: video
        label: Video
        type: file
      - id: trim
        label: Part
        type: range
        of: video
        default: 0-5
      - id: kind
        label: Make
        type: choice
        options: [GIF, MP4]
        default: GIF
    run: [video.ps1, make]
    preview: [video.ps1, length]
    result: file
    timeout: 900
```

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
  folder), `{data}`, `{cache}` and `{plugin}` (the plugin's folder). A `range` called `trim`
  also gives `{trim.from}`, `{trim.to}` and `{trim.length}`, in seconds:
  `[ffmpeg, -ss, "{trim.from}", -t, "{trim.length}", -i, "{video}", "{output}/part.mp4"]`.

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
  is only in the fields file. A `range` called `trim` also sets `INLINE_FIELD_TRIM_FROM`,
  `INLINE_FIELD_TRIM_TO` and `INLINE_FIELD_TRIM_LENGTH`.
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
inl plugin run video make video=clip.mp4 trim=4-10 --preview  # the `preview` line instead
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

Put real files in the folder: a shortcut or link to somewhere else can't be checked, so a
plugin with one can't be kept. Programs can't run from `data/` or `.git/` for the same reason.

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

A Tier 2 plugin is a Rust crate with its own page inside Inline: an image editor, a
recorder, a live view of another program. It's compiled into Inline, so it needs Rust's
`cargo` on the PC and Inline's source folder. `inl` finds the source by itself; if it
says it can't, set `INLINE_SOURCE` to the folder. Use Tier 1 for anything a form can do.

### Quick start (Tier 2)

```powershell
inl plugin new pixel-ruler --tier 2      # writes plugins/pixel-ruler/ in the vault
inl plugin build pixel-ruler --check     # compiles it into Inline and draws its page once
```

The starter runs as it is: a page with a counter, a button that saves to the plugin's data
folder on a background thread, and a "Make it crash" button that shows what a crash looks
like. Change `src/lib.rs`, then run the check again until it says `Checked`.

`--check` compiles Inline with the plugin, starts it and draws its page once with no window
on screen, then puts Inline's source back exactly as it was. The first check compiles all
of Inline and takes several minutes; later ones take two or three. Run it with a long
time limit. Errors come back as cargo prints them, with the file and line, or as the panic
message if the plugin crashed while starting or drawing.

For quick rounds while you write, run `cargo check` in the plugin's folder: it checks only
your crate, and its build goes to Inline's cache. It leaves a `Cargo.lock` in the folder,
which is fine. Finish with `--check`, which is the one that proves the plugin starts and
draws.

When it's done, `inl plugin build pixel-ruler` (no `--check`) writes it into Inline's
build list and builds a release. Run it in Inline's source folder. The person packs that with
`python scripts/build.py package` and opens the Inline-Setup it makes. Never install it yourself.

### The folder

```
plugins/pixel-ruler/
  plugin.md            # name, about and tier: 2
  Cargo.toml           # the crate: keep its name and the two dependencies
  src/lib.rs           # your code; it must have pub fn registration()
  .cargo/config.toml   # sends standalone builds to Inline's cache, not the vault
  data/                # your durable files, made when you first save
```

`plugin.md` needs `name`, `about` and `tier: 2`; Tier 2 plugins have no `actions`. The
crate must be called `inline-plugin-<id>`. It depends on `inline-ui` (Inline's theme,
components and the plugin trait, by path into Inline's source) and on `gpui = "=0.2.2"`,
the UI framework Inline is built on. Keep that exact version. Adding other crates makes
Inline bigger for everyone: ask the person first.

### The plugin

```rust
use gpui::{AnyElement, Context, IntoElement, ParentElement, SharedString, Styled, Window, div};
use inline_ui::plugin::{self, Plugin, PluginContext, PluginInfo, Registration};

pub fn registration() -> Registration {
    plugin::registration::<Ruler>()
}

pub struct Ruler { ctx: PluginContext }

impl Plugin for Ruler {
    fn info() -> PluginInfo {
        PluginInfo { id: "pixel-ruler", name: "Pixel ruler", about: "Measures things." }
    }
    fn new(ctx: PluginContext, _cx: &mut Context<Self>) -> Self { Ruler { ctx } }
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        /* build the page here */
    }
}
```

- `info().id` is the folder's name. `name` is the tab's label.
- `new` runs when Inline starts. Keep it quick and free of anything that can fail. To load
  files, call `plugin::background` from `new`: the work runs on another thread and its
  result reaches the plugin when it's ready.
- `page` draws the plugin's page, below Inline's top bar, every time it changes. Call
  `cx.notify()` after changing your state so Inline draws it again.
- `live` (optional) returns a small control for while something runs, such as
  "Recording 0:42 · Stop". Return `None` the rest of the time.
- Also optional: `wide()` gives the page the window's whole width instead of a column;
  `top` puts things on the line with its name (`beside`: which part is showing, `end`: what
  you can do); `over` puts something over the whole window, such as a box to fill in, and Esc
  calls `close_over`; `dropped` gets files dropped on the page, and says whether it took them;
  `unsaved` says in a sentence what quitting now would lose, and Inline asks first.
- `ctx.data` is `<vault>/plugins/<id>/data/` for durable files (it may not exist yet:
  create it before the first write, and write to a temporary file then rename it, so a
  crash never leaves half a file); `ctx.cache` is
  `%LOCALAPPDATA%\Inline\plugins\<id>\` for anything that can be rebuilt; `ctx.vault` is
  the vault folder. Never write anywhere else unless the person picked the place.

### Crashes

Inline is always running, so a plugin must never take it down. Inline contains a panic in
your plugin when it happens in code Inline calls through `inline_ui::plugin`:

| Where | Use |
|---|---|
| Drawing | `page` and `live`: contained already. |
| Clicks and other events | `plugin::listener(cx, \|this: &mut Self, event, window, cx\| { ... })`, never GPUI's own `cx.listener`. |
| Slow work: files, decoding, programs | `plugin::background(cx, move \|\| work(), \|this: &mut Self, result, cx\| { ... })`. The first closure runs on another thread; the second gets its result on the plugin. |

After a panic the plugin's page becomes one sentence, the person sees "… stopped working,
so Inline turned it off", and it stays off until they turn it back on. If a plugin takes Inline down while starting, Inline turns it off at the next
launch. `Inline.exe --no-plugins` starts with every Tier 2 plugin off.

Never block the page: no `sleep`, no waiting for a program or a download inside `page` or
a listener. Inline must stay light while it sits in the tray, so do no work while nothing
is on screen, and no timers that run forever.

### Drawing in Inline's style

Draw with Inline's theme and components, so the page looks like the rest of Inline in Day
and Night. Never write a colour, a font or a pixel size by hand.

```rust
use inline_ui::components::{Button, ButtonKind, PageHeader, Sheet, SheetGroup};
use inline_ui::theme::{self, TextStyled};

let pal = theme::palette(cx);                 // the colours Inline is drawn in now
div().flex().flex_col().gap(theme::block_gap())
    .child(PageHeader::new(pal, "Pixel ruler").when("Measures things."))
    .child(Sheet::new(pal).group(SheetGroup::new("Size", vec![/* rows */])))
```

- Colours: `pal.text`, `pal.muted`, `pal.accent`, `pal.surface`, `pal.line`, `pal.danger`.
- Text: `.text_token(theme::BODY)`; also `SMALL`, `LARGE`, `CODE` and their `_MEDIUM` and
  `_STRONG` weights.
- Space: `theme::s4()` up to `theme::s64()`, `theme::block_gap()`; corners `theme::r_ctl()`,
  `theme::r_card()`.
- Components, all from `inline_ui::components`:

| Component | Make it | Events |
|---|---|---|
| Page title | `PageHeader::new(pal, "Title").when("One sentence.")`, `.trailing(element)` for one control on the right | |
| Grouped rows | `Sheet::new(pal).group(SheetGroup::new("Heading", vec![row.into_any_element()]))` | |
| A section with a heading | `ProfileSection::new(pal, "Heading", rows)` | |
| Button | `Button::new("id", "Label", pal)`, `.kind(ButtonKind::Main)` for the page's one main button, `ButtonKind::Quiet` for small actions | `.on_click(plugin::listener(cx, \|this: &mut Self, _, _, cx\| { ... }))` |
| Link | `Link::new("id", "Label", LinkTone::Muted, pal)` (`Accent` only for the one thing waiting for the person) | `.on_click(...)` like a button |
| Choice of a few | `Segmented::new("id", vec![SharedString::from("Water"), "Walks".into()], selected, pal)` | `.on_select(plugin::listener(cx, \|this: &mut Self, i: &usize, _, cx\| { ... }))` |
| Nothing here yet | `empty_state("A plain sentence.", pal)` | |
| Text field | Make the state once, in `page` (it needs the window): `cx.new(\|cx\| InputState::new(window, cx).placeholder("…"))`, from `inline_ui::gpui_component::input::InputState`; draw it with `plain_input(&state, theme::BODY)`; read it with `state.read(cx).value()` | |

  Every event handler goes through `plugin::listener`.
- Times: there's no local-date helper; work in UTC (`std::time::SystemTime`) unless the
  person needs local days, and say which in the page.
- One column, plain sentences, no counters or status bars. Say what happened in words:
  "Saved to …", not codes.

### Notes and saved things

To save into the person's notes or saved things, add Inline's core to `Cargo.toml` the same
way as `inline-ui` (`inline-core = { path = "<source>/crates/inline-core" }`), open it with
`inline_core::Vault::open(&self.ctx.vault)` inside `plugin::background`, and write only
through it. It keeps history and refuses secrets, so never write vault files directly.

### Taking it out

`inl plugin build --remove pixel-ruler` builds Inline without it. `inl plugin build` alone
rebuilds with the plugins already in. Both leave the plugin's folder in the vault.

### When the build complains

| It says | Do this |
|---|---|
| can't find Inline's source | Set `INLINE_SOURCE` to the folder with Inline's `Cargo.toml`. |
| cargo isn't on this PC | Install Rust from https://rustup.rs. |
| crate must be called inline-plugin-x | Fix `name` in `Cargo.toml`. |
| needs pub fn registration() | Add it to `src/lib.rs`, as in the starter. |
| is a Tier 1 plugin: it needs no build | Add `tier: 2` to `plugin.md`, or keep it as Tier 1. |
| a `file.rs:line:col: error[…]` line | A compile error in your crate: fix that line. |
| failed while starting / stopped working (…) | Your plugin panicked in `new` or while drawing: the words in brackets say why. |
