//! Experimental scRGB (linear RGBA16F) to SDR BGRA8 conversion for window capture.
//! Fixed session white and luminance-preserving tone mapping, adapted from Mugen HDR Capture.
//! Windows scRGB 1.0 corresponds to 80 nits; Auto resolves Windows SDR reference white in
//! `display_color`.

use crate::error::Error;
use crate::frame::Frame;
use crate::traits::{MAX_HDR_WHITE_NITS, MIN_HDR_WHITE_NITS};

const KNEE: f32 = 0.75;

/// Decode positive finite IEEE 754 binary16 samples. Negative and invalid samples are black.
fn linear_value(bits: u16) -> f32 {
    let exponent = (bits >> 10) & 31;
    let fraction = bits & 1023;
    if bits & 0x8000 != 0 || exponent == 31 {
        return 0.0;
    }
    if exponent == 0 {
        return f32::from(fraction) * 2.0_f32.powi(-24);
    }
    (1.0 + f32::from(fraction) / 1024.0) * 2.0_f32.powi(i32::from(exponent) - 15)
}

/// sRGB transfer applied to a linear display-relative value.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to byte range"
)]
fn encode_srgb(x: f32) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let s = if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Fixed luminance shoulder adapted from Mugen HDR Capture ToneMap.cs.
/// A shared RGB scale preserves hue; compress only out-of-gamut highlights.
fn map_rgb(r: f32, g: f32, b: f32) -> [f32; 3] {
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luminance <= 0.0 {
        return [0.0; 3];
    }
    let mapped = if luminance <= KNEE {
        luminance
    } else {
        KNEE + 0.25 * (luminance - KNEE) / (0.25 + luminance - KNEE)
    };
    let scale = mapped / luminance;
    let (r, g, b) = (r * scale, g * scale, b * scale);
    let peak = r.max(g).max(b);
    if peak > 1.0 {
        let compression = (1.0 - mapped) / (peak - mapped);
        [
            mapped + (r - mapped) * compression,
            mapped + (g - mapped) * compression,
            mapped + (b - mapped) * compression,
        ]
    } else {
        [r, g, b]
    }
}

/// Immutable tables per capture session. Avoid three power calls per pixel.
pub(super) struct HdrCurve {
    scaled: Vec<f32>,
    srgb: Vec<u8>,
}

impl HdrCurve {
    /// Builds lookup tables for a session's reference white, clamped to the supported range.
    pub(super) fn new(white_nits: u32) -> Self {
        let white = f32::from(
            u16::try_from(white_nits.clamp(MIN_HDR_WHITE_NITS, MAX_HDR_WHITE_NITS)).unwrap_or(200),
        ) / 80.0;
        Self {
            scaled: (0..=u16::MAX)
                .map(|bits| linear_value(bits).min(125.0) / white)
                .collect(),
            srgb: (0..=u16::MAX)
                .map(|i| encode_srgb(f32::from(i) / 65535.0))
                .collect(),
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite normalized RGB is clamped to LUT range"
    )]
    fn convert(&self, r: u16, g: u16, b: u16) -> [u8; 3] {
        let [r, g, b] = [r, g, b].map(|i| self.scaled[usize::from(i)]);
        map_rgb(r, g, b).map(|v| self.srgb[(v.clamp(0.0, 1.0) * 65535.0).round() as usize])
    }
}

/// Converts tightly packed little-endian RGBA16F into the existing BGRA8 frame.
/// Game capture is treated as opaque; no alpha channel or raw float frame is exported.
pub(super) fn normalize_hdr(
    width: u32,
    height: u32,
    seq: u64,
    raw: &[u8],
    curve: &HdrCurve,
) -> Result<Frame, Error> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(8));
    if width == 0 || height == 0 || expected != Some(raw.len()) {
        return Err(Error::InvalidFrame("RGBA16F size mismatch".into()));
    }
    let mut bgra = Vec::with_capacity(raw.len() / 2);
    for pixel in raw.as_chunks::<8>().0 {
        let r = u16::from_le_bytes([pixel[0], pixel[1]]);
        let g = u16::from_le_bytes([pixel[2], pixel[3]]);
        let b = u16::from_le_bytes([pixel[4], pixel[5]]);
        let [r, g, b] = curve.convert(r, g, b);
        bgra.extend_from_slice(&[b, g, r, 255]);
    }
    Frame::from_bgra(width, height, seq, bgra)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_float_values_and_invalid_samples() {
        assert_eq!(linear_value(0), 0.0);
        assert_eq!(linear_value(0x3c00), 1.0);
        assert_eq!(linear_value(0x4100), 2.5);
        assert_eq!(linear_value(1), 2.0_f32.powi(-24));
        for bits in [0xbc00, 0x8000, 0x7c00, 0x7e00, 0xfc00] {
            assert_eq!(HdrCurve::new(200).convert(bits, bits, bits), [0; 3]);
        }
    }

    #[test]
    fn bright_values_have_a_soft_shoulder() {
        let levels = [0, 0x3400, 0x3c00, 0x4100, 0x4400, 0x4800];
        let curve = HdrCurve::new(200);
        let encoded = levels.map(|bits| curve.convert(bits, bits, bits)[0]);
        assert!(encoded.windows(2).all(|p| p[0] < p[1]));
        assert!(curve.convert(0x4100, 0x4100, 0x4100)[0] > 230);
        assert!(curve.convert(0x4100, 0x4100, 0x4100)[0] < 255);
    }

    #[test]
    fn conversion_preserves_dimensions_sequence_and_channel_order() {
        let raw: Vec<u8> = [0x4100_u16, 0, 0x3c00, 0, 0, 0x3c00, 0, 0x3c00]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let frame = normalize_hdr(2, 1, 7, &raw, &HdrCurve::new(200)).unwrap();
        assert_eq!((frame.width(), frame.height(), frame.seq()), (2, 1, 7));
        let curve = HdrCurve::new(200);
        let [r, g, b] = curve.convert(0x4100, 0, 0x3c00);
        assert_eq!(frame.pixel(0, 0), Some([b, g, r, 255]));
        let [r, g, b] = curve.convert(0, 0x3c00, 0);
        assert_eq!(frame.pixel(1, 0), Some([b, g, r, 255]));
        assert_eq!(
            normalize_hdr(2, 1, 7, &raw, &HdrCurve::new(200)).unwrap(),
            frame
        );
    }

    #[test]
    fn lower_reference_white_brightens_the_same_sample() {
        let bright = HdrCurve::new(100);
        let dark = HdrCurve::new(350);
        assert!(
            bright.convert(0x3c00, 0x3c00, 0x3c00)[0] > dark.convert(0x3c00, 0x3c00, 0x3c00)[0]
        );
        assert_eq!(HdrCurve::new(0).scaled, HdrCurve::new(80).scaled);
        assert_eq!(HdrCurve::new(999).scaled, HdrCurve::new(480).scaled);
    }

    #[test]
    fn common_scale_preserves_in_gamut_channel_ratios() {
        let [r, g, b] = map_rgb(1.05, 0.9, 0.5);
        assert!((r / g - 1.05 / 0.9).abs() < 0.0001);
        assert!((g / b - 0.9 / 0.5).abs() < 0.0001);
    }

    #[test]
    fn saturated_highlights_compress_without_independent_channel_clipping() {
        let [r, g, b] = map_rgb(20.0, 5.0, 1.0);
        assert!((r - 1.0).abs() < 0.0001);
        assert!(b > 0.0 && b < g && g < r);
        let l = 0.2126 * 20.0 + 0.7152 * 5.0 + 0.0722;
        let expected = 0.75 + 0.25 * (l - 0.75) / (0.25 + l - 0.75);
        assert!((0.2126 * r + 0.7152 * g + 0.0722 * b - expected).abs() < 0.0001);
    }

    #[test]
    fn lookup_matches_transfer_within_one_byte() {
        let curve = HdrCurve::new(350);
        for rgb in [
            [0x3c00, 0x4000, 0x4200],
            [0x5000, 0x4500, 0x4100],
            [0, 1, 0x7e00],
        ] {
            let [r, g, b] = rgb.map(|i| curve.scaled[usize::from(i)]);
            let expected = map_rgb(r, g, b).map(encode_srgb);
            let actual = curve.convert(rgb[0], rgb[1], rgb[2]);
            for i in 0..3 {
                assert!(actual[i].abs_diff(expected[i]) <= 1);
            }
        }
    }

    #[test]
    fn rejects_invalid_lengths() {
        assert!(normalize_hdr(1, 1, 1, &[0; 7], &HdrCurve::new(200)).is_err());
        assert!(normalize_hdr(1, 1, 1, &[0; 9], &HdrCurve::new(200)).is_err());
        assert!(normalize_hdr(0, 1, 1, &[], &HdrCurve::new(200)).is_err());
    }
}
