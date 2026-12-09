//! Speech to text. Keeps `whisper-server` running so the model loads only once,
//! and falls back to `whisper-cli` if the server is not available.

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const RATE: u32 = 16_000;

pub fn model() -> PathBuf {
    std::env::var("MUMAN_WHISPER").map(PathBuf::from).unwrap_or_else(|_| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("models/ggml-small.en.bin")
    })
}

struct Server {
    /// A small shell that kills the server when its input closes, which also
    /// happens if muman quits or crashes. Nothing is left running.
    guard: Child,
    url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.guard.stdin.take());
        let _ = self.guard.wait();
    }
}

impl Server {
    fn start() -> Result<Self, String> {
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map_err(|e| e.to_string())?
            .port();
        let guard = Command::new("sh")
            .arg("-c")
            .arg(r#"whisper-server -m "$1" --host 127.0.0.1 --port "$2" >/dev/null 2>&1 & p=$!; cat >/dev/null; kill $p"#)
            .arg("sh")
            .arg(model())
            .arg(port.to_string())
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let server = Self { guard, url: format!("http://127.0.0.1:{port}/inference") };
        let started = Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            if started.elapsed() > Duration::from_secs(30) {
                return Err("whisper-server did not start".into());
            }
            thread::sleep(Duration::from_millis(100));
        }
        Ok(server)
    }

    fn transcribe(&self, wav: &[u8]) -> Result<String, String> {
        const EDGE: &str = "muman-boundary-7f3a";
        let mut body = format!(
            "--{EDGE}\r\nContent-Disposition: form-data; name=\"response_format\"\r\n\r\ntext\r\n\
             --{EDGE}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"turn.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .into_bytes();
        body.extend(wav);
        body.extend(format!("\r\n--{EDGE}--\r\n").into_bytes());
        ureq::post(&self.url)
            .header("Content-Type", &format!("multipart/form-data; boundary={EDGE}"))
            .send(&body[..])
            .and_then(|mut r| r.body_mut().read_to_string())
            .map_err(|e| format!("whisper-server: {e}"))
    }
}

pub struct Transcriber(Option<Server>);

impl Transcriber {
    pub fn start() -> Self {
        Self(Server::start().map_err(|e| eprintln!("{e}; using whisper-cli")).ok())
    }

    pub fn resident(&self) -> bool {
        self.0.is_some()
    }

    pub fn transcribe(&self, audio: &[f32]) -> Result<String, String> {
        if !model().exists() {
            return Err(format!("speech model missing: {}", model().display()));
        }
        let wav = wav(audio);
        if let Some(server) = &self.0 {
            match server.transcribe(&wav) {
                Ok(text) => return Ok(clean(&text)),
                Err(e) => eprintln!("{e}; using whisper-cli"),
            }
        }
        transcribe_once(&wav)
    }
}

fn transcribe_once(wav: &[u8]) -> Result<String, String> {
    let path = std::env::temp_dir().join(format!("muman-{}.wav", std::process::id()));
    std::fs::File::create(&path)
        .and_then(|mut f| f.write_all(wav))
        .map_err(|e| e.to_string())?;
    let output = Command::new("whisper-cli")
        .arg("-m").arg(model())
        .arg("-f").arg(&path)
        .args(["--no-timestamps", "--no-prints"])
        .output();
    let _ = std::fs::remove_file(&path); // your voice is not kept
    let output = output.map_err(|e| format!("whisper-cli: {e}"))?;
    if !output.status.success() {
        return Err("whisper-cli failed".into());
    }
    Ok(clean(&String::from_utf8_lossy(&output.stdout)))
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // mono
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for s in samples {
        out.extend(((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

/// Whisper marks non-speech as "[BLANK_AUDIO]", "(music)" and the like.
fn clean(transcript: &str) -> String {
    transcript
        .lines()
        .map(str::trim)
        .filter(|l| !(l.is_empty() || l.starts_with('[') || l.starts_with('(')))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_non_speech() {
        assert_eq!(clean(" [BLANK_AUDIO]\n"), "");
        assert_eq!(clean(" Hello there.\n How are you?\n"), "Hello there. How are you?");
    }
}
