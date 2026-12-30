//! `voices`: what is heard is the sum of the waves, each from the frame it was begun in, compared
//! with a sum over the whole time written another way; no more than eight; never beyond 1.
#![cfg(feature = "audio")]

use alice_game_engine::voices::{bend, Voices, KNEE, VOICES};

const RATE: u32 = 48_000;

/// Waves whose samples are all different whole 1024ths: a sum of eight is exact in `f32`.
fn bank(lengths: &[usize]) -> Vec<Vec<f32>> {
    lengths
        .iter()
        .enumerate()
        .map(|(n, &len)| {
            (0..len)
                .map(|i| ((i * 7 + n * 13) % 97) as f32 / 1024.0)
                .collect()
        })
        .collect()
}

#[test]
fn every_frame_is_the_sum_of_the_sounds_begun_before_it() {
    let bank = bank(&[40, 100, 7, 1]);
    // (frame, sound, gain), at most eight at a time, the same sound over itself too
    let begun = [
        (0, 1, 1.0),
        (0, 0, 0.5),
        (16, 1, 0.25),
        (16, 2, 1.0),
        (48, 3, 1.0),
        (96, 0, 1.0),
    ];
    let frames = 208;
    let want: Vec<f32> = (0..frames)
        .map(|f| {
            begun
                .iter()
                .filter(|b| b.0 <= f)
                .filter_map(|b| bank[b.1].get(f - b.0).map(|x| x * b.2))
                .sum()
        })
        .collect();
    assert!(want.iter().filter(|x| **x > 0.0).count() > 100);
    for (channels, call) in [(1, 16), (2, 16), (6, 4), (2, 1)] {
        let mut voices = Voices::new(bank.clone(), RATE);
        let mut got = Vec::new();
        for f in (0..frames).step_by(call) {
            for b in begun.iter().filter(|b| b.0 == f) {
                voices.begin(b.1, b.2);
            }
            let mut out = vec![9.0; call * channels];
            voices.fill(&mut out, channels);
            for frame in out.chunks(channels) {
                assert!(frame.iter().all(|x| x == &frame[0]), "a channel differs");
                got.push(frame[0]);
            }
        }
        assert_eq!(got, want, "{channels} channels, {call} frames a call");
        assert_eq!(voices.sounding(), 0);
    }
}

#[test]
fn the_ninth_takes_the_place_of_the_one_that_ends_first() {
    // ten waves of one level each, a different power of two: the sum names who is on
    let level = |n: usize| 1.0 / (4 << n) as f32;
    let lengths = [100, 90, 20, 80, 70, 60, 50, 40, 100, 100];
    let bank: Vec<Vec<f32>> = (0..10).map(|n| vec![level(n); lengths[n]]).collect();
    let mut voices = Voices::new(bank, RATE);
    let mut out = [0.0; 1];
    for n in 0..VOICES {
        voices.begin(n, 1.0);
    }
    voices.fill(&mut out, 1);
    assert_eq!(out[0], (0..8).map(level).sum::<f32>());
    voices.begin(8, 1.0);
    assert_eq!(voices.sounding(), VOICES);
    voices.fill(&mut out, 1);
    assert_eq!(out[0], (0..9).filter(|n| *n != 2).map(level).sum::<f32>());
    voices.begin(9, 1.0);
    voices.fill(&mut out, 1);
    assert_eq!(
        out[0],
        (0..10)
            .filter(|n| *n != 2 && *n != 7)
            .map(level)
            .sum::<f32>()
    );
}

#[test]
fn nothing_goes_beyond_one() {
    let loud = vec![
        vec![1.0; 64],
        vec![-1.0; 64],
        vec![f32::MAX; 64],
        vec![0.25; 64],
    ];
    let mut voices = Voices::new(loud, RATE);
    let mut out = [0.0; 16];
    for sound in [0, 1, 2] {
        for _ in 0..VOICES {
            voices.begin(sound, 1.0);
        }
        voices.fill(&mut out, 1);
        assert!(
            out.iter().all(|x| x.abs() > KNEE && x.abs() <= 1.0),
            "{sound}: {out:?}"
        );
        assert!(out.iter().all(|x| (*x < 0.0) == (sound == 1)));
        voices.fill(&mut [0.0; 64], 1);
    }
    // left alone up to the knee, rising beyond it, the same for both signs
    let mut before = 0.0;
    for i in 1..4000 {
        let x = i as f32 / 1000.0;
        let y = bend(x);
        assert!(if x <= KNEE { y == x } else { y < x && y < 1.0 });
        assert!(y > before, "{x}");
        assert_eq!(bend(-x), -y);
        before = y;
    }
    assert_eq!(bend(f32::INFINITY), 1.0);
    assert_eq!(bend(f32::NAN), 0.0);
}

#[test]
fn what_cannot_sound_takes_no_place() {
    let mut voices = Voices::new(vec![vec![0.5; 4], Vec::new()], RATE);
    for (sound, gain) in [
        (1, 1.0),
        (2, 1.0),
        (usize::MAX, 1.0),
        (0, 0.0),
        (0, -1.0),
        (0, f32::NAN),
    ] {
        voices.begin(sound, gain);
        assert_eq!(voices.sounding(), 0, "{sound} {gain}");
    }
    // a gain above 1 is 1
    voices.begin(0, 3.0);
    let mut out = [9.0; 5];
    voices.fill(&mut out, 2);
    assert_eq!(out, [0.5, 0.5, 0.5, 0.5, 0.0], "half a frame is silent");
    // no channel at all is no reason to stop
    voices.fill(&mut out, 0);
}

#[test]
fn the_volume_moves_without_a_jump_and_silence_goes_on_playing() {
    // 1 kHz: from full to silent in 10 frames
    let mut voices = Voices::new(vec![vec![0.5; 40]], 1000);
    voices.begin(0, 1.0);
    let mut out = [0.0; 14];
    voices.set_volume(0.0);
    voices.fill(&mut out, 1);
    for (i, x) in out.iter().enumerate() {
        let want = 0.5 * (1.0 - (i + 1) as f32 / 10.0).max(0.0);
        assert!((x - want).abs() < 1e-6, "{i}: {x}, not {want}");
    }
    assert_eq!(out[10..], [0.0; 4]);
    voices.set_volume(f32::NAN);
    voices.fill(&mut out, 1);
    assert_eq!(out, [0.0; 14]);
    voices.set_volume(1.0);
    voices.fill(&mut out, 1);
    // begun 28 frames ago: 12 are left, and the first of them is the first step up
    assert!(
        (out[0] - 0.05).abs() < 1e-6 && out[11] == 0.5 && out[12] == 0.0,
        "{out:?}"
    );
}
