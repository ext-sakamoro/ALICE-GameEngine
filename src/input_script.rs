//! Scripted input: a text file of input events by frame, replayed into an [`InputState`], and a
//! recorder that writes the same file from live input.
//!
//! One event per line, `<frame> <event>`, a newline after every line:
//!
//! ```text
//! 0 key-down Enter
//! 0 move 10 20.5
//! 2 key-up Enter
//! 2 button-down Left
//! 3 button-up Left
//! 3 scroll -1.25
//! ```
//!
//! Events: `key-down <Key>`, `key-up <Key>`, `button-down <MouseButton>`,
//! `button-up <MouseButton>`, `move <x> <y>` (the pointer's position), `scroll <delta>`. Names
//! are those of [`Key`] and [`MouseButton`]. A frame never goes back; events of one frame apply
//! in file order. Each number is written one way: frames without a leading `0` or a sign, and
//! coordinates in Rust's shortest form for an `f32` (finite only). So a script read and written
//! again is the same bytes.
//!
//! ```rust
//! use alice_game_engine::input::{InputState, Key};
//! use alice_game_engine::input_script::{InputScript, Replayer};
//!
//! let script = InputScript::parse("0 key-down Enter\n1 key-up Enter\n").unwrap();
//! let mut input = InputState::new();
//! let mut replay = Replayer::new(script);
//! replay.step(&mut input); // frame 0
//! assert!(input.is_key_just_pressed(Key::Enter));
//! replay.step(&mut input); // frame 1
//! assert!(input.is_key_just_released(Key::Enter));
//! assert!(replay.finished());
//! ```

use std::fmt::{self, Write as _};

use crate::input::{InputState, Key, MouseButton};
use crate::math::Vec2;

/// Every [`Key`], in the order of its declaration.
pub const KEYS: [Key; 64] = {
    use Key::{
        Backspace, Delete, Down, Enter, Escape, LAlt, LCtrl, LShift, Left, Num0, Num1, Num2, Num3,
        Num4, Num5, Num6, Num7, Num8, Num9, RAlt, RCtrl, RShift, Right, Space, Tab, Up, A, B, C, D,
        E, F, F1, F10, F11, F12, F2, F3, F4, F5, F6, F7, F8, F9, G, H, I, J, K, L, M, N, O, P, Q,
        R, S, T, U, V, W, X, Y, Z,
    };
    [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z, Num0, Num1,
        Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Space, Enter, Escape, Tab, Backspace,
        Delete, Left, Right, Up, Down, LShift, RShift, LCtrl, RCtrl, LAlt, RAlt, F1, F2, F3, F4,
        F5, F6, F7, F8, F9, F10, F11, F12,
    ]
};

const BUTTONS: [MouseButton; 3] = [MouseButton::Left, MouseButton::Right, MouseButton::Middle];

/// One input event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputEvent {
    KeyDown(Key),
    KeyUp(Key),
    ButtonDown(MouseButton),
    ButtonUp(MouseButton),
    /// The pointer is now at `(x, y)`; the frame's movement is the difference from where it was.
    Move {
        x: f32,
        y: f32,
    },
    Scroll(f32),
}

impl InputEvent {
    /// Applies the event to `input`, as a window's event loop would.
    pub fn apply(self, input: &mut InputState) {
        match self {
            Self::KeyDown(k) => input.key_press(k),
            Self::KeyUp(k) => input.key_release(k),
            Self::ButtonDown(b) => input.mouse_button_press(b),
            Self::ButtonUp(b) => input.mouse_button_release(b),
            Self::Move { x, y } => {
                let to = Vec2::new(x, y);
                let delta = to - input.mouse_position();
                input.mouse_move(to, delta);
            }
            Self::Scroll(d) => input.mouse_scroll_event(d),
        }
    }
}

/// An event and the frame it happens in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScriptEvent {
    pub frame: u64,
    pub event: InputEvent,
}

/// Why a script was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptError {
    /// Line `line` (from 1) cannot be read.
    Line { line: usize, why: &'static str },
    /// Line `line` names a frame before the previous line's.
    FrameBack {
        line: usize,
        frame: u64,
        previous: u64,
    },
    /// No events.
    Empty,
    /// [`Recorder::record`] before the first [`Recorder::begin`]: the event has no frame.
    NotBegun,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Line { line, why } => write!(f, "line {line}: {why}"),
            Self::FrameBack {
                line,
                frame,
                previous,
            } => write!(
                f,
                "line {line}: frame {frame} comes before the previous line's frame {previous}"
            ),
            Self::Empty => write!(f, "the script has no events"),
            Self::NotBegun => write!(f, "an event was recorded before the first frame began"),
        }
    }
}

impl std::error::Error for ScriptError {}

/// A list of events by frame, frames never going back, at least one event.
#[derive(Debug, Clone, PartialEq)]
pub struct InputScript {
    events: Vec<ScriptEvent>,
}

fn frame_of(word: &str) -> Result<u64, &'static str> {
    let n: u64 = word
        .parse()
        .map_err(|_| "the frame is not a whole number")?;
    if n.to_string() != word {
        return Err("the frame is not written in its one form (no leading 0, no sign)");
    }
    Ok(n)
}

fn number_of(word: &str) -> Result<f32, &'static str> {
    let v: f32 = word.parse().map_err(|_| "not a number")?;
    if !v.is_finite() {
        return Err("the number is not finite");
    }
    if v.to_string() != word {
        return Err("the number is not written in its shortest form");
    }
    Ok(v)
}

fn key_of(word: &str) -> Result<Key, &'static str> {
    KEYS.iter()
        .copied()
        .find(|k| format!("{k:?}") == word)
        .ok_or("no such key")
}

fn button_of(word: &str) -> Result<MouseButton, &'static str> {
    BUTTONS
        .iter()
        .copied()
        .find(|b| format!("{b:?}") == word)
        .ok_or("no such mouse button")
}

fn one<'a>(words: &[&'a str]) -> Result<&'a str, &'static str> {
    match words {
        [x] => Ok(x),
        [] => Err("the event's value is missing"),
        _ => Err("too many words"),
    }
}

fn event_of(words: &[&str]) -> Result<InputEvent, &'static str> {
    let (name, rest) = words.split_first().ok_or("the event is missing")?;
    match *name {
        "key-down" => Ok(InputEvent::KeyDown(key_of(one(rest)?)?)),
        "key-up" => Ok(InputEvent::KeyUp(key_of(one(rest)?)?)),
        "button-down" => Ok(InputEvent::ButtonDown(button_of(one(rest)?)?)),
        "button-up" => Ok(InputEvent::ButtonUp(button_of(one(rest)?)?)),
        "scroll" => Ok(InputEvent::Scroll(number_of(one(rest)?)?)),
        "move" => match rest {
            [x, y] => Ok(InputEvent::Move {
                x: number_of(x)?,
                y: number_of(y)?,
            }),
            [] | [_] => Err("move needs x and y"),
            _ => Err("too many words"),
        },
        _ => Err("no such event"),
    }
}

impl InputScript {
    /// Reads a script.
    ///
    /// # Errors
    /// [`ScriptError::Line`] for a line that cannot be read (including an empty line and a
    /// last line without its newline), [`ScriptError::FrameBack`], [`ScriptError::Empty`].
    pub fn parse(text: &str) -> Result<Self, ScriptError> {
        let mut events = Vec::new();
        let mut previous = 0;
        let mut rest = text;
        let mut line = 0;
        while !rest.is_empty() {
            line += 1;
            let bad = |why| ScriptError::Line { line, why };
            let Some(end) = rest.find('\n') else {
                return Err(bad("the last line has no newline"));
            };
            let body = &rest[..end];
            rest = &rest[end + 1..];
            if body.is_empty() {
                return Err(bad("an empty line"));
            }
            // two spaces in a row, or one at an end, leave an empty word that no part reads
            let words: Vec<&str> = body.split(' ').collect();
            let frame = frame_of(words[0]).map_err(bad)?;
            if frame < previous {
                return Err(ScriptError::FrameBack {
                    line,
                    frame,
                    previous,
                });
            }
            let event = event_of(&words[1..]).map_err(bad)?;
            events.push(ScriptEvent { frame, event });
            previous = frame;
        }
        if events.is_empty() {
            return Err(ScriptError::Empty);
        }
        Ok(Self { events })
    }

    /// The script as text, in the form [`InputScript::parse`] reads.
    #[must_use]
    pub fn write(&self) -> String {
        let mut out = String::new();
        for e in &self.events {
            let _ = write!(out, "{} ", e.frame);
            let _ = match e.event {
                InputEvent::KeyDown(k) => writeln!(out, "key-down {k:?}"),
                InputEvent::KeyUp(k) => writeln!(out, "key-up {k:?}"),
                InputEvent::ButtonDown(b) => writeln!(out, "button-down {b:?}"),
                InputEvent::ButtonUp(b) => writeln!(out, "button-up {b:?}"),
                InputEvent::Move { x, y } => writeln!(out, "move {x} {y}"),
                InputEvent::Scroll(d) => writeln!(out, "scroll {d}"),
            };
        }
        out
    }

    #[must_use]
    pub fn events(&self) -> &[ScriptEvent] {
        &self.events
    }

    /// The frame of the last event.
    #[must_use]
    pub fn last_frame(&self) -> u64 {
        self.events.last().map_or(0, |e| e.frame)
    }
}

/// Plays a script into an [`InputState`], one frame per [`Replayer::step`].
#[derive(Debug, Clone)]
pub struct Replayer {
    script: InputScript,
    next: usize,
    frame: u64,
}

impl Replayer {
    #[must_use]
    pub const fn new(script: InputScript) -> Self {
        Self {
            script,
            next: 0,
            frame: 0,
        }
    }

    /// Starts the next frame on `input` (clearing what lasts one frame) and applies that
    /// frame's events. Returns the frame's number, from 0.
    pub fn step(&mut self, input: &mut InputState) -> u64 {
        input.begin_frame();
        let now = self.frame;
        while let Some(e) = self.script.events.get(self.next) {
            if e.frame != now {
                break;
            }
            e.event.apply(input);
            self.next += 1;
        }
        self.frame += 1;
        now
    }

    /// True once every frame up to the last event's has been stepped.
    #[must_use]
    pub const fn finished(&self) -> bool {
        self.next == self.script.events.len()
    }
}

/// Records live input into a script. Call [`Recorder::begin`] at the start of every frame, in
/// place of [`InputState::begin_frame`], and [`Recorder::record`] for each event.
#[derive(Debug, Clone, Default)]
pub struct Recorder {
    events: Vec<ScriptEvent>,
    frame: Option<u64>,
}

impl Recorder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts the next frame (the first is frame 0).
    pub fn begin(&mut self, input: &mut InputState) {
        input.begin_frame();
        self.frame = Some(self.frame.map_or(0, |f| f + 1));
    }

    /// Applies `event` to `input` and keeps it for the frame begun last.
    ///
    /// # Errors
    /// [`ScriptError::NotBegun`] before the first [`Recorder::begin`]; neither `input` nor the
    /// recording changes. (A replay starts every frame, frame 0 included, by clearing what lasts
    /// one frame, so an event kept from before that would replay to a different state.)
    pub fn record(&mut self, input: &mut InputState, event: InputEvent) -> Result<(), ScriptError> {
        let frame = self.frame.ok_or(ScriptError::NotBegun)?;
        event.apply(input);
        self.events.push(ScriptEvent { frame, event });
        Ok(())
    }

    /// The recorded script.
    ///
    /// # Errors
    /// [`ScriptError::Empty`] when nothing was recorded.
    pub fn finish(self) -> Result<InputScript, ScriptError> {
        if self.events.is_empty() {
            return Err(ScriptError::Empty);
        }
        Ok(InputScript {
            events: self.events,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::KEYS;
    use crate::input::Key;

    /// The place of `key` in [`KEYS`]. The match has no wildcard, so a new key does not compile
    /// until it is placed here and in [`KEYS`].
    pub(super) const fn key_place(key: Key) -> usize {
        use Key::{
            Backspace, Delete, Down, Enter, Escape, LAlt, LCtrl, LShift, Left, Num0, Num1, Num2,
            Num3, Num4, Num5, Num6, Num7, Num8, Num9, RAlt, RCtrl, RShift, Right, Space, Tab, Up,
            A, B, C, D, E, F, F1, F10, F11, F12, F2, F3, F4, F5, F6, F7, F8, F9, G, H, I, J, K, L,
            M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
        };
        match key {
            A => 0,
            B => 1,
            C => 2,
            D => 3,
            E => 4,
            F => 5,
            G => 6,
            H => 7,
            I => 8,
            J => 9,
            K => 10,
            L => 11,
            M => 12,
            N => 13,
            O => 14,
            P => 15,
            Q => 16,
            R => 17,
            S => 18,
            T => 19,
            U => 20,
            V => 21,
            W => 22,
            X => 23,
            Y => 24,
            Z => 25,
            Num0 => 26,
            Num1 => 27,
            Num2 => 28,
            Num3 => 29,
            Num4 => 30,
            Num5 => 31,
            Num6 => 32,
            Num7 => 33,
            Num8 => 34,
            Num9 => 35,
            Space => 36,
            Enter => 37,
            Escape => 38,
            Tab => 39,
            Backspace => 40,
            Delete => 41,
            Left => 42,
            Right => 43,
            Up => 44,
            Down => 45,
            LShift => 46,
            RShift => 47,
            LCtrl => 48,
            RCtrl => 49,
            LAlt => 50,
            RAlt => 51,
            F1 => 52,
            F2 => 53,
            F3 => 54,
            F4 => 55,
            F5 => 56,
            F6 => 57,
            F7 => 58,
            F8 => 59,
            F9 => 60,
            F10 => 61,
            F11 => 62,
            F12 => 63,
        }
    }

    #[test]
    fn every_key_has_its_own_place() {
        for (i, k) in KEYS.iter().enumerate() {
            assert_eq!(key_place(*k), i, "{k:?}");
        }
    }
}
