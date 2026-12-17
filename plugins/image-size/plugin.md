---
name: Image size
about: Makes a copy of a picture at half, twice, three or four times its size.
when: Making a picture bigger or smaller, or turning it into a PNG or JPEG.
actions:
  - id: resize
    label: Save copy
    fields:
      - id: picture
        label: Picture
        type: file
        help: PNG, JPEG, GIF, BMP or TIFF.
      - id: scale
        label: Size
        type: choice
        options: [½×, 2×, 3×, 4×]
        default: 2×
      - id: format
        label: Format
        type: choice
        options: [PNG, JPEG]
        default: PNG
    preview: [resize.ps1, size]
    run: [resize.ps1, save]
    result: image
---
Saves the copy next to the original, as `name@2x.png`, and never over a file that's there.
Photos are turned the right way up first. JPEG is saved at quality 90 on a white
background. The preview line says the size before and after, such as `1280 × 800 → 2560 ×
1600`.
