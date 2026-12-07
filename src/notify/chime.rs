//! Cute synthesized notification chimes.
//!
//! The chimes are generated once in memory as tiny 16-bit mono WAVs (~20 KB each) and played with
//! `PlaySoundW(SND_MEMORY | SND_ASYNC)`, so there are no audio assets, no audio crates, and playback
//! never blocks the caller.

use std::sync::OnceLock;

const SAMPLE_RATE: u32 = 22_050;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chime {
    /// Rising two-note "ba-ding!" — something is blocked on you.
    NeedsInput,
    /// Soft sparkly three-note arpeggio — a turn finished.
    Finished,
    /// Gentle falling two-note — a session exited with an error.
    Crashed,
}

/// (frequency Hz, start s, duration s, amplitude 0..1)
type Note = (f32, f32, f32, f32);

fn notes(chime: Chime) -> (&'static [Note], f32) {
    match chime {
        Chime::NeedsInput => (&[(880.0, 0.00, 0.30, 0.85), (1318.5, 0.11, 0.46, 1.0)], 0.60),
        Chime::Finished => (
            &[
                (1046.5, 0.00, 0.30, 0.55),
                (1318.5, 0.07, 0.30, 0.55),
                (1568.0, 0.14, 0.42, 0.70),
            ],
            0.58,
        ),
        Chime::Crashed => (&[(659.3, 0.00, 0.32, 0.8), (523.3, 0.13, 0.42, 0.8)], 0.58),
    }
}

/// Renders notes into a complete RIFF/WAVE byte buffer.
pub fn synth_wav(notes: &[Note], total_secs: f32) -> Vec<u8> {
    let n = (total_secs * SAMPLE_RATE as f32) as usize;
    let mut mix = vec![0.0f32; n];
    let tau = std::f32::consts::TAU;
    for &(freq, start, dur, amp) in notes {
        let s0 = (start * SAMPLE_RATE as f32) as usize;
        let len = (dur * SAMPLE_RATE as f32) as usize;
        let decay = 5.5 / dur; // ~ -48 dB by the end of the note
        for i in 0..len {
            let idx = s0 + i;
            if idx >= n {
                break;
            }
            let t = i as f32 / SAMPLE_RATE as f32;
            let attack = (t / 0.006).min(1.0);
            let env = attack * (-decay * t).exp();
            // Bell-ish timbre: fundamental + quickly-fading overtones.
            let v = (tau * freq * t).sin()
                + 0.32 * (tau * 2.0 * freq * t).sin() * (-decay * 1.6 * t).exp()
                + 0.10 * (tau * 3.0 * freq * t).sin() * (-decay * 2.4 * t).exp();
            mix[idx] += v * env * amp;
        }
    }
    let peak = mix.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let gain = 0.32 / peak;
    let fade = (0.012 * SAMPLE_RATE as f32) as usize;

    let data_len = (n * 2) as u32;
    let mut out = Vec::with_capacity(44 + n * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for (i, v) in mix.iter().enumerate() {
        let tail = n - i;
        let f = if tail < fade { tail as f32 / fade as f32 } else { 1.0 };
        let s = (v * gain * f).clamp(-1.0, 1.0);
        out.extend_from_slice(&((s * i16::MAX as f32) as i16).to_le_bytes());
    }
    out
}

fn wav(chime: Chime) -> &'static [u8] {
    static NEEDS: OnceLock<Vec<u8>> = OnceLock::new();
    static DONE: OnceLock<Vec<u8>> = OnceLock::new();
    static CRASH: OnceLock<Vec<u8>> = OnceLock::new();
    let cell = match chime {
        Chime::NeedsInput => &NEEDS,
        Chime::Finished => &DONE,
        Chime::Crashed => &CRASH,
    };
    cell.get_or_init(|| {
        let (n, total) = notes(chime);
        synth_wav(n, total)
    })
}

/// Plays a chime asynchronously. Returns immediately.
pub fn play(chime: Chime) {
    let buf = wav(chime);
    #[cfg(windows)]
    {
        use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
        // SAFETY: `buf` is a 'static WAV image, valid for the whole async playback.
        unsafe {
            PlaySoundW(
                buf.as_ptr() as *const u16,
                std::ptr::null_mut(),
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = buf;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chimes_are_valid_small_wavs() {
        for c in [Chime::NeedsInput, Chime::Finished, Chime::Crashed] {
            let w = wav(c);
            assert_eq!(&w[0..4], b"RIFF");
            assert_eq!(&w[8..16], b"WAVEfmt ");
            let riff_len = u32::from_le_bytes([w[4], w[5], w[6], w[7]]) as usize;
            assert_eq!(riff_len + 8, w.len());
            assert!(w.len() < 40_000, "chime should stay tiny, got {} bytes", w.len());
            // Not silent, never clipping, ends quietly (no click).
            let samples: Vec<i16> = w[44..]
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect();
            let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!(peak > 5_000 && peak < i16::MAX as u16, "peak {peak}");
            assert!(samples.last().unwrap().unsigned_abs() < 200);
        }
    }
}
