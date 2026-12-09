"""Keeps the Kokoro voice model loaded. One JSON request per line on stdin,
one "ok [[sound, start, end], ...]" or "error: ..." line on stdout. Exits when stdin closes."""
import json
import sys
from pathlib import Path

import soundfile
from kokoro_onnx import Kokoro

models = Path(__file__).parent / "models" / "kokoro"


def timed_model():
    """The model works out how long each sound lasts but does not output it.
    Make a copy (once, about 310 MB) that does, so the lips can follow."""
    timed = models / "kokoro-v1.0-timed.onnx"
    if not timed.exists():
        import onnx

        model = onnx.load(str(models / "kokoro-v1.0.onnx"))
        model.graph.node.append(
            onnx.helper.make_node("Identity", ["/encoder/Cast_output_0"], ["duration"])
        )
        model.graph.output.append(
            onnx.helper.make_tensor_value_info("duration", onnx.TensorProto.INT64, None)
        )
        onnx.save(model, str(timed.with_suffix(".part")))
        timed.with_suffix(".part").rename(timed)
    return timed


kokoro = Kokoro(str(timed_model()), str(models / "voices-v1.0.bin"))

for line in sys.stdin:
    try:
        request = json.loads(line)
        audio, rate, sounds = kokoro.create_timed(
            request["text"], voice=request["voice"], speed=request["speed"], lang="en-us"
        )
        soundfile.write(request["out"], audio, rate)
        print("ok", json.dumps([[s.phoneme, s.start, s.end] for s in sounds]), flush=True)
    except Exception as error:
        print("error:", " ".join(str(error).split()), flush=True)
