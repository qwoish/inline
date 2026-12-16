---
name: Video
about: Makes a GIF or MP4 from part of a video, or takes its sound out as MP3.
when: Turning part of a video into a GIF or a small MP4, or saving a video's sound.
needs: [ffmpeg]
actions:
  - id: gif
    label: Make a GIF
    fields:
      - id: video
        label: Video
        type: file
      - id: from
        label: From
        default: "0"
        help: Where to start, in seconds or as m:ss.
      - id: length
        label: Length
        type: number
        default: 5
        help: Seconds.
      - id: width
        label: Width
        type: number
        default: 480
        help: In pixels. The height follows.
    run: [video.ps1, gif]
    result: image
    timeout: 600
  - id: mp4
    label: Make an MP4
    fields:
      - id: video
        label: Video
        type: file
      - id: from
        label: From
        default: "0"
        help: Where to start, in seconds or as m:ss.
      - id: length
        label: Length
        type: number
        default: 10
        help: Seconds.
      - id: width
        label: Largest width
        type: number
        default: 1280
        help: In pixels. A narrower video keeps its size.
    run: [video.ps1, mp4]
    result: file
    timeout: 900
  - id: audio
    label: Take the sound out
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
If ffmpeg isn't installed: `winget install Gyan.FFmpeg`.
