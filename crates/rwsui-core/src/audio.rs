//! Procedural audio subsystem (port of VSIUI `src/core/audio_manager.*`).

/// Synthesize the dual-tone notification chime as mono F32 samples.
///
/// Parity with the C++ generator: C5 (523.25 Hz) for 0.12 s followed by
/// E5 (659.25 Hz) for 0.18 s at 44.1 kHz, each note shaped by a soft
/// attack/release envelope, master volume 0.1.
pub fn chime_samples(sample_rate: i32) -> Vec<f32> {
    const DURATION_C5: f32 = 0.12;
    const DURATION_E5: f32 = 0.18;

    let total = (sample_rate as f32 * (DURATION_C5 + DURATION_E5)) as usize;
    let mut samples = Vec::with_capacity(total);

    for i in 0..total {
        let t = i as f32 / sample_rate as f32;

        let (freq, local_t, segment_duration) = if t >= DURATION_C5 {
            (659.25_f32, t - DURATION_C5, DURATION_E5)
        } else {
            (523.25_f32, t, DURATION_C5)
        };

        // Soft ADSR-style envelope per note segment.
        const ATTACK: f32 = 0.015;
        const RELEASE: f32 = 0.04;
        let envelope = if local_t < ATTACK {
            local_t / ATTACK
        } else if local_t > segment_duration - RELEASE {
            ((segment_duration - local_t) / RELEASE).max(0.0)
        } else {
            1.0
        };

        let sample = 0.1 * envelope * (2.0 * std::f32::consts::PI * freq * local_t).sin();
        samples.push(sample);
    }
    samples
}

// ---------------------------------------------------------------------------
// SDL-backed playback
// ---------------------------------------------------------------------------

use sdl3::audio::{AudioFormat, AudioSpec, AudioStreamOwner};

pub struct AudioManager {
    stream: Option<AudioStreamOwner>,
}

impl AudioManager {
    /// Open the default playback device stream (F32 / mono / 44.1 kHz).
    ///
    /// Audio is optional for the foundation — failure logs a warning and the
    /// app continues silently (parity with the C++ behavior).
    pub fn new(audio: &sdl3::AudioSubsystem) -> Self {
        crate::logger::info("AudioManager: Initializing SDL3 audio stream output");

        let spec = AudioSpec {
            freq: Some(SAMPLE_RATE),
            channels: Some(1),
            format: Some(AudioFormat::f32_sys()),
        };

        match audio
            .open_playback_device(&spec)
            .and_then(|d| d.open_device_stream(Some(&spec)))
        {
            Ok(stream) => {
                if let Err(e) = stream.resume() {
                    crate::logger::warning(format!(
                        "AudioManager: Failed to unpause audio stream device: {e}"
                    ));
                }
                crate::logger::debug(
                    "AudioManager: Audio stream opened successfully (32-bit float, Mono, 44.1kHz)",
                );
                Self {
                    stream: Some(stream),
                }
            }
            Err(e) => {
                crate::logger::error(format!(
                    "AudioManager: Failed to open audio device stream: {e}"
                ));
                Self { stream: None }
            }
        }
    }

    pub fn is_available(&self) -> bool {
        self.stream.is_some()
    }

    /// Queue the procedural dual-tone chime for asynchronous playback.
    pub fn play_notification_chime(&self) {
        let Some(stream) = &self.stream else { return };
        crate::logger::debug("AudioManager: Synthesizing procedural dual-tone notification chime");
        let samples = chime_samples(SAMPLE_RATE);
        if let Err(e) = stream.put_data_f32(&samples) {
            crate::logger::warning(format!(
                "AudioManager: Failed to queue chime audio samples: {e}"
            ));
        }
        let _ = stream.resume();
    }

    /// Explicit teardown hook (stream closes on drop; kept for parity and
    /// ordered shutdown visibility).
    pub fn shutdown(&mut self) {
        if self.stream.take().is_some() {
            crate::logger::info("AudioManager: Shutting down SDL3 audio output");
        }
    }
}

pub const SAMPLE_RATE: i32 = 44_100;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_count_matches_cxx_duration() {
        // 44100 Hz * (0.12 + 0.18) s = 13230 samples.
        assert_eq!(chime_samples(44_100).len(), 13_230);
    }

    #[test]
    fn amplitude_never_exceeds_master_volume() {
        for s in chime_samples(44_100) {
            assert!(s.abs() <= 0.1 + f32::EPSILON, "sample out of range: {s}");
        }
    }

    #[test]
    fn starts_and_ends_silent_due_to_envelope() {
        let samples = chime_samples(44_100);
        assert!(samples[0].abs() < 1e-4, "attack must ramp from silence");
        let last = samples[samples.len() - 1];
        assert!(last.abs() < 1e-3, "release must end near silence: {last}");
    }

    #[test]
    fn contains_both_tones() {
        // Zero-crossing rate differs per segment; count sign flips in each half.
        let samples = chime_samples(44_100);
        let mid = samples.len() / 2;
        let crossings = |slice: &[f32]| -> usize {
            slice
                .windows(2)
                .filter(|w| w[0].signum() != w[1].signum())
                .count()
        };
        // E5 has a higher frequency => more zero crossings in its window.
        assert!(
            crossings(&samples[mid..]) > crossings(&samples[..mid]),
            "second tone must be higher pitched"
        );
    }
}
