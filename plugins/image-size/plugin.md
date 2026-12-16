---
name: Image size
about: Makes a picture smaller or changes its format.
when: Resizing a picture, or turning it into a PNG or JPEG.
actions:
  - id: resize
    label: Convert
    fields:
      - id: picture
        label: Picture
        type: file
        help: PNG, JPEG, GIF, BMP or TIFF.
      - id: side
        label: Longest side
        type: number
        default: 1280
        help: In pixels. A smaller picture keeps its size.
      - id: format
        label: Format
        type: choice
        options: [Same, PNG, JPEG]
        default: Same
    run: [resize.ps1]
    result: image
---
Saves the new picture next to the original, as `name-1280.png`, and never over a file
that's there. Photos are turned the right way up first. JPEG is saved at quality 90 on a
white background.
