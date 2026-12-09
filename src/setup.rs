//! First-run checks: is Ollama there and running, is a model downloaded, and
//! is the rest in place? Offers to fix what it can, and says how to fix the rest.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{stt, thought};

pub const OLLAMA_DOWNLOAD: &str = "https://ollama.com/download";
const WHISPER_MODEL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en.bin";
const WHISPER_DOWNLOAD: &str = "https://github.com/ggml-org/whisper.cpp";

/// Models muman has been tried with, best first, and their download size.
const MODELS: [(&str, f32); 2] = [("llama3.2:3b", 2.0), ("llama3.2:1b", 1.3)];

/// The model to suggest for a Mac with this much memory. 3B needs roughly
/// 3 GB to run, so smaller machines get the 1B one.
pub fn recommend(ram_gib: u64) -> (&'static str, f32) {
    if ram_gib < 8 { MODELS[1] } else { MODELS[0] }
}

fn say(line: &str) {
    eprintln!("  {line}");
}

fn ask(question: &str) -> bool {
    if !io::stdin().is_terminal() {
        return false;
    }
    eprint!("  {question} [Y/n] ");
    let _ = io::stderr().flush();
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer).is_ok()
        && matches!(answer.trim().to_lowercase().as_str(), "" | "y" | "yes")
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn memory_gib() -> u64 {
    let bytes = output("sysctl", &["-n", "hw.memsize"]).and_then(|s| s.trim().parse::<u64>().ok());
    bytes.map_or(8, |b| b >> 30)
}

fn free_gib() -> Option<f32> {
    let root = env!("CARGO_MANIFEST_DIR");
    let table = output("df", &["-k", root])?;
    let kilobytes: f32 = table.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()?;
    Some(kilobytes / 1024.0 / 1024.0)
}

fn find(program: &str, extra: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.into_iter()
        .map(|d| d.join(program))
        .chain(extra.iter().map(PathBuf::from))
        .find(|p| p.is_file())
}

fn ollama_models() -> Option<Vec<String>> {
    let reply: serde_json::Value =
        ureq::get("http://127.0.0.1:11434/api/tags").call().ok()?.body_mut().read_json().ok()?;
    let names = reply["models"].as_array()?.iter().filter_map(|m| m["name"].as_str());
    Some(names.map(str::to_string).collect())
}

fn has(models: &[String], wanted: &str) -> bool {
    models.iter().any(|m| m == wanted || m.strip_suffix(":latest") == Some(wanted))
}

/// Makes sure Ollama is answering, starting it if it is installed but off.
fn ollama_running(program: &Path) -> Result<Vec<String>, String> {
    if let Some(models) = ollama_models() {
        return Ok(models);
    }
    say("Ollama is installed but not running. Starting it...");
    let app = Path::new("/Applications/Ollama.app");
    let started = if app.exists() {
        Command::new("open").args(["-a", "Ollama"]).status().is_ok_and(|s| s.success())
    } else {
        Command::new(program).arg("serve").stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok()
    };
    let deadline = Instant::now() + Duration::from_secs(25);
    while started && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
        if let Some(models) = ollama_models() {
            return Ok(models);
        }
    }
    Err("Ollama did not start. Open the Ollama app (or run `ollama serve`), then start muman again.".into())
}

/// Picks the model to talk with, offering to download the right one.
fn choose_model(ollama: &Path, installed: &[String], ram: u64) -> Result<String, String> {
    if let Ok(name) = std::env::var("MUMAN_MODEL") {
        if has(installed, &name) {
            return Ok(name);
        }
        return download(ollama, &name, None);
    }
    let (best, size) = recommend(ram);
    if has(installed, best) {
        return Ok(best.to_string());
    }
    // A model muman knows is already there: use it, rather than make you wait.
    if let Some((name, _)) = MODELS.iter().find(|(m, _)| has(installed, m)) {
        say(&format!("Using {name}. For this Mac ({ram} GB), {best} would answer better: `ollama pull {best}`."));
        return Ok(name.to_string());
    }
    say(&format!("This Mac has {ram} GB of memory, so the model for you is {best} (about {size} GB to download)."));
    download(ollama, best, Some(size))
}

fn download(ollama: &Path, name: &str, size: Option<f32>) -> Result<String, String> {
    if let (Some(size), Some(free)) = (size, free_gib()) {
        if free < size * 1.3 {
            return Err(format!("Not enough disk space: {name} needs about {size} GB and {free:.1} GB is free."));
        }
    }
    say(&format!("{name} is not downloaded yet."));
    if !ask(&format!("Download {name} now?")) {
        return Err(format!("Then run `ollama pull {name}` yourself, and start muman again."));
    }
    let done = Command::new(ollama).args(["pull", name]).status();
    if done.is_ok_and(|s| s.success()) {
        Ok(name.to_string())
    } else {
        Err(format!("Downloading {name} failed. Check your internet and run `ollama pull {name}`."))
    }
}

/// The speech-to-text model, downloaded here if you agree (about 470 MB).
fn speech_model() -> Result<(), String> {
    if find("whisper-cli", &[]).is_none() {
        return Err(format!("whisper-cli is missing. Install it with `brew install whisper-cpp` ({WHISPER_DOWNLOAD})."));
    }
    let model = stt::model();
    if model.exists() {
        return Ok(());
    }
    say(&format!("The speech recognition model is missing: {}", model.display()));
    if !ask("Download it now (about 470 MB)?") {
        return Err(format!("Download {WHISPER_MODEL} into the models folder, then start muman again."));
    }
    std::fs::create_dir_all(model.parent().expect("has a parent")).map_err(|e| e.to_string())?;
    let partial = model.with_extension("part");
    let done = Command::new("curl").args(["-L", "--fail", "--progress-bar", "-o"]).arg(&partial).arg(WHISPER_MODEL).status();
    if done.is_ok_and(|s| s.success()) && std::fs::rename(&partial, &model).is_ok() {
        Ok(())
    } else {
        let _ = std::fs::remove_file(&partial);
        Err("The download failed. Check your internet and start muman again.".into())
    }
}

/// The neural voice is optional: without it the Mac's own voice is used.
fn voice_note() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let ready = root.join(".venv/bin/python").exists() && root.join("models/kokoro/voices-v1.0.bin").exists();
    if !ready {
        say("Natural voice not set up, so the Mac's own voice will be used. See the README to add it.");
    }
}

/// Runs every check. Returns the model to use, or what to do next.
pub fn run() -> Result<String, String> {
    let ram = memory_gib();
    let Some(ollama) = find("ollama", &["/Applications/Ollama.app/Contents/Resources/ollama"]) else {
        eprintln!("\nmuman needs Ollama, which runs the language model on your Mac. It is not installed yet.");
        say(&format!("1. Install it from {OLLAMA_DOWNLOAD} (or `brew install ollama`), and open it once."));
        say("2. Start muman again. It will then download a model suited to this Mac.");
        return Err("Ollama is not installed.".into());
    };
    let installed = ollama_running(&ollama)?;
    let model = choose_model(&ollama, &installed, ram)?;
    speech_model()?;
    voice_note();
    eprintln!("muman is ready: model {model}, {ram} GB memory.");
    Ok(model)
}

pub fn use_model(name: String) {
    thought::set_model(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_follows_memory() {
        assert_eq!(recommend(4).0, "llama3.2:1b");
        assert_eq!(recommend(8).0, "llama3.2:3b");
        assert_eq!(recommend(32).0, "llama3.2:3b");
    }

    #[test]
    fn finds_models_with_or_without_latest() {
        let installed = vec!["llama3.2:3b".to_string(), "qwen3:latest".to_string()];
        assert!(has(&installed, "llama3.2:3b") && has(&installed, "qwen3"));
        assert!(!has(&installed, "llama3.2:1b"));
    }
}
