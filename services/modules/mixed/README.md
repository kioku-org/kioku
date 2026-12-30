# mixed/ — the mixed-audio lane (Zoom · Teams · any single mixed stream)

One mixed audio stream; speakers are separated by **pyannote segmentation** and
named **after Whisper** from time-windowed platform hints. No diarization /
clustering.

```
capture/core   @kioku/mixed-capture-core   mixed audio + webrtc hook ─┐
capture/zoom   @kioku/zoom-capture          active-speaker hints       ├─ mixed-capture.v1 ─► pipeline
capture/teams  @kioku/teams-capture         active-speaker hints       ┘                       @kioku/mixed-pipeline
pipeline       @kioku/mixed-pipeline        segmenter(pyannote) + namer(hints) ─► transcript.v1
eval           agentic evaluation vehicle (YouTube fixture vs our pipeline)
```

Shared engine: `@kioku/transcribe-buffer` (LocalAgreement-3) + `@kioku/transcribe-whisper`
(stt.v1) + `@kioku/capture-codec` (wire). See each subfolder's README.
