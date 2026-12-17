---
name: Colour codes
about: One colour in every format, hex, RGB and HSL.
when: Converting a colour between hex, rgb() and hsl().
actions:
  - id: convert
    label: Convert
    live: true
    fields:
      - id: colour
        label: Colour
        type: colour
        default: "#3b4fd8"
        help: Hex such as #3b4fd8, rgb(59, 79, 216) or hsl(232, 67%, 54%).
    run: [convert.ps1]
    result: text
---
Give it a colour in any of the three formats and it prints all three, one per line:
`Hex #3b4fd8`, `RGB rgb(59, 79, 216)`, `HSL hsl(232, 67%, 54%)`. Short hex (#38f) and
alpha (#3b4fd880, rgba, hsla) work too; alpha is kept as a fourth line.
