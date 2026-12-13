//! Decides what is going on in the conversation. No audio or graphics here.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nobody is talking.
    Idle,
    /// You are speaking.
    Listening,
    /// You stopped, but may only be thinking.
    Waiting,
    /// You seem finished.
    YourTurnDone,
    /// Working out what you said and what to answer.
    Thinking,
    /// muman is talking. It does not listen yet (phase 3).
    Speaking,
}

pub struct Mind {
    pub state: State,
    silence_ms: u32,
    voice_ms: u32,
    held: bool,
    /// Whether you can cut in while muman is replying.
    interruptible: bool,
    /// 0..1, how engaged muman is. Rises with speech and fades slowly.
    pub attention: f32,
}

impl Mind {
    const TURN_END_MS: u32 = 800;
    const FORGET_MS: u32 = 5000;
    /// Continuous voice needed to cut in, so a cough or "mm" does not.
    const BARGE_IN_MS: u32 = 300;

    pub fn new(interruptible: bool) -> Self {
        Self {
            state: State::Idle,
            silence_ms: 0,
            voice_ms: 0,
            held: false,
            interruptible,
            attention: 0.0,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Thinking | State::Speaking)
    }

    pub fn thinking(&mut self) {
        self.held = false;
        self.voice_ms = 0;
        self.state = State::Thinking;
    }

    pub fn speaking(&mut self) {
        self.held = false;
        self.state = State::Speaking;
    }

    /// You were mid-sentence: show patience instead of replying.
    pub fn waiting(&mut self) {
        self.state = State::Waiting;
        // Stays here until you speak; the brain decides when to stop waiting.
        self.silence_ms = u32::MAX / 2;
        self.held = true;
    }

    pub fn finished(&mut self) {
        self.state = State::Idle;
        self.silence_ms = 0;
    }

    /// Muted: whatever you were saying is dropped. A reply in progress carries on.
    pub fn deafen(&mut self) {
        (self.voice_ms, self.attention) = (0, 0.0);
        if !self.busy() {
            self.held = false;
            self.finished();
        }
    }

    /// Returns true if you just interrupted a reply.
    pub fn tick(&mut self, voice: bool, dt_ms: u32) -> bool {
        let mut interrupted = false;
        if self.busy() {
            self.voice_ms = if voice { self.voice_ms + dt_ms } else { 0 };
            if !self.interruptible || self.voice_ms < Self::BARGE_IN_MS {
                return false;
            }
            interrupted = true;
        }
        let (target, rate) = if voice { (1.0, 0.008) } else { (0.0, 0.0003) };
        self.attention += (target - self.attention) * (rate * dt_ms as f32).min(1.0);

        if voice {
            self.held = false;
            self.silence_ms = 0;
            self.state = State::Listening;
            return interrupted;
        }
        self.silence_ms = self.silence_ms.saturating_add(dt_ms);
        self.state = match self.state {
            State::Listening => State::Waiting,
            State::Waiting if self.held => State::Waiting,
            State::Waiting if self.silence_ms >= Self::TURN_END_MS => State::YourTurnDone,
            State::YourTurnDone if self.silence_ms >= Self::FORGET_MS => State::Idle,
            same => same,
        };
        interrupted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mind: &mut Mind, voice: bool, ms: u32) -> State {
        for _ in 0..ms / 20 {
            mind.tick(voice, 20);
        }
        mind.state
    }

    #[test]
    fn a_thinking_pause_does_not_end_the_turn() {
        let mut mind = Mind::new(true);
        assert_eq!(run(&mut mind, true, 1000), State::Listening);
        assert_eq!(run(&mut mind, false, 600), State::Waiting);
        assert_eq!(run(&mut mind, true, 200), State::Listening);
    }

    #[test]
    fn long_silence_ends_the_turn_then_goes_idle() {
        let mut mind = Mind::new(true);
        run(&mut mind, true, 1000);
        assert_eq!(run(&mut mind, false, 900), State::YourTurnDone);
        assert_eq!(run(&mut mind, false, 4400), State::Idle);
    }

    #[test]
    fn sustained_voice_interrupts_but_a_blip_does_not() {
        let mut mind = Mind::new(true);
        mind.speaking();
        run(&mut mind, true, 200);
        assert_eq!(run(&mut mind, false, 100), State::Speaking);
        let cuts = (0..20).filter(|_| mind.tick(true, 20)).count();
        assert_eq!((cuts, mind.state), (1, State::Listening));
    }

    #[test]
    fn ignores_sound_while_replying_on_speakers() {
        let mut mind = Mind::new(false);
        mind.thinking();
        assert_eq!(run(&mut mind, true, 500), State::Thinking);
        mind.speaking();
        assert_eq!(run(&mut mind, true, 500), State::Speaking);
        mind.finished();
        assert_eq!(run(&mut mind, true, 100), State::Listening);
    }

    #[test]
    fn waits_for_the_rest_without_ending_the_turn_again() {
        let mut mind = Mind::new(true);
        mind.thinking();
        mind.waiting();
        assert_eq!(run(&mut mind, false, 10_000), State::Waiting);
        assert_eq!(run(&mut mind, true, 500), State::Listening);
        assert_eq!(run(&mut mind, false, 1300), State::YourTurnDone);
    }

    #[test]
    fn muting_drops_your_turn_but_not_the_reply() {
        let mut mind = Mind::new(true);
        run(&mut mind, true, 1000);
        mind.deafen();
        assert_eq!(run(&mut mind, false, 2000), State::Idle);
        mind.speaking();
        mind.deafen();
        assert_eq!(mind.state, State::Speaking);
    }

    #[test]
    fn silence_alone_stays_idle() {
        assert_eq!(run(&mut Mind::new(true), false, 10_000), State::Idle);
    }
}
