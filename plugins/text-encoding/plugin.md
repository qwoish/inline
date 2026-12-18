---
name: Text encoding
about: Base64, URL and hex, both ways.
when: Encoding or decoding text as Base64, URL encoding or hex.
example: Hello | SGVsbG8=
actions:
  - id: convert
    label: Convert
    fields:
      - id: text
        label: Text
        type: long-text
      - id: how
        label: How
        type: choice
        options: [To Base64, From Base64, URL-encode, URL-decode, To hex, From hex]
        default: To Base64
    run: [convert.ps1]
    result: text
---
Text is read and written as UTF-8. Decoding something that isn't text says how many
bytes it holds instead of printing them.
