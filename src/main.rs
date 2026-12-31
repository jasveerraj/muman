mod audio;
mod emotion;
mod eyes;
mod face;
mod helper;
mod mind;
mod senses;
mod setup;
mod speech;
mod stt;
mod thought;

use std::io;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

/// How often to look for replies and the camera when no sound arrives.
const BEAT: Duration = Duration::from_millis(16);

struct Muman {
    _stream: Option<cpal::Stream>,
    ears: Option<Receiver<senses::Hearing>>,
    recorder: thought::Recorder,
    brain: thought::Brain,
    mind: mind::Mind,
    presence: eyes::Presence,
    looked: Instant,
    heard: String,
    level: f32,
    heard_anything: bool,
    muted: bool,
}

impl Muman {
    fn new(options: speech::Options) -> Self {
        let (stream, rate, ears) = match senses::listen() {
            Ok((stream, rate, ears)) => (Some(stream), rate, Some(ears)),
            Err(e) => {
                eprintln!("Problem: {e}");
                (None, 16_000, None)
            }
        };
        Self {
            _stream: stream,
            ears,
            recorder: thought::Recorder::new(rate),
            brain: thought::Brain::start(options.voice),
            mind: mind::Mind::new(options.interrupt),
            presence: Default::default(),
            looked: Instant::now(),
            heard: String::new(),
            level: 0.0,
            heard_anything: false,
            muted: false,
        }
    }

    /// Follows the mute button.
    fn follow_mute(&mut self) {
        let muted = face::muted();
        if muted == self.muted {
            return;
        }
        self.muted = muted;
        eprintln!("{}", if muted { "muted" } else { "listening again" });
        if muted {
            if !self.mind.busy() {
                self.brain.forget();
                self.heard.clear();
            }
            self.recorder.clear();
            self.mind.deafen();
            self.level = 0.0;
        }
    }

    /// Takes in sound, waiting at most one beat for it.
    fn listen(&mut self) {
        let Some(ears) = &self.ears else {
            thread::sleep(BEAT);
            return;
        };
        let first = match ears.recv_timeout(BEAT) {
            Ok(hearing) => Some(hearing),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                eprintln!("Problem: the microphone stopped");
                self.ears = None;
                return;
            }
        };
        // Time is counted in audio frames, so no speech is skipped.
        for hearing in first.into_iter().chain(ears.try_iter()) {
            if self.muted {
                // Thrown away unheard: not kept, transcribed or logged.
                self.heard_anything |= hearing.level > 0.0;
                continue;
            }
            self.level = hearing.level;
            self.heard_anything |= hearing.level > 0.0;
            if self.mind.tick(hearing.voice, senses::FRAME_MS) {
                self.brain.interrupt();
            }
            self.recorder.push(&hearing.samples, self.mind.state);
            if self.mind.state == mind::State::YourTurnDone {
                if let Some(audio) = self.recorder.take() {
                    self.mind.thinking();
                    self.brain.respond(audio);
                }
            }
        }
    }

    fn step(&mut self) {
        self.follow_mute();
        self.listen();
        if let Some(seen) = face::here() {
            let dt = self.looked.elapsed().as_millis() as u32;
            self.looked += Duration::from_millis(dt.into());
            match self.presence.update(seen, dt) {
                Some(eyes::Change::Arrived { .. }) if self.mind.state == mind::State::Idle => {
                    self.mind.thinking();
                    self.brain.greet();
                }
                Some(eyes::Change::Left) if self.mind.busy() => {
                    self.brain.interrupt();
                    self.mind.finished();
                }
                _ => {}
            }
        }
        for event in self.brain.events() {
            match event {
                // Held words grow as you finish a sentence, so print changes only.
                thought::Event::Heard(text) if text != self.heard => {
                    eprintln!("you: {text}");
                    self.heard = text;
                }
                thought::Event::Said(sentence) => {
                    self.mind.speaking();
                    eprintln!("muman: {sentence}");
                }
                thought::Event::Failed(e) => eprintln!("Problem: {e}"),
                thought::Event::Done if self.mind.busy() => self.mind.finished(),
                // Muted while it was still working out an unfinished sentence.
                thought::Event::Waiting if self.mind.busy() && self.muted => {
                    self.brain.forget();
                    self.mind.finished();
                }
                thought::Event::Waiting if self.mind.busy() => self.mind.waiting(),
                thought::Event::Timing(timing) => eprintln!("{timing}"),
                thought::Event::Heard(_) => {}
                thought::Event::Done | thought::Event::Waiting => {}
            }
        }
        face::update(self.mind.state, self.mind.attention, self.level);
    }
}

/// Opens muman's window. It quits by itself if muman ends first.
fn window(url: &str) -> io::Result<Child> {
    Command::new(helper::window()?).arg(url).stdin(Stdio::piped()).spawn()
}

/// Writes the panic message and where it happened to logs/panic.log (local, never committed),
/// then still prints it as before. A crash in a helper thread otherwise leaves nothing behind.
fn log_panics() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("logs/panic.log");
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        append_panic(&path, &info.to_string());
        before(info);
    }));
}

fn append_panic(path: &std::path::Path, what: &str) {
    use std::io::Write;
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // A crash loop must not fill the disk: past 64 KB, start the log again.
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 64 * 1024) {
        let _ = std::fs::remove_file(path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{at} v{} {}", env!("CARGO_PKG_VERSION"), what.replace('\n', " | "));
    }
}

fn main() {
    log_panics();
    let mut flags = speech::Options::from_args(std::env::args().skip(1)).unwrap_or_else(|usage| {
        eprintln!("{usage}");
        std::process::exit(2);
    });
    // Before anything opens: Ollama, a model and the speech files.
    match setup::run() {
        Ok(model) => setup::use_model(model),
        Err(todo) => {
            eprintln!("\n{todo}");
            std::process::exit(1);
        }
    }
    if flags.detect_output && let Some(name) = audio::loudspeaker() {
        flags.interrupt = false;
        eprintln!("Sound goes to \"{name}\", so I will not listen while I talk. Use --headphones to override.");
    }
    face::look(flags.voice);
    let url = face::serve().unwrap_or_else(|e| {
        eprintln!("no face: {e}");
        std::process::exit(1);
    });
    eprintln!("face: {url}");
    let mut window = window(&url)
        .map_err(|e| eprintln!("no window ({e}); open {url} in a browser instead"))
        .ok();
    // held until muman ends
    let _eyes = flags.camera.then(eyes::open).and_then(|opened| {
        opened.map_err(|e| eprintln!("no camera: {e}")).ok()
    });
    let mut muman = Muman::new(flags);
    let started = Instant::now();
    let mut warned = false;
    // Until you close the window (or Ctrl+C).
    while window.as_mut().is_none_or(|w| matches!(w.try_wait(), Ok(None))) {
        muman.step();
        if !warned && !muman.heard_anything && started.elapsed() > Duration::from_secs(3) {
            eprintln!("No sound. Check microphone permission in System Settings.");
            warned = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::append_panic;

    #[test]
    fn panics_are_logged_one_per_line_and_the_log_is_capped() {
        let dir = std::env::temp_dir().join(format!("muman-panic-{}", std::process::id()));
        let path = dir.join("logs/panic.log");
        append_panic(&path, "panicked at src/x.rs:1:1:\nboom");
        append_panic(&path, "second");
        let log = std::fs::read_to_string(&path).unwrap();
        assert_eq!(log.lines().count(), 2, "{log}");
        assert!(log.contains("boom") && log.ends_with("second\n"));
        append_panic(&path, &"x".repeat(70_000));
        append_panic(&path, "after");
        let log = std::fs::read_to_string(&path).unwrap();
        assert_eq!(log.lines().count(), 1, "an oversized log starts again");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
