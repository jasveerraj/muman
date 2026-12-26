//! Shows the face in your browser. A tiny web server on this machine only: it
//! serves one page and the current pose. No words are sent to the page.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::audio::{STEP_MS, Viseme};
use crate::emotion::Feeling;
use crate::mind::State;
use crate::speech::Voice;

const PAGE: &str = include_str!("../web/face.html");

/// Set from the mute button: the microphone is ignored.
static MUTED: AtomicBool = AtomicBool::new(false);

pub fn muted() -> bool {
    MUTED.load(Ordering::Relaxed)
}

/// Requests must name this machine. That stops a site that points its own name
/// here from reading the pose (which includes where your face is).
fn local(request: &str) -> bool {
    request.lines().any(|line| {
        let line = line.to_ascii_lowercase();
        line.starts_with("host: 127.0.0.1:") || line.starts_with("host: localhost:")
    })
}

/// Only muman's own page may switch mute. Another site cannot add this header
/// without the browser asking first (which is refused).
fn may_mute(request: &str) -> bool {
    let request = request.to_ascii_lowercase();
    let mut lines = request.lines();
    lines.next().is_some_and(|first| first.starts_with("post /mute "))
        && request.lines().any(|line| line == "x-muman: 1")
        && local(&request)
}
struct Pose {
    state: State,
    feeling: Feeling,
    voice: Voice,
    attention: f32,
    level: f32,
    /// Mouth shapes of the clip being played, and the moment now being heard.
    lips: Option<Lips>,
    /// Counts clips, so the page can tell a new one from the last.
    clip: u64,
    camera: bool,
    /// Where your face was last seen, and when.
    you: Option<(f32, f32, Instant)>,
}

struct Lips {
    shapes: Vec<Viseme>,
    /// Position reported by the player, and when it was reported.
    at_ms: u64,
    since: Instant,
    /// False until sound is actually coming out.
    started: bool,
}

impl Lips {
    fn position_ms(&self) -> u64 {
        // Between reports, carry on by the clock (but never far).
        self.at_ms + (self.since.elapsed().as_millis() as u64).min(60)
    }
}

static POSE: Mutex<Pose> = Mutex::new(Pose {
    state: State::Idle,
    feeling: Feeling::Calm,
    voice: Voice::Female,
    attention: 0.0,
    level: 0.0,
    lips: None,
    clip: 0,
    camera: false,
    you: None,
});

fn pose() -> std::sync::MutexGuard<'static, Pose> {
    POSE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn update(state: State, attention: f32, level: f32) {
    let mut pose = pose();
    (pose.state, pose.attention, pose.level) = (state, attention, level);
}

pub fn camera(on: bool) {
    let mut pose = pose();
    (pose.camera, pose.you) = (on, None);
}

/// What the camera sees now. A missed look or two is not you leaving.
pub fn see(position: Option<(f32, f32)>) {
    if let Some((x, y)) = position {
        pose().you = Some((x, y, Instant::now()));
    }
}

/// Whether you are in view. `None` without a working camera.
pub fn here() -> Option<bool> {
    let pose = pose();
    pose.camera.then(|| pose.you.is_some_and(|(_, _, seen)| seen.elapsed() < Duration::from_millis(1500)))
}

/// The look matches the chosen voice.
pub fn look(voice: Voice) {
    pose().voice = voice;
}

pub fn feel(feeling: Feeling) {
    pose().feeling = feeling;
}

/// Takes the mouth shapes of the clip about to play.
pub fn load(shapes: Vec<Viseme>) {
    let mut pose = pose();
    pose.clip += 1;
    pose.lips = Some(Lips { shapes, at_ms: 0, since: Instant::now(), started: false });
}

/// The player is at this moment of the clip.
pub fn at(ms: u64) {
    if let Some(lips) = &mut pose().lips {
        (lips.at_ms, lips.since) = (ms, Instant::now());
        lips.started |= ms > 0;
    }
}

/// Without audio to analyse (`say` fallback), just move the mouth steadily.
pub fn babble() {
    let shapes = (0..3000)
        .map(|i| Viseme { open: 0.35 + 0.35 * (i as f32 * 0.7).sin(), wide: 0.0 })
        .collect();
    load(shapes);
    // Let the clock run freely for this one.
    if let Some(lips) = &mut pose().lips {
        lips.started = true;
    }
}

pub fn hush() {
    pose().lips = None;
}

fn snapshot() -> String {
    let pose = pose();
    let now = pose.lips.as_ref().filter(|l| l.started).map(|lips| (lips, lips.position_ms()));
    let shape = now.and_then(|(lips, ms)| lips.shapes.get((ms / STEP_MS) as usize));
    let state = match pose.state {
        State::Idle => "idle",
        State::Listening => "listening",
        State::Waiting => "waiting",
        State::YourTurnDone => "my turn",
        State::Thinking => "thinking",
        State::Speaking => "speaking",
    };
    // The whole clip is sent too, so the page can move the lips smoothly
    // between updates.
    let clip = now.map(|(lips, ms)| {
        let column = |f: fn(&Viseme) -> f32| {
            lips.shapes.iter().map(|v| (f(v) * 100.0).round() as i16).collect::<Vec<_>>()
        };
        json!({ "id": pose.clip, "at": ms, "step": STEP_MS,
                "open": column(|v| v.open), "wide": column(|v| v.wide) })
    });
    // null without a camera
    let you = pose.camera.then(|| match pose.you {
        Some((x, y, seen)) if seen.elapsed() < Duration::from_millis(1500) => {
            json!({ "here": true, "x": x, "y": y })
        }
        _ => json!({ "here": false }),
    });
    json!({
        "you": you,
        "clip": clip,
        "state": state, "feeling": pose.feeling.name(), "attention": pose.attention,
        "voice": if pose.voice == Voice::Male { "male" } else { "female" },
        "level": pose.level, "mouth": shape.map_or(0.0, |v| v.open),
        "muted": muted(),
    })
    .to_string()
}

/// A picture under `web/portrait`, nothing else.
fn asset(web: &Path, url: &str) -> Option<(&'static str, Vec<u8>)> {
    let relative = Path::new(url.strip_prefix('/')?);
    let plain = relative.components().all(|c| matches!(c, Component::Normal(_)));
    if !(relative.starts_with("portrait") && plain && relative.extension()? == "png") {
        return None;
    }
    Some(("image/png", std::fs::read(web.join(relative)).ok()?))
}

const HTML: &str = "text/html; charset=utf-8";

fn page(web: &Path, name: &str) -> Option<(&'static str, Vec<u8>)> {
    std::fs::read(web.join(name)).ok().map(|body| (HTML, body))
}

fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    // Read the whole request: closing with some unread would reset the connection.
    let mut request = Vec::new();
    let mut piece = [0; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 16_384 {
        let read = stream.read(&mut piece)?;
        if read == 0 {
            break;
        }
        request.extend_from_slice(&piece[..read]);
    }
    let request = String::from_utf8_lossy(&request);
    let url = request.split_whitespace().nth(1).unwrap_or("");
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
    let path = url.split('?').next().unwrap_or("");
    let found = match path {
        _ if !local(&request) => None,
        "/mute" if may_mute(&request) => {
            let muted = !MUTED.fetch_xor(true, Ordering::Relaxed);
            Some(("application/json", json!({ "muted": muted }).to_string().into_bytes()))
        }
        // The portrait if there is one, otherwise a drawn face.
        "/" if web.join("portrait/female.png").exists() => page(&web, "portrait.html"),
        "/" | "/2d" => Some((HTML, PAGE.as_bytes().to_vec())),
        "/state" => Some(("application/json", snapshot().into_bytes())),
        _ => asset(&web, path),
    };
    let (status, kind, body) = match found {
        Some((kind, body)) => ("200 OK", kind, body),
        None => ("404 Not Found", "text/plain", b"not found".to_vec()),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}

/// Starts the server and returns its address.
pub fn serve() -> std::io::Result<String> {
    // A fixed port lets an already open tab reconnect; any free one otherwise.
    let listener = TcpListener::bind("127.0.0.1:8765").or_else(|_| TcpListener::bind("127.0.0.1:0"))?;
    let url = format!("http://{}", listener.local_addr()?);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || answer(stream));
        }
    });
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_page_can_mute() {
        let ours = "POST /mute HTTP/1.1\r\nHost: 127.0.0.1:8765\r\nX-Muman: 1\r\n\r\n";
        assert!(may_mute(ours));
        for other in [
            ours.replace("POST", "GET"),
            ours.replace("X-Muman: 1\r\n", ""),
            ours.replace("127.0.0.1:8765", "evil.example:8765"),
            ours.replace("/mute ", "/state "),
        ] {
            assert!(!may_mute(&other), "{other}");
        }
    }

    #[test]
    fn serves_page_and_pose_only() {
        let url = serve().unwrap();
        let get = |path: &str| {
            let mut s = TcpStream::connect(url.trim_start_matches("http://")).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n", url.trim_start_matches("http://")).unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        assert!(get("/").contains("<title>muman</title>"));
        // no other page may frame ours and click the mute button for you
        assert!(get("/").contains("X-Frame-Options: DENY"));
        assert!(get("/2d").contains("<title>muman</title>"));
        assert!(get("/state").contains("\"state\":\"idle\""));
        let mut other = TcpStream::connect(url.trim_start_matches("http://")).unwrap();
        write!(other, "GET /state HTTP/1.1\r\nHost: evil.example:8765\r\n\r\n").unwrap();
        let mut refused = String::new();
        other.read_to_string(&mut refused).unwrap();
        assert!(refused.starts_with("HTTP/1.1 404"), "{refused}");
        for outside in ["/../Cargo.toml", "/portrait/../../Cargo.toml", "/portrait//etc/hosts", "/face.rs", "/portrait.html"] {
            assert!(get(outside).starts_with("HTTP/1.1 404"), "{outside}");
        }
    }
}
