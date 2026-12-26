//! Envelopes that behave like the recorded ones, at 10 values per second.

/// Values per second, as in the stored envelope.
pub const RATE: f64 = 10.0;
/// Audio stops for this long after each video.
pub const SILENCE_SECONDS: f64 = 2.0;
const SMOOTHING: f64 = 0.8;
/// Deviation of ordinary audio, and of audio too flat to correlate well.
const DEVIATION: f64 = 0.5;
const FLAT_DEVIATION: f64 = 0.2;
/// The spread of smoothed noise in -0.5..0.5, by which it is scaled to a deviation.
const SMOOTHED_SPREAD: f64 = 0.0962;
/// Videos differ in loudness.
const LEVELS: (f64, f64) = (7.5, 9.0);
/// Two recordings of one play differ by about this much.
const RECORDING_NOISE: f64 = 0.02;
const LOUD_NOISE: f64 = 0.25;
/// 3 dB in amplitude.
const GAIN: f64 = 1.412_537_5;

/// Reproducible numbers. Kept here, as a stored baseline must not move with a dependency.
#[derive(Debug)]
pub struct Generator(u64);

impl Generator {
    /// Starts a sequence. Different seeds are unrelated.
    pub fn new(seed: u64) -> Self {
        Self((seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// Returns the next number in `0.0..1.0`.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f64 / (1u64 << 24) as f64
    }

    /// Returns a number in `low..high`.
    pub fn between(&mut self, low: f64, high: f64) -> f64 {
        low + self.next() * (high - low)
    }

    /// Returns a whole number below `limit`.
    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() * limit as f64) as usize
    }
}

/// The number of values in `seconds`.
pub fn bins(seconds: f64) -> usize {
    (seconds * RATE).round() as usize
}

/// The length of `bins` values, in seconds.
pub fn seconds(bins: usize) -> f64 {
    bins as f64 / RATE
}

/// Audio that matches only itself.
pub fn video(generator: &mut Generator, length: f64, is_flat: bool) -> Vec<f32> {
    let level = generator.between(LEVELS.0, LEVELS.1);
    let deviation = if is_flat { FLAT_DEVIATION } else { DEVIATION };
    let mut moving = 0.0;
    (0..bins(length))
        .map(|_| {
            moving = SMOOTHING * moving + (1.0 - SMOOTHING) * generator.between(-0.5, 0.5);
            (level + moving * deviation / SMOOTHED_SPREAD) as f32
        })
        .collect()
}

/// The pause between videos.
pub fn silence(length: f64) -> Vec<f32> {
    vec![0.0; bins(length)]
}

/// Returns one play of `cycle` as a recording holds it.
pub fn recorded(
    cycle: &[f32],
    generator: &mut Generator,
    is_louder: bool,
    is_noisy: bool,
) -> Vec<f32> {
    let spread = if is_noisy {
        LOUD_NOISE
    } else {
        RECORDING_NOISE
    };
    cycle
        .iter()
        .map(|value| {
            // The envelope is the logarithm of one plus the amplitude, so silence stays silent.
            let amplitude = f64::from(*value).exp_m1();
            let louder = if is_louder {
                amplitude * GAIN
            } else {
                amplitude
            };
            let noise = generator.between(-spread, spread);
            (louder.ln_1p() + noise).max(0.0) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deviation(values: &[f32]) -> f64 {
        let count = values.len() as f64;
        let mean = values.iter().map(|value| f64::from(*value)).sum::<f64>() / count;
        let square = |value: &f32| (f64::from(*value) - mean).powi(2);
        (values.iter().map(square).sum::<f64>() / count).sqrt()
    }

    #[test]
    fn videos_have_the_deviation_they_are_made_for() {
        let mut generator = Generator::new(1);

        let ordinary = deviation(&video(&mut generator, 2_000.0, false));
        let flat = deviation(&video(&mut generator, 2_000.0, true));

        assert!((ordinary - DEVIATION).abs() < 0.05, "{ordinary}");
        assert!((flat - FLAT_DEVIATION).abs() < 0.02, "{flat}");
    }

    #[test]
    fn a_louder_recording_is_higher_by_the_gain_and_silence_stays_silent() {
        let mut generator = Generator::new(2);

        let louder = recorded(&[8.0, 0.0], &mut generator, true, false);

        assert!((f64::from(louder[0]) - 8.0 - GAIN.ln()).abs() < 0.03);
        assert!(louder[1] < 0.03);
    }
}
