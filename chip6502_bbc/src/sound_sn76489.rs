// SPDX-FileCopyrightText: 2026 Jason Hogg
// SPDX-License-Identifier: Apache-2.0
// AI use: see AI_POLICY.md
//

//! The SN76489 sound chip: three square-wave tone channels and one noise channel.
//!
//! `write_byte` decodes the latch and data bytes the OS sends through the System VIA
//! into the chip's eight registers, and `generate_samples` turns those registers into
//! `f32` samples at whatever rate the audio device asks for. The model is pure
//! computation, with no audio device and no I/O, so it lives in the library and is
//! tested with ordinary unit tests. The register table, byte formats, volume steps and
//! noise rates are those of Book 2, Build 18, Stage 2.

/// The SN76489 sound chip model: three tone channels, one noise channel and the
/// latched register (Book 2, Build 18, Stage 2).
pub struct Sn76489 {
    channels: [ToneChannel; 3], // 3 tone channels
    noise: NoiseChannel,        // 1 noise channel
    latched_register: u8,       // register (0-7) chosen by the last latch byte
}

struct ToneChannel {
    frequency_divider: u16, // 10-bit frequency divider
    attenuation: u8,        // 4-bit attenuation (0=full volume, 15=silence)
    phase: f32,             // phase accumulator for waveform generation
}

struct NoiseChannel {
    control: u8,     // 3-bit register: bit 2 = FB (white vs periodic),
                     // bits 1-0 = rate select (see generate_samples)
    attenuation: u8, // 4-bit — same volume scheme as the tones
    lfsr: u16,       // 15-bit linear-feedback shift register state
    phase: f32,      // step position, for sample generation
}

impl NoiseChannel {
    /// Shifts the 15-bit LFSR once: feedback from bits 0 and 1 for white noise,
    /// bit 0 alone for periodic noise, entering at bit 14 (Book 2, Build 18, Stage 2).
    fn lfsr_shift(&mut self) {
        let white = (self.control & 0x04) != 0; // bit 2: FB select
        let feedback = if white {
            (self.lfsr & 1) ^ ((self.lfsr >> 1) & 1) // taps: bits 0 and 1
        } else {
            self.lfsr & 1 // periodic: bit 0 only
        };
        self.lfsr = (self.lfsr >> 1) | (feedback << 14); // 15-bit register
    }
}

impl Sn76489 {
    /// Creates a silent chip: every attenuation is 15 (off), because a field left at
    /// zero would mean full volume, and the LFSR holds its seed, `$4000`.
    pub fn new() -> Self {
        Self {
            channels: [
                ToneChannel { frequency_divider: 0, attenuation: 15, phase: 0.0 },
                ToneChannel { frequency_divider: 0, attenuation: 15, phase: 0.0 },
                ToneChannel { frequency_divider: 0, attenuation: 15, phase: 0.0 },
            ],
            noise: NoiseChannel { control: 0, attenuation: 15, lfsr: 0x4000, phase: 0.0 },
            latched_register: 0,
        }
    }

    /// Records state - it is called from the bus when the CPU writes a sound-chip byte.
    ///
    /// A latch byte (`1 cc t dddd`) writes its four data bits at once and latches the
    /// register; a data byte (`0 x dddddd`) rewrites whichever register is latched.
    /// Every write to the noise control register resets the LFSR.
    pub fn write_byte(&mut self, byte: u8) {
        if byte & 0x80 != 0 {
            // LATCH/DATA byte: 1 cc t dddd
            let channel = (byte >> 5) & 0x03; // chip numbering: 3 = noise
            let is_attenuation = (byte & 0x10) != 0;
            let data = byte & 0x0F; // dddd: the low 4 bits of the chosen register

            // Record the latch as a register number 0-7
            // (tone0 freq, tone0 att, tone1 freq, ... noise att)
            self.latched_register = (channel << 1) | u8::from(is_attenuation);

            match (channel, is_attenuation) {
                (0..=2, false) => {
                    let ch = &mut self.channels[usize::from(channel)];
                    ch.frequency_divider = (ch.frequency_divider & 0x3F0) | (u16::from(data));
                }
                (0..=2, true) => {
                    let ch = &mut self.channels[usize::from(channel)];
                    ch.attenuation = data;
                }
                (3, false) => {
                    // The control register is 3 bits; bit 3 of the data is not used.
                    self.noise.control = data & 0x07;
                    self.noise.lfsr = 0x4000; // Reset the LFSR to its seed (rule 3!)
                }
                (3, true) => {
                    self.noise.attenuation = data;
                }
                _ => unreachable!("channel is masked to 0..=3"),
            }
        } else {
            // DATA byte: 0 x dddddd → whichever register is latched
            let data = byte & 0x3F; // dddddd: bit 6 is not used
            match self.latched_register {
                0 | 2 | 4 => {
                    // Tone frequency: register number / 2 = channel index
                    let ch = usize::from(self.latched_register / 2);
                    self.channels[ch].frequency_divider =
                        (self.channels[ch].frequency_divider & 0x00F) | (u16::from(data) << 4);
                }
                1 | 3 | 5 => {
                    let ch = usize::from(self.latched_register / 2);
                    self.channels[ch].attenuation = data & 0x0F;
                }
                6 => {
                    self.noise.control = data & 0x07;
                    self.noise.lfsr = 0x4000; // Reset the LFSR to its seed (rule 3!)
                }
                7 => {
                    self.noise.attenuation = data & 0x0F;
                }
                _ => unreachable!("latched_register is always masked to 0..=7"),
            }
        }
    }

    /// Reads previously recorded state to synthesize audio. Generate N samples
    /// at the given output sample rate. Advances internal phase state.
    /// Returns f32 samples in [-1, 1].
    pub fn generate_samples(&mut self, n: usize, sample_rate: f32) -> Vec<f32> {
        // SN76489 attenuation LUT: index = attenuation 0..15, value = amplitude
        // 0 = loudest (0 dB), 15 = silence. Each step is ~2 dB.
        const VOLUME_LUT: [f32; 16] = [
            1.0000, 0.7943, 0.6310, 0.5012, 0.3981, 0.3162, 0.2512, 0.1995, 0.1585, 0.1259,
            0.1000, 0.0794, 0.0631, 0.0501, 0.0398, 0.0000,
        ];

        const CHIP_CLOCK: f32 = 4_000_000.0;

        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            let mut mixed = 0.0_f32;

            // Three tone channels:
            for ch in &mut self.channels {
                // N = 0 is treated as 1: both leave the real chip's output at one
                // level, and the Nyquist guard renders N = 1 silent (Build 18, Stage 2).
                let n = f32::from(ch.frequency_divider.max(1));
                let freq = CHIP_CLOCK / (32.0 * n); // the divider formula
                let sample = if freq >= sample_rate / 2.0 {
                    0.0 // above Nyquist: render silent rather than alias
                } else {
                    ch.phase = (ch.phase + freq / sample_rate).fract();
                    let level = if ch.phase < 0.5 { 1.0 } else { -1.0 };
                    level * VOLUME_LUT[usize::from(ch.attenuation)]
                };
                mixed += sample;
            }

            // Noise — AFTER the tone loop, because rate 0b11 needs to
            // read self.channels[2].frequency_divider (the mutable
            // borrow on `channels` must have ended):
            let noise_n: u16 = match self.noise.control & 0x03 {
                0b00 => 16,
                0b01 => 32,
                0b10 => 64,
                _ => self.channels[2].frequency_divider,
            };

            let n = f32::from(noise_n.max(1)); // N = 0 is treated as 1
            let freq = CHIP_CLOCK / (32.0 * n);
            let sample = if freq >= sample_rate / 2.0 {
                0.0 // above Nyquist: render silent rather than alias
            } else {
                self.noise.phase += freq / sample_rate;
                while self.noise.phase >= 1.0 {
                    self.noise.phase -= 1.0;
                    self.noise.lfsr_shift();
                }
                let level = if (self.noise.lfsr & 1) == 1 { 1.0 } else { -1.0 };
                level * VOLUME_LUT[usize::from(self.noise.attenuation)]
            };
            mixed += sample;

            out.push(mixed * 0.25); // master scale: 4 channels can't clip
        }
        out
    }

    /// Test accessor: the current 10-bit divider for tone channel `ch`.
    #[cfg(test)]
    pub(crate) fn channel_period(&self, ch: usize) -> u16 {
        self.channels[ch].frequency_divider
    }
}
