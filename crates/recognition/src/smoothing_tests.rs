// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 RM-1 golden tests of the smoothing kernel (the coordinator's rulings of 12-06, test
// 11): σ 1, radius 3, 16.16 fixed point, one rounding half up, replicated edges. The expected bytes
// were computed off-repo by an independent reference of the module's arithmetic (exact integers).
// Images are synthetic arithmetic patterns.

use super::*;

/// 64-bit FNV-1a of `bytes`: one number that pins every byte of a large output.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The 12 x 9 frame of the part tests.
fn frame() -> GrayImage {
    GrayImage::from_fn(12, 9, |x, y| {
        image::Luma([((x * 29 + y * 71 + (x ^ y) * 13) % 256) as u8])
    })
}

// The kernel is σ 1 cut at radius 3: seven weights that sum to one in 16.16. A 7 x 5 template
// smoothed alone, its own edges replicated, gives these bytes on every host.
#[test]
fn rm1_t11_a_template_smoothed_alone_keeps_its_golden_bytes() {
    assert_eq!(SIGMA_MILLI, 1000);
    assert_eq!(RADIUS, 3);
    assert_eq!(WEIGHTS, [291, 3539, 15862, 26152, 15862, 3539, 291]);
    assert_eq!(WEIGHTS.iter().sum::<u64>(), 1 << 16);
    let template = GrayImage::from_fn(7, 5, |x, y| {
        image::Luma([((x * 53 + y * 97 + (x * y) % 5 * 31) % 256) as u8])
    });

    let smoothed = smooth_gray(&template).expect("smoothed");

    assert_eq!(smoothed.dimensions(), (7, 5));
    assert_eq!(
        smoothed.as_raw().as_slice(),
        [
            50, 73, 102, 134, 137, 103, 88, 94, 99, 106, 128, 143, 129, 119, 117, 117, 118, 126,
            139, 135, 127, 108, 114, 115, 112, 115, 118, 119, 105, 98, 96, 100, 106, 108, 101,
        ]
    );
    // The same bytes from the raw pixels; a buffer of the wrong length is refused.
    assert_eq!(
        smooth_gray_pixels(template.as_raw(), (7, 5)).expect("the raw pixels"),
        *smoothed.as_raw()
    );
    assert!(smooth_gray_pixels(&[0; 3], (2, 2)).is_err());
}

// A part of a frame reads its neighbours in the frame past its own edges, and only the frame's
// edges are replicated: the part (3, 2, 5, 4) and the corner part (0, 0, 4, 3) of a 12 x 9 frame
// keep their golden bytes, each the same part of the whole frame smoothed. A part that leaves the
// frame is refused.
#[test]
fn rm1_t11_a_part_of_a_frame_reads_past_its_edges_and_keeps_its_golden_bytes() {
    let frame = frame();
    let whole = smooth_gray(&frame).expect("the whole frame");
    assert_eq!(
        whole.as_raw().as_slice(),
        [
            44, 71, 107, 142, 164, 168, 150, 116, 112, 134, 153, 155, 95, 113, 140, 160, 156, 138,
            128, 126, 133, 136, 129, 108, 145, 139, 145, 153, 147, 136, 136, 144, 140, 122, 103,
            85, 154, 130, 125, 135, 148, 157, 157, 147, 136, 122, 108, 93, 144, 132, 130, 137, 155,
            167, 152, 132, 131, 130, 119, 96, 152, 138, 128, 124, 142, 151, 132, 120, 125, 120,
            113, 105, 151, 124, 106, 102, 117, 130, 128, 126, 125, 120, 125, 135, 139, 128, 116,
            103, 109, 127, 142, 142, 128, 126, 142, 159, 152, 161, 147, 108, 99, 123, 147, 143,
            113, 108, 132, 155,
        ]
    );
    for ((left, top, width, height), golden) in [
        (
            (3, 2, 5, 4),
            &[
                153_u8, 147, 136, 136, 144, 135, 148, 157, 157, 147, 137, 155, 167, 152, 132, 124,
                142, 151, 132, 120,
            ][..],
        ),
        (
            (0, 0, 4, 3),
            &[44, 71, 107, 142, 95, 113, 140, 160, 145, 139, 145, 153][..],
        ),
    ] {
        let part = smooth_region(&frame, (left, top, width, height)).expect("the part");
        assert_eq!(part.dimensions(), (width, height));
        assert_eq!(part.as_raw().as_slice(), golden, "({left}, {top})");
        for y in 0..height {
            for x in 0..width {
                assert_eq!(
                    part.get_pixel(x, y),
                    whole.get_pixel(left + x, top + y),
                    "({left}, {top}) at ({x}, {y})"
                );
            }
        }
    }
    assert!(smooth_region(&frame, (10, 0, 3, 1)).is_err());
    assert!(smooth_region(&frame, (0, 0, 0, 1)).is_err());
}

// A flat image stays flat; one bright pixel spreads as the kernel's outer product; a 64 x 48 frame
// keeps its golden bytes (pinned by their FNV-1a and five samples).
#[test]
fn rm1_t11_a_flat_image_a_point_and_a_64x48_frame_keep_their_golden_bytes() {
    let flat = GrayImage::from_pixel(9, 9, image::Luma([77]));
    assert_eq!(smooth_gray(&flat).expect("flat"), flat);

    let mut point = GrayImage::new(9, 9);
    point.put_pixel(4, 4, image::Luma([255]));
    let spread = smooth_gray(&point).expect("the point");
    let mut expected = vec![0_u8; 81];
    for (row, values) in [
        (2, [1, 3, 5, 3, 1]),
        (3, [3, 15, 25, 15, 3]),
        (4, [5, 25, 41, 25, 5]),
        (5, [3, 15, 25, 15, 3]),
        (6, [1, 3, 5, 3, 1]),
    ] {
        expected[row * 9 + 2..row * 9 + 7].copy_from_slice(&values);
    }
    assert_eq!(spread.as_raw(), &expected);

    let big = GrayImage::from_fn(64, 48, |x, y| {
        image::Luma([((x * 7 + y * 3 + (x * y) % 11 * 17) % 256) as u8])
    });
    let smoothed = smooth_gray(&big).expect("the 64 x 48 frame");
    for ((x, y), value) in [
        ((0, 0), 6),
        ((1, 0), 15),
        ((0, 1), 12),
        ((30, 20), 95),
        ((63, 47), 141),
    ] {
        assert_eq!(smoothed.get_pixel(x, y)[0], value, "({x}, {y})");
    }
    assert_eq!(fnv1a(smoothed.as_raw()), 0x09b5_0835_f44f_0dd8);
}
