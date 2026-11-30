// What the core hears: one channel, 16-bit little-endian, 16 kHz. A microphone gives what it likes, often 48 kHz in
// stereo as floats.

pub const CORE_RATE: u32 = 16_000;

// Averages the input over the span of each output sample, so what lies above 8 kHz is smoothed away instead of
// folding back into the voice. A box filter is not a good low-pass, and it does not have to be: speech is the
// target, and the engines hear 16 kHz from a phone through nothing better.
pub struct Resampler {
    channels: usize,
    // Input samples that make one output sample.
    step: f64,
    sum: f64,
    span: f64,
    // The frame being gathered, when a read cuts it in two.
    frame: Vec<f32>,
}

impl Resampler {
    pub fn new(channels: u16, rate: u32) -> Self {
        Self {
            channels: usize::from(channels.max(1)),
            step: f64::from(rate.max(1)) / f64::from(CORE_RATE),
            sum: 0.0,
            span: 0.0,
            frame: Vec::new(),
        }
    }

    // Interleaved samples in, the bytes the core reads out.
    pub fn push(&mut self, interleaved: &[f32], out: &mut Vec<u8>) {
        for &sample in interleaved {
            self.frame.push(sample);
            if self.frame.len() == self.channels {
                let mono = self.frame.iter().sum::<f32>() / self.channels as f32;
                self.frame.clear();
                self.add(f64::from(mono), out);
            }
        }
    }

    fn add(&mut self, mono: f64, out: &mut Vec<u8>) {
        let mut left: f64 = 1.0;
        while left > 1e-9 {
            let take = left.min(self.step - self.span);
            self.sum += mono * take;
            self.span += take;
            left -= take;
            if self.step - self.span <= 1e-9 {
                let level = (self.sum / self.step).clamp(-1.0, 1.0);
                out.extend(((level * f64::from(i16::MAX)).round() as i16).to_le_bytes());
                self.sum = 0.0;
                self.span = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(bytes: &[u8]) -> Vec<i16> {
        bytes.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect()
    }

    #[test]
    fn a_16_khz_mono_input_passes_through() {
        let mut out = Vec::new();
        Resampler::new(1, 16_000).push(&[0.0, 0.5, -0.5, 1.0], &mut out);
        assert_eq!(samples(&out), [0, 16_384, -16_384, 32_767]);
    }

    #[test]
    fn stereo_is_mixed_down_to_one_channel() {
        let mut out = Vec::new();
        Resampler::new(2, 16_000).push(&[1.0, 0.0, 0.5, 0.5], &mut out);
        assert_eq!(samples(&out), [16_384, 16_384]);
    }

    #[test]
    fn forty_eight_khz_gives_a_third_of_the_samples_averaged() {
        let mut out = Vec::new();
        Resampler::new(1, 48_000).push(&[0.0, 0.3, 0.6, 1.0, 1.0, 1.0], &mut out);
        let heard = samples(&out);
        assert_eq!(heard.len(), 2);
        assert!((i32::from(heard[0]) - 9_830).abs() <= 1);
        assert_eq!(heard[1], 32_767);
    }

    #[test]
    fn a_second_of_44_1_khz_gives_a_second_of_16_khz_whatever_the_size_of_the_reads() {
        let input = vec![0.25_f32; 44_100];
        let mut whole = Vec::new();
        Resampler::new(1, 44_100).push(&input, &mut whole);
        assert!((samples(&whole).len() as i64 - 16_000).abs() <= 1);

        let mut cut = Vec::new();
        let mut resampler = Resampler::new(1, 44_100);
        for read in input.chunks(441) {
            resampler.push(read, &mut cut);
        }
        assert_eq!(cut, whole);
    }

    #[test]
    fn a_frame_cut_in_two_reads_is_not_lost() {
        let mut out = Vec::new();
        let mut resampler = Resampler::new(2, 16_000);
        resampler.push(&[0.5], &mut out);
        resampler.push(&[0.5, 1.0, 1.0], &mut out);
        assert_eq!(samples(&out), [16_384, 32_767]);
    }

    #[test]
    fn a_tone_above_the_new_band_is_left_out() {
        // 12 kHz at 48 kHz: four samples per cycle, which the average of three smooths to a small residue.
        let tone: Vec<f32> =
            (0..4_800).map(|at| (std::f32::consts::TAU * 12_000.0 * at as f32 / 48_000.0).sin()).collect();
        let mut out = Vec::new();
        Resampler::new(1, 48_000).push(&tone, &mut out);
        let loudest = samples(&out).iter().map(|sample| i32::from(*sample).abs()).max().unwrap_or(0);
        assert!(loudest < 20_000, "folded back at {loudest}");
    }
}
