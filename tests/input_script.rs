//! Scripted input: the text form, its errors, and record → replay giving the same input state
//! frame by frame. Expected values come from the format's rules (one event per line, frames
//! that never go back, numbers written one way, a newline after every line), not from the code.

use alice_game_engine::input::{InputState, Key, MouseButton};
use alice_game_engine::input_script::{
    InputEvent, InputScript, Recorder, Replayer, ScriptError, ScriptEvent,
};
use alice_game_engine::math::Vec2;
use std::fmt::Write as _;

const SAMPLE: &str = "\
0 key-down Enter
0 move 10 20.5
2 key-up Enter
2 button-down Left
3 button-up Left
3 scroll -1.25
3 key-down Num7
";

#[test]
fn a_script_reads_back_to_the_same_bytes() {
    let s = InputScript::parse(SAMPLE).expect("reads");
    assert_eq!(s.events().len(), 7);
    assert_eq!(s.write(), SAMPLE);
    assert_eq!(s.last_frame(), 3);
    assert_eq!(
        s.events()[1],
        ScriptEvent {
            frame: 0,
            event: InputEvent::Move { x: 10.0, y: 20.5 }
        }
    );
    assert_eq!(s.events()[4].event, InputEvent::ButtonUp(MouseButton::Left));
}

#[test]
fn every_key_and_button_has_a_name_that_reads_back() {
    let keys = alice_game_engine::input_script::KEYS;
    assert_eq!(
        keys.len(),
        64,
        "A-Z, 0-9, 10 editing and arrow keys, 6 modifiers, F1-F12"
    );
    let mut text = String::new();
    for k in keys {
        let _ = writeln!(text, "0 key-down {k:?}");
    }
    for b in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let _ = writeln!(text, "1 button-down {b:?}");
    }
    let s = InputScript::parse(&text).expect("reads");
    assert_eq!(s.write(), text);
    let read: Vec<Key> = s
        .events()
        .iter()
        .filter_map(|e| match e.event {
            InputEvent::KeyDown(k) => Some(k),
            _ => None,
        })
        .collect();
    assert_eq!(read, keys.to_vec());
}

fn line_of(text: &str) -> (usize, &'static str) {
    match InputScript::parse(text) {
        Err(ScriptError::Line { line, why }) => (line, why),
        other => panic!("expected a line error for {text:?}, got {other:?}"),
    }
}

#[test]
fn an_unreadable_line_is_refused_with_its_number() {
    // each case: the bad line is the third
    let head = "0 key-down A\n1 key-up A\n";
    for bad in [
        "2 key-down Kanji\n",    // no such key
        "2 button-down Left2\n", // no such button
        "2 jump A\n",            // no such event
        "2 key-down\n",          // missing the key
        "2 key-down A B\n",      // one word too many
        "02 key-down A\n",       // a leading 0
        "+2 key-down A\n",       // a sign on the frame
        "x key-down A\n",        // not a number
        "2 move 1.50 2\n",       // not the shortest form
        "2 move 1 NaN\n",        // not finite
        "2 scroll inf\n",        // not finite
        "2  key-down A\n",       // two spaces
        "2 key-down A \n",       // a space at the end
        "\n",                    // an empty line
        "2 key-down A",          // no newline at the end
    ] {
        let (line, why) = line_of(&format!("{head}{bad}"));
        assert_eq!(line, 3, "{bad:?}: {why}");
    }
}

#[test]
fn a_frame_going_back_is_refused() {
    match InputScript::parse("0 key-down A\n5 key-up A\n4 key-down B\n") {
        Err(ScriptError::FrameBack {
            line: 3,
            frame: 4,
            previous: 5,
        }) => {}
        other => panic!("{other:?}"),
    }
    // the same frame twice is not going back
    assert!(InputScript::parse("5 key-down A\n5 key-down B\n").is_ok());
}

#[test]
fn an_empty_script_is_refused() {
    assert_eq!(InputScript::parse(""), Err(ScriptError::Empty));
    assert_eq!(Recorder::new().finish(), Err(ScriptError::Empty));
}

#[test]
fn errors_say_where() {
    let e = InputScript::parse("0 key-down A\n0 key-down Kanji\n").unwrap_err();
    assert!(e.to_string().contains("line 2"), "{e}");
}

/// What a frame's input state shows, by every query the state answers.
fn seen(i: &InputState) -> String {
    let mut s = String::new();
    for k in alice_game_engine::input_script::KEYS {
        let flags = (
            i.is_key_down(k),
            i.is_key_just_pressed(k),
            i.is_key_just_released(k),
        );
        if flags != (false, false, false) {
            let _ = write!(s, "{k:?}{flags:?} ");
        }
    }
    for b in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let flags = (i.is_mouse_down(b), i.is_mouse_just_pressed(b));
        if flags != (false, false) {
            let _ = write!(s, "{b:?}{flags:?} ");
        }
    }
    let (p, d) = (i.mouse_position(), i.mouse_delta());
    let _ = write!(
        s,
        "at {:?},{:?} moved {:?},{:?} scroll {:?}",
        p.0.x,
        p.0.y,
        d.0.x,
        d.0.y,
        i.mouse_scroll()
    );
    s
}

/// A short session: which events happen in which frame (frame 2 and 5 have none).
fn session() -> Vec<Vec<InputEvent>> {
    use InputEvent::{ButtonDown, ButtonUp, KeyDown, KeyUp, Move, Scroll};
    vec![
        vec![KeyDown(Key::Down), Move { x: 4.0, y: 8.0 }],
        vec![KeyUp(Key::Down), KeyDown(Key::Space)],
        vec![],
        vec![
            Move { x: 100.25, y: 3.0 },
            ButtonDown(MouseButton::Left),
            Scroll(0.5),
        ],
        vec![
            ButtonUp(MouseButton::Left),
            Scroll(-2.0),
            Scroll(1.0),
            KeyUp(Key::Space),
        ],
        vec![],
        vec![KeyDown(Key::Enter), Move { x: -7.5, y: 0.0 }],
    ]
}

#[test]
fn a_recorded_session_replays_to_the_same_state_every_frame() {
    let mut live = InputState::new();
    let mut rec = Recorder::new();
    let mut shown = Vec::new();
    for frame in session() {
        rec.begin(&mut live);
        for e in frame {
            rec.record(&mut live, e).expect("a frame has begun");
        }
        shown.push(seen(&live));
    }
    let script = rec.finish().expect("events were recorded");
    let text = script.write();
    let back = InputScript::parse(&text).expect("reads");
    assert_eq!(back.write(), text);

    let mut again = InputState::new();
    let mut play = Replayer::new(back);
    let mut compared = 0;
    for (f, want) in shown.iter().enumerate() {
        assert!(!play.finished(), "frame {f}");
        assert_eq!(play.step(&mut again), f as u64);
        assert_eq!(&seen(&again), want, "frame {f}");
        compared += 1;
    }
    assert!(play.finished());
    assert_eq!(compared, 7);
    // the states compared are not all alike (the comparison can tell frames apart)
    let distinct: std::collections::BTreeSet<_> = shown.iter().collect();
    assert!(distinct.len() >= 6, "{shown:?}");
}

#[test]
fn replay_sets_what_the_script_says() {
    let mut i = InputState::new();
    let mut p = Replayer::new(InputScript::parse(SAMPLE).expect("reads"));
    p.step(&mut i); // frame 0
    assert!(i.is_key_just_pressed(Key::Enter));
    assert_eq!(i.mouse_position(), Vec2::new(10.0, 20.5));
    assert_eq!(i.mouse_delta(), Vec2::new(10.0, 20.5));
    p.step(&mut i); // frame 1: no events, the press is no longer new
    assert!(i.is_key_down(Key::Enter) && !i.is_key_just_pressed(Key::Enter));
    assert_eq!(i.mouse_delta(), Vec2::ZERO);
    p.step(&mut i); // frame 2
    assert!(i.is_key_just_released(Key::Enter) && i.is_mouse_just_pressed(MouseButton::Left));
    p.step(&mut i); // frame 3
    assert!(!i.is_mouse_down(MouseButton::Left));
    assert!((i.mouse_scroll() - -1.25).abs() < f32::EPSILON);
    assert!(i.is_key_just_pressed(Key::Num7));
    assert!(p.finished());
    // past the end: only the frame's own clearing happens
    assert_eq!(p.step(&mut i), 4);
    assert!(i.is_key_down(Key::Num7) && !i.is_key_just_pressed(Key::Num7));
}

#[test]
fn recording_before_the_first_frame_is_refused() {
    let mut live = InputState::new();
    let mut rec = Recorder::new();
    assert_eq!(
        rec.record(&mut live, InputEvent::KeyDown(Key::A)),
        Err(ScriptError::NotBegun)
    );
    // the refused event changed nothing
    assert!(!live.is_key_down(Key::A));
    assert_eq!(rec.clone().finish(), Err(ScriptError::Empty));
    // after begin, the same event is kept in frame 0 and replays the same
    rec.begin(&mut live);
    rec.record(&mut live, InputEvent::KeyDown(Key::A))
        .expect("frame 0 has begun");
    let script = rec.finish().expect("one event");
    assert_eq!(script.write(), "0 key-down A\n");
    let mut again = InputState::new();
    Replayer::new(script).step(&mut again);
    assert_eq!(seen(&again), seen(&live));
    assert!(again.is_key_just_pressed(Key::A));
}
