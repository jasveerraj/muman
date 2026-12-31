# muman

[![CI](https://github.com/jasveerraj/muman/actions/workflows/ci.yml/badge.svg)](https://github.com/jasveerraj/muman/actions/workflows/ci.yml)

**Machine + human**: a local, voice-first companion for macOS. You talk, it
listens, thinks and answers aloud in a natural voice, with an animated face that
blinks, breathes, looks at you and moves its lips with the words. Everything
runs on your own Mac, with no cloud service and no account.

<p align="center">
  <img src="docs/window.jpg" width="360" alt="muman's window: an AI-generated character with a Mute button, listening">
</p>

It is an experiment in how a conversation *feels* (timing, interruption, tone),
inspired by the ideas in Tavus Griffin (full-duplex conversation, barge-in,
backchannels) and rebuilt in Rust around a small local language model.

- [What it does](#what-it-does)
- [Requirements](#requirements)
- [Install, step by step](#install-step-by-step)
- [Run it](#run-it)
- [Talking to it](#talking-to-it)
- [The face](#the-face)
- [The camera (optional)](#the-camera-optional)
- [Settings](#settings)
- [How it works](#how-it-works)
- [Troubleshooting](#troubleshooting)
- [Privacy](#privacy)
- [Development](#development)
- [Limits](#limits)
- [Credits and licences](#credits-and-licences)

## What it does

- **Live voice conversation.** No typing: it listens all the time, decides when
  you have finished, replies aloud, and you can talk over it to stop it.
- **Patience.** If your sentence sounds unfinished ("I was thinking of…") it
  waits a few seconds for the rest instead of answering half a thought.
- **Tone.** Replies are delivered calm, gentle, excited or playful, chosen from
  the words you said (never laughing at bad news), in a neural voice (Kokoro),
  female or male.
- **A face.** An animated still portrait: blinks, breathing, small head movements
  even when idle, eyes on you, and lips that follow the sounds being spoken.
- **Camera (optional).** It notices when you sit down and greets you, turns its
  head toward you, and stops talking if you walk away.
- **Honest answers.** It is told it is software with no day or life of its own,
  so it should not make up stories about itself, and should say when it does not
  know something. A small model can still get facts wrong.

## Requirements

**macOS only.** The window, camera, portrait cut-out and first-run checks use
Apple's own tools (Swift, WebKit, Vision, `say`, `sysctl`), so Windows and Linux
are not supported and have not been tried.

| Needed | For | Notes |
|---|---|---|
| A Mac running macOS | everything | Developed on an Apple M1 with 8 GB of memory (macOS 26). The portrait cut-out tool needs a recent macOS (14 or later). |
| [Rust](https://rustup.rs) | building muman | `rustup` installs it; edition 2024 needs Rust 1.85 or newer. |
| Xcode command line tools | the window, camera and icon helpers (Swift) | `xcode-select --install` |
| [Ollama](https://ollama.com/download) | the language model | Docs: https://github.com/ollama/ollama |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | speech to text | `brew install whisper-cpp` |
| Python 3.12 (optional) | the natural voice (Kokoro) | Without it, the Mac's own `say` voice is used. |
| About 5 GB of disk | models | Language model 1.3 to 2 GB, speech model 0.5 GB, voice 0.7 GB (including one extra copy), plus Rust build files. |
| Microphone | listening | macOS asks for permission on first run. |

Memory matters most. With 8 GB the 3B model works but is tight if many other
apps are open; with less, muman picks the 1B model.

## Install, step by step

1. **Get the code.**

       git clone https://github.com/jasveerraj/muman.git muman
       cd muman

2. **Install Rust and Swift tools** if you do not have them:

       curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
       xcode-select --install

3. **Install Ollama** from https://ollama.com/download (or `brew install ollama`)
   and open it once. *You can skip downloading a model; muman does it for you.*

4. **Install speech recognition:**

       brew install whisper-cpp

   The speech model file (`models/ggml-small.en.bin`, about 470 MB) is
   downloaded for you on first run if you agree. To do it yourself, download
   `ggml-small.en.bin` from https://huggingface.co/ggerganov/whisper.cpp into
   the `models` folder.

5. **Natural voice (recommended, optional).** Without this, muman speaks with
   the Mac's built-in voice and says so.

       python3.12 -m venv .venv
       .venv/bin/pip install kokoro-onnx soundfile onnx

   Then download `kokoro-v1.0.onnx` and `voices-v1.0.bin` from the
   [kokoro-onnx releases](https://github.com/thewh1teagle/kokoro-onnx/releases)
   and put both in `models/kokoro/`. On the first start muman makes a second copy
   of the voice model (about 310 MB, `kokoro-v1.0-timed.onnx`) that also reports
   when each sound is spoken, so the lips can follow.

6. **Add a face (recommended, optional).** See [The face](#the-face). Without
   pictures, a simple drawn face is shown.

7. **Start it:**

       cargo run --release

   The first build takes a few minutes. muman then checks your setup (below),
   prepares its window, and opens it.

### The first-run check

Every time it starts, muman checks and fixes what it can:

| It finds | It does |
|---|---|
| Ollama not installed | Explains what Ollama is, gives the download link, and stops. |
| Ollama installed but not running | Starts it. |
| No language model | Picks one for your Mac's memory (`llama3.2:3b`, 2 GB, from 8 GB of memory; `llama3.2:1b`, 1.3 GB, below that), checks free disk space, and offers to download it. |
| A suitable model already downloaded | Uses it, and mentions a better one if there is one. |
| `whisper-cli` missing | Tells you to run `brew install whisper-cpp`. |
| Speech model missing | Offers to download it (470 MB). |
| Natural voice not set up | Notes it and uses the Mac's voice. |

If you answer no to a download, or run without a terminal, it prints the exact
command to run yourself.

## Run it

    cargo run --release                            # female face and voice
    cargo run --release -- --voice male            # male face and voice
    cargo run --release -- --camera                # with the camera

| Flag | Effect |
|---|---|
| `--voice female` / `--voice male` | Which voice and face (female is the default). |
| `--speakers` | Do not listen for interruptions while it talks, so it cannot hear itself. Chosen automatically when the sound output's name contains "Speaker". |
| `--headphones` | Listen for interruptions even if the output looks like a speaker. |
| `--camera` | Opens the camera (off by default). See [The camera](#the-camera-optional). |

**Headphones or not?** Without headphones the microphone hears muman's own voice
and would treat it as you interrupting. muman checks the Mac's sound output when
it starts and handles its built-in speakers itself. A Bluetooth or monitor
speaker without "Speaker" in its name still needs `--speakers`. If you plug
headphones in or out, restart muman. With headphones you can talk over it to stop
it.

Closing the window (or Cmd+Q) quits muman. What it heard, what it said, timings
and any problem are printed in the terminal.

## Talking to it

1. Wait for the face to appear. The first reply can be slow while models load.
2. Just talk. When you stop for about 0.8 seconds, muman takes it as your turn
   being over. A short pause inside a sentence does not end it.
3. It answers in one or two short sentences (a joke gets a few more).
4. **Interrupt** (headphones only): speak for about a third of a second while it
   talks and it stops and listens.
5. **Mute:** click **Mute** in the window, or press **M**. While muted, what the
   microphone picks up is thrown away: not transcribed or logged, and a sentence
   you were in the middle of is dropped. A reply already under way finishes.
   macOS still shows its microphone indicator, because the microphone stays open.
6. **Unfinished sentences:** if what you said trails off ("and then I…"), it waits
   up to 4 seconds for the rest.
7. It remembers the last dozen exchanges, so you can follow up.

Try: "Hey, how are you?", "Why is the sky blue?", "Tell me a joke", "I'm not
feeling good today" (it answers more gently), "What time is it?" (it is given the
date and time).

Expect the first sound about 3 to 5 seconds after you stop talking on an 8 GB
M1: roughly half a second for speech recognition, the rest for the model and
voice. The 1B model is a little faster.

## The face

The window shows a web page (served only on your own machine at
http://127.0.0.1:8765) with an animated still portrait.

**The included portraits** (`web/portrait/`) are two invented characters generated
with ChatGPT. They depict no real person, and any resemblance to one is
coincidence. The files keep the generator's provenance label, and the face is
captioned "AI character". Replace them with your own pictures if you like.

**Use only a generated, invented person, or someone who has clearly agreed.**
Do not animate a real person's photo without their permission.

Files go in `web/portrait/`:

| File | What |
|---|---|
| `female.png`, `male.png` | The portrait for each voice, front-facing, head and shoulders, plain background. The tuned size is 1122 x 1402. |
| `female_mask.png`, `male_mask.png` | A cut-out of the person (white) against black, so the background can be replaced. Made for you (below). |
| `female_open.png`, `male_open.png` | Optional. The same picture, same pose, with the mouth open and teeth showing. Its real lips and teeth are used while speaking. |

Make a mask on your Mac (it uses macOS Vision, nothing leaves the machine):

    swift tools/cutout.swift web/portrait/female.png web/portrait/female_mask.png

**Landmark numbers.** The animation bends the picture around the eyes, mouth,
brows and neck, so it needs their pixel positions for *your* pictures. They are
at the top of `web/portrait.html` in `FACES`:

    female: {
      src: '/portrait/female.png',
      eyes: [[x, y, half-width, up, down], [x, y, ...]],   // each eye
      mouth: [centre x, lip line y, half-width, corner lift],
      brows: [[x, y], [x, y]],
      chin: y, neck: [x, y], head: [centre x, centre y, half-width, half-height],
      open: { src: '/portrait/female_open.png',
              shape: [centre x, half-width, inner upper lip y, inner lower lip y],
              corner: lip-corner y },
    }

Measure them in any image viewer (it shows pixel coordinates), edit, and reload.
The open-mouth picture must be aligned to the closed one. Without these
pictures the drawn face needs no numbers.

Handy URL options (open http://127.0.0.1:8765/ in a browser while muman runs; if another
program already uses that port, muman picks a free one and prints it as `face: http://127.0.0.1:…`):
`?lead=-80` moves the lips earlier or later by that many milliseconds (useful
with Bluetooth audio), `?lips=0.8` scales how far the mouth opens,
`/2d` shows the drawn face.

## The camera (optional)

`--camera` opens the camera and uses macOS Vision to find your face. It reports
only *where* the face is, five times a second. No picture is saved or sent.

- Move left or right and the head turns slightly toward you.
- When you arrive it smiles and says hello (a fixed phrase, not model-made). It
  greets you again only after you have been gone for 30 seconds or more.
- If you leave view for 3 seconds while it is talking, it stops.

The camera does not change what muman says: it never reaches the language model.
Allow camera access when macOS asks (for your terminal app). The camera light is
on while it runs.

## Settings

Environment variables:

| Variable | Effect |
|---|---|
| `MUMAN_MODEL=name` | Use another Ollama model (for example `llama3.2:1b`, lighter and quicker but it invents more). |
| `MUMAN_WHISPER=path` | Use another whisper model file. |
| `MUMAN_LOG=off` | Do not write the conversation log. |

Constants you may want to tune (all near the top of each file):

| Where | What |
|---|---|
| `src/mind.rs` | `TURN_END_MS` (800: silence that ends your turn), `BARGE_IN_MS` (300: speech that interrupts it) |
| `src/senses.rs` | `MIN_LEVEL` and the speech detector's onset and hangover |
| `src/thought.rs` | `PATIENCE` (4 s wait for unfinished sentences), `MAX_SENTENCES`, `HISTORY`, the system prompt `SYSTEM`, and the model temperature (0.4) |
| `src/emotion.rs` | the word rules for each tone, and speed and volume per tone |
| `src/eyes.rs` | `LEFT_MS` and `GREET_AGAIN_MS` for the camera |

## How it works

    microphone ──► voice detector ──► conversation state machine ──► recorder
      (cpal)        (energy, 20 ms)    idle / listening / waiting /       │
                                       my turn / thinking / speaking      ▼
                                                              whisper-server (speech to text)
                                                                          │ words
                                                                          ▼
    window ◄── page ◄── /state ◄──────── face state ◄──────── Ollama (language model, streamed)
    (WebKit)  (WebGL)   (local HTTP)       lips, tone,               │ sentences
                                           attention                 ▼
                                                              Kokoro voice ──► speaker (cpal)
                                                              (sound + when each sound is spoken)

- The program is plain threads and channels, with no async runtime. Text
  generation, voice synthesis and playback run as three overlapping stages so
  the first sentence starts playing while the rest is still being written.
- **Ears:** `cpal` reads the microphone in 20 ms frames; a self-adjusting energy
  detector decides if you are speaking. The state machine (`src/mind.rs`) turns
  that into turns, pauses and interruptions.
- **Speech to text:** a `whisper-server` process stays loaded between turns
  (about 0.5 s per turn with the `small.en` model). If it cannot start, muman
  falls back to `whisper-cli`. Faint noise that whisper turns into stock phrases
  ("Thank you") is ignored.
- **Thinking:** Ollama's streaming API, with a system prompt, the date and time,
  the tone instruction and recent history. The reply is cut to a couple of
  sentences.
- **Voice:** a small Python process keeps Kokoro loaded and returns the sound and
  the time of every speech sound. The Rust code plays it through `cpal` and
  reports the exact moment being heard, so the lips stay in step.
- **Lips:** each sound maps to a mouth shape (closed for m, b, p; rounded for o,
  u; spread for e, i; and so on). The page blends a second photo of an open mouth
  with the closed one, so real teeth and lips appear.
- **Face:** the page polls `/state` every 30 ms. A WebGL shader warps the portrait
  (blink, smile, brows, head turn with depth, gaze, breathing). The head and body
  move with damped springs; the eyes and lips are fast.
- **Window and camera:** two small Swift programs in `tools/`, built on first use
  into `target/` (the window as a tiny app so the Dock shows its name and icon).

Source layout:

    src/main.rs      start-up and the main loop
    src/setup.rs     first-run checks and model choice
    src/senses.rs    microphone and speech detection
    src/mind.rs      conversation state machine
    src/stt.rs       speech to text
    src/thought.rs   the brain: prompt, streaming, memory, logging
    src/emotion.rs   tone from words
    src/speech.rs    sentence splitting, voice, playback choice
    src/audio.rs     WAV reading, playback, mouth shapes
    src/face.rs      local web server and face state
    src/eyes.rs      camera helper and arrive/leave logic
    src/helper.rs    builds the Swift helpers
    tts.py           Kokoro voice worker
    tools/           window.swift, see.swift, cutout.swift, icon.swift
    web/             portrait.html (animated portrait), face.html (drawn face)
    assets/          the app icon

## Troubleshooting

| Problem | Try |
|---|---|
| "muman needs Ollama" | Install from https://ollama.com/download, open it once, start muman again. |
| "No sound. Check microphone permission" | System Settings, Privacy and Security, Microphone: allow your terminal app, then restart muman. |
| It answers itself or stops mid-sentence | The speaker was not detected: run with `--speakers`, or use headphones and restart. |
| Replies are slow (10 s or more) | Memory is short. Close other apps, or use `MUMAN_MODEL=llama3.2:1b`. Check free disk space too: a nearly full disk makes macOS swap badly. |
| Robotic voice, "using `say`" | The natural voice is not set up: see step 5 above. Check `models/kokoro/` and `.venv`. |
| It says nothing when you speak | Speak a little louder or closer; the detector adapts to room noise. Quiet murmurs may be ignored. |
| It writes odd words for what you said | Use a larger speech model (`MUMAN_WHISPER`), or reduce room noise. |
| Lips ahead of or behind the voice | Add `?lead=-80` or `?lead=120` to the page address (Bluetooth speakers delay sound). |
| Camera never greets you | Allow camera access for your terminal app; check the window label says "camera sees you"; face the light. |
| The window does not open | The page is still at http://127.0.0.1:8765. Check that Swift tools are installed (`xcode-select --install`). |
| "speaker: ..." in the terminal | The audio device changed or was busy; restart muman. |

## Privacy

- Everything runs on your Mac. The only network use is the downloads during
  setup (Ollama models, the speech model) and local connections between muman's
  own parts (`127.0.0.1`).
- **Conversation log:** the text of what you and muman said (never audio) goes to
  `logs/conversation.log`, for your own review. It can hold private things you
  say aloud. It keeps about the last 2 MB (`conversation.log` and one older `conversation.log.1`);
  older text is discarded. Turn it off with `MUMAN_LOG=off`, or delete the `logs` folder.
- **Crash log:** if muman crashes, the reason (the crash message and source line) is
  appended to `logs/panic.log`. It stays on your Mac, restarts when it passes 64 KB,
  and is deleted with the `logs` folder.
- **Camera:** pictures are analysed by macOS Vision and never saved or sent, and
  the camera is only opened with `--camera`.
- **Git:** the log, models and `.venv` are excluded from the repository, so
  cloning or pushing never includes them. The portraits are included (see
  [The face](#the-face)).

## Development

    cargo test                                        # logic tests, quick
    cargo test --release -- --ignored --nocapture     # end to end, no microphone

The ignored tests need Ollama running, the models installed, and your speakers:
they synthesise speech, run it through recognition and the model, and play a
silent clip to check the audio device. Build files go to `target/`.

To redraw the app icon: `swift tools/icon.swift /tmp/icon.png`, then make an
`.icns` from it with `iconutil` and replace `assets/muman.icns`.

## Design choices

The core is Rust, but three parts use other languages on purpose:

- **Swift** (`tools/`): the window, camera, face finding and portrait cut-out use
  Apple's own frameworks (WebKit, AVFoundation, Vision), which Swift reaches
  directly. Each helper is small and is built on first use.
- **Python** (`tts.py`): the Kokoro voice ships as a ready-made Python package that
  turns text into speech sounds and runs the voice model.
- **A web page** (`web/portrait.html`): the face is a graphics shader, which a
  browser engine runs natively and which can be changed and reloaded in seconds.

None of this is a limit of Rust. A Rust-only version is possible and is a
planned later step: the window with `wry`, the voice with `ort` and espeak-ng,
the face with `wgpu`, and the camera through Apple bindings. For now the focus is
on how the conversation feels, which no language choice changes: the language
model and the memory of the machine set the speed.

## Limits

- macOS only, English only, one speaker. Tested on a single Apple M1 with 8 GB.
- The language model is small. It is friendly but can be wrong, wordy or stiff.
  Replies are slower on low memory.
- Tone comes from simple word rules, not from understanding emotion.
- Lip movement follows speech sounds well, but it is an animation of a still
  picture, not a video model: large head turns look flat.
- With speakers and no headphones, you cannot interrupt it (there is no echo
  cancellation). The output is checked only at startup.

## Credits and licences

muman is built on these projects. Each has its own licence, so check it before
redistributing anything you download:

- [Ollama](https://github.com/ollama/ollama) and the models you pull with it
  (for example Meta's Llama 3.2, under its own community licence).
- [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and OpenAI's Whisper
  models for speech recognition.
- [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) and
  [kokoro-onnx](https://github.com/thewh1teagle/kokoro-onnx) for the voice.
- Rust crates: [cpal](https://crates.io/crates/cpal),
  [ureq](https://crates.io/crates/ureq),
  [serde_json](https://crates.io/crates/serde_json).
- Apple's Vision, WebKit and AVFoundation, through small Swift helpers.

The interaction ideas come from the public description of Tavus Griffin; muman
shares no code with it and is not affiliated with Tavus.

muman itself is released under the MIT licence (see `LICENSE`).
