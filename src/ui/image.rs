//! Turning a file on disk into pixels: a raster image decoded by the `image`
//! crate, an SVG rasterized by `resvg`.
//!
//! Nothing here knows about terminals, panels or graphics protocols: it hands
//! back a `DynamicImage` and `ui::preview` decides how it reaches the screen.
//! That split is what lets the decoding be exercised without a terminal.

use std::path::Path;

use image::{DynamicImage, ImageReader, Limits, RgbaImage};

use crate::config::PREVIEW_SVG_RASTER_SIDE;

/// Ceiling on what a decoder may allocate for a single preview.
///
/// It is not in `config` with the other caps because it is not a knob anyone
/// would turn: it is the guard that keeps a crafted 1 KB PNG announcing a
/// 40000x40000 canvas from asking for gigabytes on the loop's thread, where
/// the whole budget is one redraw. `PREVIEW_IMAGE_MAX_BYTES` cannot do this
/// job: it bounds the file, and a compressed file says nothing about how big
/// the bitmap it unpacks into is. The image crate's own default is 512 MiB,
/// sized for batch tools; a 24-megapixel photograph —96 MB once it is RGBA—
/// still fits well inside this one.
const DECODE_ALLOC_LIMIT: u64 = 256 * 1024 * 1024;

/// The image at `path`, decoded and ready to be scaled; `None` when it cannot
/// be read or decoded.
///
/// `extension` is only used to tell an SVG —which has to be rasterized, not
/// decoded— from everything else. For the rest the format is taken from the
/// bytes themselves and not from the name, so a JPEG saved as `.png` still
/// shows up.
pub fn load(path: &Path, extension: &str) -> Option<DynamicImage> {
    if extension == "svg" {
        return rasterize_svg(&std::fs::read(path).ok()?);
    }

    let mut reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(DECODE_ALLOC_LIMIT);
    reader.limits(limits);
    reader.decode().ok()
}

/// An SVG rasterized into a box of side `PREVIEW_SVG_RASTER_SIDE` at most,
/// keeping its proportions.
///
/// A vector has no resolution of its own: this is the one it is given before
/// the panel scales it down. Rasterizing to a bounded box is also what makes
/// this safe by construction — an SVG declaring itself 100000 units wide
/// still ends up in the same handful of pixels.
fn rasterize_svg(data: &[u8]) -> Option<DynamicImage> {
    let options = resvg::usvg::Options {
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            // An `<image href="/etc/passwd">` inside the SVG must not make a
            // file manager read that file: usvg's default resolver does
            // exactly that —`std::fs::read` on whatever the href says— and
            // here the file is only being hovered over, not opened. Data URLs
            // keep working: they carry their own bytes and touch nothing.
            resolve_string: Box::new(|_, _| None),
            ..Default::default()
        },
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_data(data, &options).ok()?;

    let size = tree.size();
    let side = PREVIEW_SVG_RASTER_SIDE as f32;
    let scale = (side / size.width()).min(side / size.height());
    let mut pixmap = resvg::tiny_skia::Pixmap::new(
        ((size.width() * scale).round() as u32).max(1),
        ((size.height() * scale).round() as u32).max(1),
    )?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );

    let (width, height) = (pixmap.width(), pixmap.height());
    // `take_demultiplied` and not `data()`: tiny-skia stores its pixels with
    // the alpha already multiplied in and `image` expects them straight.
    // Handing them over as they are darkens everything that is not fully
    // opaque —an antialiased edge, a logo drawn over nothing— by exactly its
    // own transparency.
    RgbaImage::from_raw(width, height, pixmap.take_demultiplied()).map(DynamicImage::ImageRgba8)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::config::PREVIEW_SVG_RASTER_SIDE;

    /// A square SVG with no text in it: `resvg` is built without font support
    /// on purpose (see `Cargo.toml`), so a `<text>` would rasterize to
    /// nothing and the test would be measuring the wrong thing.
    // `r##"…"##` and not `r#"…"#`: a `fill="#204080"` closes the shorter one
    // right in the middle of the attribute.
    const SQUARE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
        <rect width="64" height="64" fill="#204080"/>
        <circle cx="32" cy="32" r="24" fill="#e04020"/>
    </svg>"##;

    #[test]
    fn a_png_is_decoded_at_its_own_size() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("a.png");
        image::RgbaImage::from_pixel(24, 12, image::Rgba([10, 20, 30, 255])).save(&path).unwrap();

        let decoded = load(&path, "png").expect("a PNG written right here has to decode");
        assert_eq!((decoded.width(), decoded.height()), (24, 12));
    }

    // The format comes from the bytes and not from the name on purpose: a
    // photograph saved with the wrong extension is common enough, and there is
    // no reason to show it as metadata when the decoder can read it.
    #[test]
    fn the_format_is_taken_from_the_content_and_not_from_the_extension() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("actually-a-png.jpg");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]))
            .save_with_format(&path, image::ImageFormat::Png)
            .unwrap();

        assert!(load(&path, "jpg").is_some(), "a PNG named .jpg still has to decode");
    }

    #[test]
    fn a_file_with_an_image_name_and_something_else_inside_is_not_decoded() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("not-really.png");
        fs::write(&path, b"this is not a PNG at all").unwrap();

        assert!(load(&path, "png").is_none());
    }

    /// `PREVIEW_IMAGE_MAX_BYTES` bounds the file, and a compressed file says
    /// nothing about the size of the bitmap it unpacks into: this 1.5 MB PNG
    /// of a single flat color asks for 324 MB the moment it is decoded. Without
    /// `DECODE_ALLOC_LIMIT` that allocation would happen on the loop's thread,
    /// just for moving the cursor onto the file.
    ///
    /// It is marked `#[ignore]` because building the file costs those same 324
    /// MB and about seven seconds in a debug build, which is three times what
    /// the whole suite takes. Verified by hand: with the cap in place `load`
    /// says no in under half a millisecond, without ever allocating.
    #[test]
    #[ignore = "allocates 324 MB to build the sample: run it with `cargo test -- --ignored`"]
    fn a_bitmap_over_the_allocation_cap_is_refused_before_it_is_decoded() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("bomb.png");
        image::RgbaImage::from_pixel(9000, 9000, image::Rgba([128, 64, 32, 255]))
            .save(&path)
            .unwrap();

        assert!(
            fs::metadata(&path).unwrap().len() < crate::config::PREVIEW_IMAGE_MAX_BYTES,
            "precondition: the file is under the size cap, so only the allocation cap can stop it"
        );
        assert!(load(&path, "png").is_none());
    }

    #[test]
    fn a_missing_file_is_not_decoded() {
        let d = TempDir::new().unwrap();
        assert!(load(&d.path().join("ghost.png"), "png").is_none());
        assert!(load(&d.path().join("ghost.svg"), "svg").is_none());
    }

    #[test]
    fn an_svg_is_rasterized_keeping_its_proportions() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("square.svg");
        fs::write(&path, SQUARE_SVG).unwrap();

        let raster = load(&path, "svg").expect("a valid SVG has to rasterize");
        assert_eq!(raster.width(), raster.height(), "a square SVG must not come out stretched");
        assert_eq!(raster.width(), PREVIEW_SVG_RASTER_SIDE);
    }

    // A vector has no resolution of its own, so the one it is given must not
    // depend on the numbers written in the file: an SVG declaring itself huge
    // has to end up in the same box as any other, or hovering over it would
    // allocate hundreds of megabytes for a panel of forty by twenty cells.
    #[test]
    fn a_huge_svg_is_still_rasterized_into_the_same_box() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("huge.svg");
        fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40000" height="20000">
                <rect width="40000" height="20000" fill="#123456"/>
            </svg>"##,
        )
        .unwrap();

        let raster = load(&path, "svg").expect("a valid SVG has to rasterize");
        assert!(
            raster.width() <= PREVIEW_SVG_RASTER_SIDE && raster.height() <= PREVIEW_SVG_RASTER_SIDE,
            "the raster of an SVG has to stay inside its box, got {}x{}",
            raster.width(),
            raster.height()
        );
    }

    #[test]
    fn a_broken_svg_is_not_rasterized() {
        let d = TempDir::new().unwrap();
        let path = d.path().join("broken.svg");
        fs::write(&path, b"<svg unclosed").unwrap();

        assert!(load(&path, "svg").is_none());
    }

    // usvg's default resolver reads any path an `<image href>` points at. A
    // preview happens on a cursor move, over a file nobody said to open: it
    // must not turn into reading a second file the user never pointed at.
    #[test]
    fn an_svg_does_not_pull_in_a_file_from_the_disk() {
        let d = TempDir::new().unwrap();
        let secret = d.path().join("secret.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255])).save(&secret).unwrap();

        let path = d.path().join("thief.svg");
        fs::write(
            &path,
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16">
                    <image href="{}" width="16" height="16"/>
                </svg>"#,
                secret.display()
            ),
        )
        .unwrap();

        // The SVG still rasterizes —it is valid— but with nothing in it: the
        // point is that the referenced file is never read.
        let raster = load(&path, "svg").expect("a valid SVG has to rasterize");
        assert!(
            raster.to_rgba8().pixels().all(|p| p.0[3] == 0),
            "the external image must not have been loaded"
        );
    }
}
