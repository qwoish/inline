---
name: Video
about: Makes a GIF or MP4 from part of a video, or takes its sound out as MP3.
when: Turning part of a video into a GIF or a small MP4, or saving a video's sound.
needs: [ffmpeg]
actions:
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
        help: Seconds as from-to, such as 4-10 or 0:04-0:10.
      - id: kind
        label: Make
        type: choice
        options: [GIF, MP4]
        default: GIF
    run: [video.ps1, make]
    result: file
    timeout: 900
  - id: audio
    label: Take the sound out
    sentence: Take the sound out of the whole video as MP3
    fields:
      - id: video
        label: Video
        type: file
    run: [video.ps1, audio]
    result: file
    timeout: 600
---
Everything runs through ffmpeg on this PC; nothing is uploaded. Results are saved next to
the video (`clip-gif.gif`, `clip-part.mp4`, `clip.mp3`) and never over a file that's there.
A GIF is 15 frames a second and 480 pixels wide; an MP4 keeps its size up to 1280 wide.
If ffmpeg isn't installed: `winget install Gyan.FFmpeg`.
