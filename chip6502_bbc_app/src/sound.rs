// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//
//! The host's audio output, through cpal and a lock-free ring buffer.
//!
//! cpal opens the default output device and calls a closure on its own
//! audio thread whenever the device needs samples. The closure pops samples
//! from a `ringbuf` ring that the app tops up after each run of the machine,
//! so the two threads never wait for each other. With no device, the
//! emulator logs one warning and runs silent.
//!
//! Introduced in Build 18 — Sound; the ring buffer in Stage 4.

use cpal::traits::*;
use ringbuf::{HeapProd, HeapRb, traits::{Split, Consumer}};

/// Everything the app needs to keep audio alive and feed it.
pub struct AudioOutput {
    /// The ring's producer end: the app pushes samples here.
    pub producer:    HeapProd<f32>,
    /// The device's actual sample rate — never assume 44100.
    pub sample_rate: f32,
    _stream:         cpal::Stream,   // held only so audio keeps playing;
                                     // dropping it stops the sound (see Stage 1)
}

/// Returns None (and logs once) when no audio device exists —
/// e.g. a Hyper-V VM. The emulator then simply runs silent.
pub fn start_audio() -> Option<AudioOutput> {
    let host = cpal::default_host();
    let Some(device) = host.default_output_device() else {
        tracing::warn!(
            target: "bbc::sound",
            "audio: no output device found — running without sound",
        );
        return None;
    };
    let config = match device.default_output_config() {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(
                target: "bbc::sound",
                "audio: no output config {e} — running without sound",
            );
            return None;
        }
    };

    let sample_rate = config.sample_rate().0 as f32;
    let channels = config.channels() as usize;

    let rb = HeapRb::<f32>::new(4096);          // capacity = latency, see Build 18 Stage 4
    let (producer, mut consumer) = rb.split();  // consumer moves into the callback

    let stream = match device.build_output_stream(
        &config.into(),
        move |buffer: &mut [f32], _: &cpal::OutputCallbackInfo| {
            for frame in buffer.chunks_mut(channels) {
                let s = consumer.try_pop().unwrap_or(0.0);  // ring empty → silence
                for ch in frame.iter_mut() { *ch = s; }     // mono → all speakers
            }
        },
        |err| tracing::warn!(target: "bbc::sound", "audio error: {err}"),
        None,
    ) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(
                target: "bbc::sound",
                "audio: cannot build stream {e} — running without sound",
            );
            return None;
        }
    };
    if let Err(e) = stream.play() {
        tracing::warn!(
            target: "bbc::sound",
            "audio: cannot start stream {e} — running without sound",
        );
        return None;
    }

    Some(AudioOutput { producer, sample_rate, _stream: stream })
}
