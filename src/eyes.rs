//! The camera, only with `--camera`: a small Swift helper reports where your
//! face is. Pictures never leave that helper and are not saved.

use std::io::{self, BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread;

use crate::{face, helper};

/// Builds the helper if needed and starts watching. Keep the returned process:
/// the helper quits when it is dropped or muman ends.
pub fn open() -> io::Result<Child> {
    let program = helper::build("see")?;
    let mut child = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let lines = BufReader::new(child.stdout.take().expect("stdout is piped")).lines();
    face::camera(true);
    thread::spawn(move || {
        for line in lines.map_while(Result::ok) {
            face::see(position(&line));
        }
        face::camera(false);
    });
    Ok(child)
}

fn position(line: &str) -> Option<(f32, f32)> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    Some((value["x"].as_f64()? as f32, value["y"].as_f64()? as f32))
}

#[derive(Debug, PartialEq)]
pub enum Change {
    /// You appeared: for the first time, or `back` after a real absence.
    Arrived { back: bool },
    Left,
}

/// Turns "in view or not" into arriving and leaving. Looking down or turning
/// away for a moment is neither.
#[derive(Default)]
pub struct Presence {
    here: bool,
    met: bool,
    unseen_ms: u32,
}

impl Presence {
    const LEFT_MS: u32 = 3000;
    /// Gone at least this long before you are greeted again.
    const GREET_AGAIN_MS: u32 = 30_000;

    pub fn update(&mut self, seen: bool, dt_ms: u32) -> Option<Change> {
        if !seen {
            self.unseen_ms = self.unseen_ms.saturating_add(dt_ms);
            let left = self.here && self.unseen_ms >= Self::LEFT_MS;
            self.here &= !left;
            return left.then_some(Change::Left);
        }
        let away = std::mem::take(&mut self.unseen_ms);
        if std::mem::replace(&mut self.here, true) {
            return None;
        }
        let back = std::mem::replace(&mut self.met, true);
        (!back || away >= Self::GREET_AGAIN_MS).then_some(Change::Arrived { back })
    }
}

#[cfg(test)]
mod tests {
    use super::{Change, Presence};

    #[test]
    fn greets_arrivals_not_glances_away() {
        let mut you = Presence::default();
        assert_eq!(you.update(false, 5000), None); // never there, so never left
        assert_eq!(you.update(true, 20), Some(Change::Arrived { back: false }));
        assert_eq!(you.update(false, 2000), None); // looked down
        assert_eq!(you.update(true, 20), None);
        assert_eq!(you.update(false, 4000), Some(Change::Left));
        assert_eq!(you.update(true, 20), None); // back too soon to greet
        you.update(false, 40_000);
        assert_eq!(you.update(true, 20), Some(Change::Arrived { back: true }));
    }

    #[test]
    fn reads_the_helper() {
        assert_eq!(super::position(r#"{"x":0.25,"y":0.5}"#), Some((0.25, 0.5)));
        assert_eq!(super::position("{}"), None);
    }
}
