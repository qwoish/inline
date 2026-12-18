---
name: Units
about: Converts length, weight, temperature, data sizes and time.
when: Converting a measurement from one unit to another.
example: 5 ft | 152.4 cm
actions:
  - id: convert
    label: Convert
    fields:
      - id: what
        label: What to convert
        help: A number, its unit, then the unit you want, such as 5 ft in cm, 70 F to C or 3.5 GiB in MB.
    run: [convert.ps1]
    result: text
---
Write the conversion as you'd say it: `5 ft in cm`, `70 F to C`, `250 g in oz`,
`3.5 GiB in MB`, `90 min in h`. It prints one line, such as `5 ft = 152.4 cm`.

Units: mm cm m km in ft yd mi nmi; mg g kg t oz lb st; C F K; bit B kB MB GB TB KiB MiB
GiB TiB; ms s min h day week year. Full names and plurals work too. KB means 1000 bytes
and KiB 1024.
