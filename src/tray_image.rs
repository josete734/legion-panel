//! Take an owned snapshot while a notification sender still owns its HICON.

/// Over black, RGB is already premultiplied. Over white, each channel
/// additionally contains 255 - alpha. GDI's high byte can be meaningless.
#[cfg(any(windows, test))]
fn pixel(black: u32, white: u32) -> u32 {
    let [b, g, r, _] = black.to_le_bytes();
    let [wb, wg, wr, _] = white.to_le_bytes();
    // The smallest difference keeps alpha >= every channel despite rounding.
    // Legacy XOR inversion cannot be encoded in ARGB. Keep its look on black.
    let through = wb
        .saturating_sub(b)
        .min(wg.saturating_sub(g))
        .min(wr.saturating_sub(r));
    u32::from_le_bytes([b, g, r, 255 - through])
}

/// Draw into two halves of one fixed-size, top-down DIB. DI_NORMAL lets
/// Windows apply either source alpha or the icon's AND and XOR masks.
#[cfg(windows)]
pub fn rasterize(handle: isize) -> Option<crate::canvas::Image> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
            DeleteDC, DeleteObject, GdiFlush, SelectObject,
        },
        UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx, HICON},
    };

    const SIDE: i32 = 48;
    const COUNT: usize = (SIDE * SIDE) as usize;
    let icon = handle as HICON;
    if icon.is_null() {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIDE,
            biHeight: -2 * SIDE,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut image = crate::canvas::Image::new(SIDE, SIDE, 0);
    // SAFETY: the private DC and bitmap never escape. The borrowed icon is
    // passed only to USER32, which can reject a stale handle.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() {
            DeleteDC(dc);
            return None;
        }
        let previous = SelectObject(dc, bitmap);
        if !previous.is_null() && !bits.is_null() {
            // Each half has COUNT aligned u32 pixels with no row padding.
            // Only read them after GdiFlush.
            let bits = bits.cast::<u32>();
            bits.write_bytes(0, COUNT);
            bits.add(COUNT).write_bytes(255, COUNT);
            let draw = |y| DrawIconEx(dc, 0, y, icon, SIDE, SIDE, 0, null_mut(), DI_NORMAL);
            if draw(0) != 0 && draw(SIDE) != 0 && GdiFlush() != 0 {
                let samples = std::slice::from_raw_parts(bits, 2 * COUNT);
                let (black, white) = samples.split_at(COUNT);
                for (out, (&b, &w)) in image.px.iter_mut().zip(black.iter().zip(white)) {
                    *out = pixel(b, w);
                }
            }
        }
        if !previous.is_null() {
            SelectObject(dc, previous);
        }
        DeleteDC(dc);
        DeleteObject(bitmap);
    }
    image.px.iter().any(|&p| p != 0).then_some(image)
}

#[cfg(test)]
mod tests {
    use super::pixel;

    #[test]
    fn masks_distinguish_transparent_black_white_and_inverted_pixels() {
        assert_eq!(pixel(0xff00_0000, 0x00ff_ffff), 0);
        assert_eq!(pixel(0, 0), 0xff00_0000);
        assert_eq!(pixel(0x00ff_ffff, 0xffff_ffff), 0xffff_ffff);
        assert_eq!(pixel(0xffff_ffff, 0), 0xffff_ffff);
    }

    #[test]
    fn every_alpha_preserves_premultiplied_colour_without_darkening_edges() {
        for alpha in 0..=u8::MAX {
            let [b, g, r] = [alpha / 4, alpha, alpha / 2];
            let white = [b, g, r, 0].map(|c| c + (255 - alpha));
            let p = pixel(
                u32::from_le_bytes([b, g, r, 255]),
                u32::from_le_bytes(white),
            );
            assert_eq!(p.to_le_bytes(), [b, g, r, alpha]);
        }
    }

    #[test]
    fn rounded_channels_never_exceed_alpha() {
        assert_eq!(pixel(0x0080_4020, 0x00ff_c0a0), 0x8080_4020);
    }

    #[cfg(windows)]
    #[test]
    fn monochrome_icon_remains_owned_by_the_sender() {
        use super::rasterize;
        use std::ptr::null_mut;
        use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIcon, DestroyIcon};

        assert!(rasterize(0).is_none());
        // SAFETY: both masks have 32 rows of 32 bits. The left half is
        // transparent and the right half is opaque black.
        let and = [[255, 255, 0, 0]; 32];
        let xor = [0; 128];
        let icon = unsafe {
            CreateIcon(
                null_mut(),
                32,
                32,
                1,
                1,
                and.as_flattened().as_ptr(),
                xor.as_ptr(),
            )
        };
        assert!(!icon.is_null());
        let image = rasterize(icon as isize);
        // SAFETY: the test created the icon and still owns it.
        assert_ne!(unsafe { DestroyIcon(icon) }, 0);
        let image = image.unwrap();
        assert_eq!(image.px[0], 0);
        assert_eq!(image.px[image.w - 1], 0xff00_0000);
    }
}
