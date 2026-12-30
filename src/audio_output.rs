//! cpal-backed audio output device. Streams samples produced by
//! [`crate::audio::AudioEngine::render`] (or any compatible producer) to
//! the host's default output device — typically the speakers / headphones.
//!
//! Only compiled when the `audio_output` Cargo feature is enabled (which
//! pulls in `cpal` as an optional dep). On a machine without an audio
//! device the constructor returns an error rather than panicking, so this
//! module is safe to ship into CI environments.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::voices::Voices;

/// Errors returned by [`AudioOutput::start`].
#[derive(Debug)]
pub enum AudioOutputError {
    NoOutputDevice,
    UnsupportedConfig(String),
    BuildStream(String),
    Play(String),
    /// The default output runs at another rate than the waves were made for.
    OtherRate {
        /// The rate of the waves.
        waves: u32,
        /// The rate of the device.
        device: u32,
    },
}

impl std::fmt::Display for AudioOutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoOutputDevice => f.write_str("no default output device"),
            Self::UnsupportedConfig(m) => write!(f, "unsupported audio config: {m}"),
            Self::BuildStream(m) => write!(f, "build stream: {m}"),
            Self::Play(m) => write!(f, "play: {m}"),
            Self::OtherRate { waves, device } => {
                write!(f, "waves for {waves} Hz, the device runs at {device} Hz")
            }
        }
    }
}

impl std::error::Error for AudioOutputError {}

/// Active cpal output stream + a producer-side sender to push interleaved
/// stereo samples for playback. Dropping the [`AudioOutput`] tears down
/// the stream and stops playback.
pub struct AudioOutput {
    /// Producer side: send interleaved stereo `(l, r, l, r, ...)` frames.
    /// Backpressure is bounded — full sends block. For a real-time loop
    /// that should never stall, wrap this in a `try_send` ring buffer.
    pub producer: SyncSender<Vec<f32>>,
    /// Final sample rate negotiated with the device.
    pub sample_rate: u32,
    /// `2` for stereo, `1` for mono fallback.
    pub channels: u16,
    _stream: cpal::Stream,
}

impl AudioOutput {
    /// Open the default output device and start playback. `buffer_frames`
    /// is the cpal-side hint for chunk size (lower → less latency, more
    /// CPU; common range: 256..1024).
    ///
    /// # Errors
    /// Returns [`AudioOutputError`] if no output device is available, the
    /// host won't accept the requested configuration, or the stream fails
    /// to build / play.
    pub fn start(buffer_frames: u32) -> Result<Self, AudioOutputError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or(AudioOutputError::NoOutputDevice)?;
        let supported = device
            .default_output_config()
            .map_err(|e| AudioOutputError::UnsupportedConfig(format!("{e:?}")))?;
        let sample_rate = supported.sample_rate().0;
        let channels = supported.channels();
        let mut config: cpal::StreamConfig = supported.config();
        config.buffer_size = cpal::BufferSize::Fixed(buffer_frames);

        // 4-frame backpressure window — drops if producer is too slow.
        let (sender, receiver): (SyncSender<Vec<f32>>, Receiver<Vec<f32>>) =
            std::sync::mpsc::sync_channel(4);
        let mut pending: Vec<f32> = Vec::new();
        let mut pending_cursor = 0usize;

        let err_fn = |err| eprintln!("audio output stream error: {err:?}");
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| {
                    let mut i = 0;
                    while i < data.len() {
                        if pending_cursor >= pending.len() {
                            // Pull next chunk; if none is ready, fill rest
                            // with silence and bail.
                            match receiver.try_recv() {
                                Ok(next) => {
                                    pending = next;
                                    pending_cursor = 0;
                                }
                                Err(_) => {
                                    for s in &mut data[i..] {
                                        *s = 0.0;
                                    }
                                    return;
                                }
                            }
                        }
                        let take = (data.len() - i).min(pending.len() - pending_cursor);
                        data[i..i + take]
                            .copy_from_slice(&pending[pending_cursor..pending_cursor + take]);
                        pending_cursor += take;
                        i += take;
                    }
                },
                err_fn,
                None,
            )
            .map_err(|e| AudioOutputError::BuildStream(format!("{e:?}")))?;
        stream
            .play()
            .map_err(|e| AudioOutputError::Play(format!("{e:?}")))?;
        Ok(Self {
            producer: sender,
            sample_rate,
            channels,
            _stream: stream,
        })
    }

    /// Push a sample frame for playback. The frame must be in interleaved
    /// channel order — `[l, r, l, r, ...]` for stereo. Returns
    /// `Err(())` if the audio thread has stopped accepting frames
    /// (i.e. the stream was dropped or the channel is full enough that
    /// the receiver hasn't been polled).
    ///
    /// # Errors
    /// Returns `Err(())` when the bounded channel is full or the audio
    /// thread has been dropped.
    pub fn push_frames(&self, frames: Vec<f32>) -> Result<(), ()> {
        self.producer.try_send(frames).map_err(|_| ())
    }
}

/// What the game asks of the audio thread.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    Play { sound: usize, gain: f32 },
    Volume(f32),
}

/// The most asks waiting for the audio thread.
const ASKS: usize = 64;

/// One call of the device: everything asked for until now, then the samples.
fn serve(asks: &Receiver<Ask>, voices: &mut Voices, out: &mut [f32], channels: usize) {
    // no more than can wait: a sender that goes on sending doesn't hold up the device
    for ask in asks.try_iter().take(ASKS) {
        match ask {
            Ask::Play { sound, gain } => voices.begin(sound, gain),
            Ask::Volume(volume) => voices.set_volume(volume),
        }
    }
    voices.fill(out, channels);
}

/// The default output device with a bank of short sounds ([`Voices`]): they are handed over once, and
/// afterwards only "number n, this strong" is sent. Dropping it ends the sound.
pub struct SoundOutput {
    asks: SyncSender<Ask>,
    lost: Arc<AtomicBool>,
    _stream: cpal::Stream,
}

impl SoundOutput {
    /// The sample rate of the default output device: the waves are made for it.
    ///
    /// # Errors
    /// There is no output device, or it names no configuration.
    pub fn rate() -> Result<u32, AudioOutputError> {
        Ok(default_output()?.1.sample_rate().0)
    }

    /// Opens the default output device with the waves of `bank` (one channel each, at `rate`).
    ///
    /// # Errors
    /// There is no output device, it runs at another rate than `rate`, or its stream can't be opened.
    pub fn start(bank: Vec<Vec<f32>>, rate: u32) -> Result<Self, AudioOutputError> {
        let (device, supported) = default_output()?;
        let found = supported.sample_rate().0;
        if found != rate {
            return Err(AudioOutputError::OtherRate {
                waves: rate,
                device: found,
            });
        }
        let channels = usize::from(supported.channels());
        let mut voices = Voices::new(bank, rate);
        let (asks, receiver) = std::sync::mpsc::sync_channel(ASKS);
        let lost = Arc::new(AtomicBool::new(false));
        let gone = Arc::clone(&lost);
        let mut said = false;
        let stream = device
            .build_output_stream(
                &supported.config(),
                move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    serve(&receiver, &mut voices, out, channels);
                },
                move |why| {
                    if matches!(why, cpal::StreamError::DeviceNotAvailable) {
                        gone.store(true, Ordering::Relaxed);
                    } else if std::mem::replace(&mut said, true) {
                        // the system's sound (a late call, for one) can say this many times a second
                        return;
                    }
                    log::warn!("sound output: {why}");
                },
                None,
            )
            .map_err(|e| AudioOutputError::BuildStream(format!("{e:?}")))?;
        stream
            .play()
            .map_err(|e| AudioOutputError::Play(format!("{e:?}")))?;
        Ok(Self {
            asks,
            lost,
            _stream: stream,
        })
    }

    /// Plays sound `sound` of the bank at `gain` (0 to 1), over what is on. Never waits: `false` when
    /// it was not taken, because too many asks wait or the device is gone.
    pub fn play(&self, sound: usize, gain: f32) -> bool {
        self.send(Ask::Play { sound, gain })
    }

    /// Sets the volume (0 to 1) of everything. Never waits: `false` when it was not taken.
    pub fn set_volume(&self, volume: f32) -> bool {
        self.send(Ask::Volume(volume))
    }

    /// Whether the device was taken away. Nothing is heard then; of other errors the first goes to the log.
    /// A new [`SoundOutput`] opens the default device of that moment.
    #[must_use]
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    fn send(&self, ask: Ask) -> bool {
        !self.is_lost() && self.asks.try_send(ask).is_ok()
    }
}

fn default_output() -> Result<(cpal::Device, cpal::SupportedStreamConfig), AudioOutputError> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(AudioOutputError::NoOutputDevice)?;
    let config = device
        .default_output_config()
        .map_err(|e| AudioOutputError::UnsupportedConfig(format!("{e:?}")))?;
    Ok((device, config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_of_the_device_takes_the_asks_in_their_order_first() {
        let (send, asks) = std::sync::mpsc::sync_channel(ASKS);
        let mut voices = Voices::new(vec![vec![0.5; 3], vec![0.25; 3]], 100);
        send.send(Ask::Play {
            sound: 0,
            gain: 1.0,
        })
        .unwrap();
        send.send(Ask::Play {
            sound: 1,
            gain: 0.5,
        })
        .unwrap();
        let mut out = [9.0; 4];
        serve(&asks, &mut voices, &mut out, 1);
        assert_eq!(out, [0.625, 0.625, 0.625, 0.0]);
        // the last volume holds; at 100 Hz the whole way takes one frame
        send.send(Ask::Volume(1.0)).unwrap();
        send.send(Ask::Volume(0.0)).unwrap();
        send.send(Ask::Play {
            sound: 0,
            gain: 1.0,
        })
        .unwrap();
        serve(&asks, &mut voices, &mut out, 1);
        assert_eq!(out, [0.0; 4]);
        // the game is gone: the device is still served
        drop(send);
        serve(&asks, &mut voices, &mut out, 1);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    #[ignore = "needs a working audio output device"]
    fn the_default_device_takes_a_bank() {
        let rate = SoundOutput::rate().expect("rate");
        let out = SoundOutput::start(vec![vec![0.0; 64]], rate).expect("start");
        assert!(out.play(0, 1.0) && out.set_volume(0.5) && !out.is_lost());
        assert!(matches!(
            SoundOutput::start(Vec::new(), rate + 1),
            Err(AudioOutputError::OtherRate { .. })
        ));
    }

    /// `cpal` won't necessarily find an output device on every CI
    /// runner, so this test is `#[ignore]`-by-default.
    #[test]
    #[ignore = "needs a working audio output device"]
    fn open_default_output_succeeds() {
        let out = AudioOutput::start(512).expect("open");
        assert!(out.sample_rate > 0);
        assert!(out.channels >= 1);
        // Push one tiny frame and immediately drop the output so we don't
        // actually play anything that would pollute a quiet CI run.
        let _ = out.push_frames(vec![0.0; 64]);
    }
}
