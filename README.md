# muman

Machine + human: a local, voice-first companion.

Needs Ollama (running), `whisper-cli` (`brew install whisper-cpp`) and
`models/ggml-small.en.bin` from https://huggingface.co/ggerganov/whisper.cpp

    python3.12 -m venv .venv && .venv/bin/pip install kokoro-onnx soundfile
    # put kokoro-v1.0.onnx and voices-v1.0.bin (kokoro-onnx releases) in models/kokoro/

    cargo run --release                      # allow microphone access when macOS asks
    cargo run --release -- --voice male      # or female (default); add --speakers without headphones
    cargo test                               # logic only
    cargo test --release -- --ignored --nocapture   # speech -> text -> reply, no mic

Conversation text (no audio) is logged to `logs/conversation.log`;
`MUMAN_LOG=off` disables it.

Default model is `llama3.2:1b`; `MUMAN_MODEL=qwen3.5:0.8b` picks another.

Phase 3 (flows): speak over muman to stop it. Use headphones, or run with
`--speakers` to turn interrupting off. If a sentence sounds unfinished it waits
a few seconds for the rest.
