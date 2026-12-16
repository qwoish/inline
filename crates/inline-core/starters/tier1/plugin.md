---
name: __NAME__
about: Changes text to upper, lower or title case.
when: Changing the case of a piece of text.
actions:
  - id: change-case
    label: Change case
    fields:
      - id: text
        label: Text
        type: long-text
      - id: case
        label: Case
        type: choice
        options: [UPPER, lower, Title]
        default: UPPER
    run: [run.ps1]
    result: text
---
This is a starter: it runs as it is. Replace the action, its fields and run.ps1 with your
own, then check it with `inl plugin check __ID__` and try it with
`inl plugin run __ID__ change-case text="hello there"`.

Agents read this text with load_plugin. Say when the plugin helps and anything worth
knowing, in a few lines.
