# gpui-component 0.5.1, with Inline's fixes

This is the crate as published on crates.io (Apache-2.0), used through `[patch.crates-io]` in the root
`Cargo.toml`. Every change is marked `INLINE:` in the source:

- `src/input/state.rs`, `src/input/movement.rs`: the cursor never lands inside a character. A click is worked out
  from the last drawn frame, so a click straight after typing an emoji could, and that stopped the app.
- `src/input/state.rs`: the selection while composing (IME) counts from the composed text.
- `src/highlighter/highlighter.rs`: an injected node (a paragraph's bold and links) is parsed once for each text,
  not once for each line on screen, and not at all over 128 KB.
- `src/input/state.rs`, `src/input/element.rs`: parts of the text can be written in another font (`set_swaps`), which is
  how a note's Markdown marks are hidden without leaving the text.
- `src/input/state.rs`: Ctrl+Shift+Z does it again on Windows too, as Ctrl+Y does.
- `src/input/state.rs`: pasting what has no text, such as a picture, goes on to the page the field is on.
- `src/input/element.rs`: what was found stays marked while another window has the keys, the one it is at more strongly.
- `src/input/search.rs`: `find`, `find_step` and `find_end`, so the app's own Ctrl+F bar can search a text; a text that
  isn't `searchable` lets Ctrl+F through to the app.
- `src/history.rs`: something new forgets what was undone, and is a step of its own. Before, redo put an old change into
  text that no longer fitted it.

Moving to a newer gpui-component: take the new crate, check whether these are fixed there, and carry over what isn't.
