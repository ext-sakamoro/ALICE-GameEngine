//! The `alice-det-math` functions this crate calls, each with the identifier it had when recorded.
//!
//! `font_text` places and shades its pixels with these functions, so its pixels depend on what they
//! compute. If the resolved `alice-det-math` computes other bits for one of them, the build stops
//! here: look at the pixels again (`tests/font_text.rs`), then record the new identifier.
//!
//! `scripts/det_math_pins.sh` compares the list with the calls in `src/`: a function that is called
//! and not listed, or listed and not called, fails.

/// Decodes 64 lower-case hex digits; anything else stops the build.
const fn hex32(s: &str) -> [u8; 32] {
    const fn nibble(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("not a lower-case hex digit"),
        }
    }
    let b = s.as_bytes();
    assert!(b.len() == 64, "an identifier is 64 hex digits");
    let mut out = [0; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = nibble(b[2 * i]) * 16 + nibble(b[2 * i + 1]);
        i += 1;
    }
    out
}

/// The functions called, sorted.
const DET_MATH_FUNCTIONS: &[&str] = &["atan2_64", "cos64", "floor64", "max64", "min64", "sin64"];

/// The identifier of each function of [`DET_MATH_FUNCTIONS`], in that order.
const DET_MATH_PINS: &[(&str, [u8; 32])] = &[
    (
        "atan2_64",
        hex32("ccdc96ba060eea7bb72fb909e5b64608812abb708f77cc59b820d8db8bd2e416"),
    ),
    (
        "cos64",
        hex32("d9cf0bbeda9dbf12a0c98e913ce75b6f5a404c8ff6bac44aee88269f8f05bb75"),
    ),
    (
        "floor64",
        hex32("0272c62e9ba27308d2bb7815d41b341a74f5ba0c47edd629b3a341ee80cdf30b"),
    ),
    (
        "max64",
        hex32("aac586eacc9acd69cf5988ffe736283c71fad8146027e86034d3e9b881db28b6"),
    ),
    (
        "min64",
        hex32("1bef418073152f5e1e76f41718aa29b2517de8966a8c8ea8c1c2b5ba92fab3cb"),
    ),
    (
        "sin64",
        hex32("9d31aa70c38253a2ca1d1c7849f0a650c7ac1a15f8a594d10ad2c9b69c62b2ea"),
    ),
];

const _: () = alice_det_math::assert_function_pins(DET_MATH_PINS);

/// Whether `pins` names exactly `functions`, in their order.
const fn names_match(pins: &[(&str, [u8; 32])], functions: &[&str]) -> bool {
    if pins.len() != functions.len() {
        return false;
    }
    let mut i = 0;
    while i < pins.len() {
        let (a, b) = (pins[i].0.as_bytes(), functions[i].as_bytes());
        if a.len() != b.len() {
            return false;
        }
        let mut j = 0;
        while j < a.len() {
            if a[j] != b[j] {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

const _: () = assert!(
    names_match(DET_MATH_PINS, DET_MATH_FUNCTIONS),
    "DET_MATH_PINS does not name DET_MATH_FUNCTIONS in order"
);
