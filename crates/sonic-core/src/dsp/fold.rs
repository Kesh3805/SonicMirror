//! The stereo signal a listener hears, whatever layout the file has.

/// Fold interleaved audio of any layout down to stereo.
///
/// Mono goes to both sides. Three channels and 5.0/5.1 (`L R C [LFE] Ls Rs`)
/// use −3 dB centre and surrounds, scaled so the sum cannot clip; the LFE is
/// left out, as BS.775 recommends. Other layouts play their mean on both
/// sides, because guessing channel roles could drop content.
pub fn to_stereo(samples: &[f32], channels: usize, left: &mut Vec<f32>, right: &mut Vec<f32>) {
    const M3: f32 = std::f32::consts::FRAC_1_SQRT_2;
    left.clear();
    right.clear();
    for f in samples.chunks_exact(channels.max(1)) {
        let (l, r) = match *f {
            [m] => (m, m),
            [l, r] => (l, r),
            [l, r, c] => ((l + M3 * c) / (1.0 + M3), (r + M3 * c) / (1.0 + M3)),
            [l, r, c, ls, rs] | [l, r, c, _, ls, rs] => (
                (l + M3 * (c + ls)) / (1.0 + 2.0 * M3),
                (r + M3 * (c + rs)) / (1.0 + 2.0 * M3),
            ),
            _ => {
                #[allow(clippy::cast_precision_loss)]
                let mean = f.iter().sum::<f32>() / f.len() as f32;
                (mean, mean)
            }
        };
        left.push(l);
        right.push(r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(samples: &[f32], channels: usize) -> [f32; 2] {
        let (mut l, mut r) = (Vec::new(), Vec::new());
        to_stereo(samples, channels, &mut l, &mut r);
        [l[0], r[0]]
    }

    #[test]
    fn no_layout_can_exceed_full_scale() {
        for channels in 1..=8 {
            let [l, r] = fold(&vec![1.0; channels], channels);
            assert!(l <= 1.0 + 1e-6 && r <= 1.0 + 1e-6, "{channels}");
        }
        assert_eq!(fold(&[0.5], 1), [0.5, 0.5]);
        assert_eq!(fold(&[0.5, -0.25], 2), [0.5, -0.25]);
        // The LFE of a 5.1 file is not heard.
        assert_eq!(fold(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0], 6), [0.0, 0.0]);
    }
}
