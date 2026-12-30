//! Short sounds over one another: a bank of waves handed over once, and up to [`VOICES`] of them
//! sounding at the same time.
//!
//! [`Voices::fill`] writes the samples an output device asks for. It needs no device, allocates
//! nothing and waits for nothing, so it runs in an audio callback and in a test alike.
//! `audio_output::SoundOutput` (feature `audio_output`) is the device around it.

/// The most sounds at the same time.
pub const VOICES: usize = 8;
/// Below this level the sum is left as it is; above it is bent so that it never reaches 1.
pub const KNEE: f32 = 0.8;
/// How long the volume takes from silent to full, in seconds: a sudden change is a click.
pub const VOLUME_S: f32 = 0.01;

#[derive(Clone, Copy, Debug)]
struct Voice {
    sound: usize,
    gain: f32,
    /// The next sample.
    at: usize,
}

/// The waves and the sounds that are on.
#[derive(Debug)]
pub struct Voices {
    bank: Vec<Vec<f32>>,
    on: [Option<Voice>; VOICES],
    /// The volume now, and where it goes.
    volume: f32,
    wanted: f32,
    step: f32,
}

/// The sum kept below 1: unchanged up to [`KNEE`], then bent without a corner. What is no number is
/// silent.
#[must_use]
pub fn bend(x: f32) -> f32 {
    if x.is_nan() {
        return 0.0;
    }
    let over = x.abs() - KNEE;
    if over <= 0.0 {
        return x;
    }
    let room = 1.0 - KNEE;
    // a wave that is far out of range (or infinite) ends at 1
    let part = if over.is_finite() {
        over / (over + room)
    } else {
        1.0
    };
    room.mul_add(part, KNEE).min(1.0).copysign(x)
}

fn level(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl Voices {
    /// The waves (one channel each, at `sample_rate`), silent until [`Voices::begin`], at full volume.
    #[must_use]
    pub fn new(bank: Vec<Vec<f32>>, sample_rate: u32) -> Self {
        Self {
            bank,
            on: [None; VOICES],
            volume: 1.0,
            wanted: 1.0,
            step: 1.0 / (VOLUME_S * sample_rate as f32).max(1.0),
        }
    }

    /// Begins sound `sound` of the bank at `gain` (0 to 1) with the next frame. When [`VOICES`] are
    /// on, the one with the least left to play gives way. A number outside the bank, a wave without
    /// samples and a gain of 0 begin nothing and take no place.
    pub fn begin(&mut self, sound: usize, gain: f32) {
        let gain = level(gain);
        if gain == 0.0 || self.bank.get(sound).is_none_or(Vec::is_empty) {
            return;
        }
        let left = |v: &Option<Voice>| v.map_or(0, |v| self.bank[v.sound].len() - v.at);
        let place = (0..VOICES)
            .min_by_key(|&i| left(&self.on[i]))
            .unwrap_or_default();
        self.on[place] = Some(Voice { sound, gain, at: 0 });
    }

    /// Sets the volume (0 to 1) of everything, reached over [`VOLUME_S`].
    pub fn set_volume(&mut self, volume: f32) {
        self.wanted = level(volume);
    }

    /// How many sounds are on.
    #[must_use]
    pub fn sounding(&self) -> usize {
        self.on.iter().flatten().count()
    }

    /// Writes the next frames, the same sample in every channel. What doesn't make a whole frame at
    /// the end is silent.
    pub fn fill(&mut self, out: &mut [f32], channels: usize) {
        let mut frames = out.chunks_exact_mut(channels.max(1));
        for frame in &mut frames {
            self.volume = if self.volume < self.wanted {
                (self.volume + self.step).min(self.wanted)
            } else {
                (self.volume - self.step).max(self.wanted)
            };
            let mut sum = 0.0;
            for place in &mut self.on {
                let Some(voice) = place else { continue };
                let wave = &self.bank[voice.sound];
                sum += voice.gain * wave[voice.at];
                voice.at += 1;
                if voice.at == wave.len() {
                    *place = None;
                }
            }
            frame.fill(bend(sum * self.volume));
        }
        frames.into_remainder().fill(0.0);
    }
}
