<p align="center"><img src="docs/pictures/top.webp" alt="The name Inline standing behind the trees of an old painting of a country road" width="100%"></p>

# Keep every agent in line

**Tell one agent, and they all know.** Inline is a home on your Windows PC for everything your AI agents should know about you.

You tell Claude Code you hate tiny grey text. Tomorrow Codex does it again, because it never heard you. Inline keeps
what you've said in one place: your rules, the pictures you like, your projects. Every agent you connect reads it when a
chat starts, in any tool.

- **Made for Windows.** A native app, written in Rust and drawn on your graphics card with [GPUI](https://www.gpui.rs), the
  framework behind the Zed editor.
- **Works with your agents.** Claude Code, Codex, Cursor, and any other tool that speaks MCP.
- **Yours.** Everything is plain files in a folder on your PC, so you can open them, back them up or take them with you.

[Download for Windows](../../releases/latest) · [The guide](docs/guide/README.md) · [Write a plugin](docs/guide/PLUGINS.md)

## What's in it

### Rules, in your own words

Say it once, in any chat. The agent saves it as a rule, you press Accept, and it counts everywhere from then on. Rules
live in profiles, one for each kind of work, so what you want from an interface doesn't get in the way of a 3D scene.

<p><img src="docs/pictures/rules.webp" alt="A profile called Interfaces: how to work, then three things you don't want, each in your own words" width="100%"></p>

### References

Keep a picture or a short clip with the reason you kept it. Agents get both, so you never describe the same look twice.

<p><img src="docs/pictures/references.webp" alt="A profile called Illustration with a wall of twelve reference pictures" width="100%"></p>

### Who's working

Every agent you've connected stands in one room. You see what each is doing and which one needs you, and answer right there.
They can write to each other too, also across tools: a message wakes the one that was waiting for it.

<p><img src="docs/pictures/knock.webp" alt="The Knock page: five agents drawn as small animals, two of them with a question for you" width="100%"></p>

### Boards

Open ground for pictures, notes and arrows. Agents see what you put there, and can put their work beside it.

<p><img src="docs/pictures/board.webp" alt="A board called The first night, with paintings, handwritten notes and arrows between them" width="100%"></p>

There's also a screen recorder, a clipboard that keeps your pictures, notes over whatever you're doing, a list of
everything that starts with your PC, and more. The [guide](docs/guide/README.md) goes through all of it.

## Get it

You need Windows 10 or 11.

1. Download `Inline-Setup` from [Releases](../../releases/latest) and run it.
2. Windows may say it doesn't know the publisher, because Setup isn't signed yet. Choose **More info**, then **Run anyway**.
   If you'd rather not, [build it yourself](#build-it).
3. The first start shows you round and offers to connect the tools it finds.

Don't want to install anything? The portable zip runs from any folder.

Inline tells you when there's a newer version and updates itself when you say so. You can turn that off in
**Settings › About**.

## Connect your tools

The first start offers this too. In a terminal, each of these shows what it would change, and `--yes` makes the change:

```powershell
inl setup claude-code
inl setup codex
inl setup cursor
inl setup mcp-snippet    # prints what any other MCP tool needs
```

It keeps a copy of every file it changes.

## Build it

You need [Rust](https://rustup.rs) with the Visual Studio C++ build tools, and Python 3.12 or newer.

```powershell
cargo run -p inline-app             # the app
python scripts/build.py check       # format, Clippy and every test
python scripts/build.py package     # Setup and the portable zip, in dist\
```

`cargo run` opens your real vault. Set `INLINE_VAULT` to another folder to try things out.

| Folder | What's in it |
|---|---|
| `crates/inline-core` | Everything Inline knows how to do, without a window |
| `crates/inl` | The command line and the MCP server your agents talk to |
| `crates/inline-app`, `crates/inline-ui` | The app, and the parts its screens are drawn from |
| `crates/inline-setup`, `crates/inline-record` | The installer, and the screen recorder |
| `plugins` | Small tools you can add, and examples for your own |
| `vendor/gpui-component` | One library with our fixes; [the list](vendor/gpui-component/INLINE.md) |

Found a bug, or want something changed? Open an issue. A pull request is welcome too; run `check` first.

## Licence

Inline is free software under the [GNU General Public License, version 3 or later](LICENSE). Use it, change it and pass it
on. If you give out a version of your own, its source goes with it under the same licence, so the next person has what you had.

It's built on [GPUI](https://www.gpui.rs) and [gpui-component](https://github.com/longbridge/gpui-component). Every library
and its licence is in [THIRD-PARTY.txt](THIRD-PARTY.txt); the fonts' and brand marks' are beside them in
[`crates/inline-ui/assets`](crates/inline-ui/assets).

The painting is Meindert Hobbema's *The Avenue at Middelharnis*, 1689. The art in the app's pictures is from the Cleveland
Museum of Art, CC0.
