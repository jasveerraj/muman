"""Keeps the Kokoro voice model loaded. One JSON request per line on stdin,
one "ok" or "error: ..." line on stdout. Exits when stdin closes."""
import json
import sys
from pathlib import Path

import soundfile
from kokoro_onnx import Kokoro

models = Path(__file__).parent / "models" / "kokoro"
kokoro = Kokoro(str(models / "kokoro-v1.0.onnx"), str(models / "voices-v1.0.bin"))

for line in sys.stdin:
    try:
        request = json.loads(line)
        audio, rate = kokoro.create(
            request["text"], voice=request["voice"], speed=request["speed"], lang="en-us"
        )
        soundfile.write(request["out"], audio, rate)
        print("ok", flush=True)
    except Exception as error:
        print("error:", " ".join(str(error).split()), flush=True)
