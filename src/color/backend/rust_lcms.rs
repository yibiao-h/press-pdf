//! Optional pure Rust Little CMS backend. Plans are immutable and can be
//! shared by the page cache without sharing mutable per-call scratch space.

use super::{IccBackend, IccProfile, RenderingIntent, TransformFlags};
use lcms::api::{flags, ColorSpace, Format, Intent, Plan, PlanOptions, Profile};

/// Little CMS implemented by the pure Rust `lcms` crate.
pub struct LcmsBackend;

/// A validated Gray, RGB or CMYK input plan with packed RGB output.
pub struct ToSrgb(Plan);

/// A separation plan whose source has `N` components and whose output is CMYK8.
pub struct ToCmyk<const N: usize>(Plan);

fn options(intent: RenderingIntent, settings: TransformFlags) -> PlanOptions {
    let intent = match intent {
        RenderingIntent::Perceptual => Intent::Perceptual,
        RenderingIntent::RelativeColorimetric => Intent::RelativeColorimetric,
        RenderingIntent::Saturation => Intent::Saturation,
        RenderingIntent::AbsoluteColorimetric => Intent::AbsoluteColorimetric,
    };
    let mut bits = flags::NO_CACHE;
    if settings.black_point_compensation {
        bits |= flags::BLACK_POINT_COMPENSATION;
    }
    PlanOptions::new().intent(intent).flags(bits)
}

fn cmyk_profile(profile: &IccProfile) -> Option<Profile> {
    let icc = Profile::open(profile.bytes()).ok()?;
    (profile.n_components() == 4 && icc.color_space() == ColorSpace::Cmyk).then_some(icc)
}

impl ToSrgb {
    fn convert(&self, format: Format, input: &[u8]) -> Option<Vec<u8>> {
        if self.0.input_format() != format || !input.len().is_multiple_of(format.pixel_size()) {
            return None;
        }
        let count = input.len() / format.pixel_size();
        let mut out = vec![0; count.checked_mul(3)?];
        self.0.transform(input, &mut out);
        Some(out)
    }
}

impl<const N: usize> ToCmyk<N> {
    fn convert(&self, input: [f32; N]) -> [f32; 4] {
        let src = input.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        let mut dst = [0; 4];
        self.0.transform(&src, &mut dst);
        dst.map(|v| f32::from(v) / 255.0)
    }
}

impl IccBackend for LcmsBackend {
    type SrgbTransform = ToSrgb;
    type CmykRetarget = ToCmyk<4>;
    type SrgbToCmykTransform = ToCmyk<3>;

    fn build_srgb_transform(
        profile: &IccProfile,
        intent: RenderingIntent,
        flags: TransformFlags,
    ) -> Option<ToSrgb> {
        let source = Profile::open(profile.bytes()).ok()?;
        let input = match (profile.n_components(), source.color_space()) {
            (1, ColorSpace::Gray) => Format::GRAY_8,
            (3, ColorSpace::Rgb) => Format::RGB_8,
            (4, ColorSpace::Cmyk) => Format::CMYK_8,
            _ => return None,
        };
        Plan::with_options(&source, &Profile::srgb(), input, Format::RGB_8, &options(intent, flags))
            .ok()
            .map(ToSrgb)
    }

    fn convert_cmyk_pixel(transform: &ToSrgb, cmyk: [u8; 4]) -> Option<[u8; 3]> {
        if transform.0.input_format() != Format::CMYK_8 {
            return None;
        }
        let mut pixel = [0; 3];
        transform.0.transform(&cmyk, &mut pixel);
        Some(pixel)
    }

    fn convert_cmyk_buffer(transform: &ToSrgb, cmyk: &[u8]) -> Option<Vec<u8>> {
        transform.convert(Format::CMYK_8, cmyk)
    }

    fn convert_rgb_buffer(transform: &ToSrgb, rgb: &[u8]) -> Option<Vec<u8>> {
        transform.convert(Format::RGB_8, rgb)
    }

    fn convert_gray_buffer(transform: &ToSrgb, gray: &[u8]) -> Option<Vec<u8>> {
        transform.convert(Format::GRAY_8, gray)
    }

    fn build_cmyk_retarget(
        src_profile: &IccProfile,
        dst_profile: &IccProfile,
        intent: RenderingIntent,
        flags: TransformFlags,
    ) -> Option<ToCmyk<4>> {
        Plan::with_options(
            &cmyk_profile(src_profile)?,
            &cmyk_profile(dst_profile)?,
            Format::CMYK_8,
            Format::CMYK_8,
            &options(intent, flags),
        )
        .ok()
        .map(ToCmyk)
    }

    fn retarget_cmyk_pixel(transform: &ToCmyk<4>, cmyk: [f32; 4]) -> [f32; 4] {
        transform.convert(cmyk)
    }

    fn build_srgb_to_cmyk(
        dst_profile: &IccProfile,
        intent: RenderingIntent,
        flags: TransformFlags,
    ) -> Option<ToCmyk<3>> {
        Plan::with_options(
            &Profile::srgb(),
            &cmyk_profile(dst_profile)?,
            Format::RGB_8,
            Format::CMYK_8,
            &options(intent, flags),
        )
        .ok()
        .map(ToCmyk)
    }

    fn convert_srgb_to_cmyk_pixel(transform: &ToCmyk<3>, rgb: [f32; 3]) -> [f32; 4] {
        transform.convert(rgb)
    }
}
