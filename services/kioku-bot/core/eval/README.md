# Diarization eval harness

Ported from pack-msteams-diarization-cutover (.agents/rnd/diarization-eval).
Threshold changes to src/services/diarization/* land ONLY with eval numbers
from this harness — no vibes-tuning.

- `harness/` contains the Node diarization tools.
- `run_eval.sh` — end-to-end gate run.

Corpus: the AMI snippets (~590 MB) are NOT vendored. Default location:
  /home/dima/dev/kioku-pack-pack-msteams-diarization-cutover/.agents/rnd/diarization-eval/
Override with EVAL_CORPUS_DIR.
