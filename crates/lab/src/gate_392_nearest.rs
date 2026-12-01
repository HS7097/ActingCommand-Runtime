// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #392 DA-NEAREST (`contracts/display-adapter.md` sections 10, 12 and 13): on a stored
//! frame of 1334x750 for a 1280x720 package the Lab plans in the base, and a press planned there
//! leaves for the device. The stored scene is brought to the base as every offline command takes it
//! (`scene_in_base`), its `frame_coordinates` in the base form; a press in the base then takes the
//! map the Lab's press takes on a frame of that size (`lab_display_map`) through the run's one exit
//! (`DisplayMap::send_input`), each point inside the device box of its box, where every press on
//! such a frame was refused `input_scale_unsupported` before. 1334x750 is 667/640 across and 25/24
//! down (the display adapter's gate). The frame is synthetic, one colour throughout; no Runtime, no
//! device.

use crate::{DisplayRect, FrameCoordinates, lab_display_map, scene_in_base};
use actingcommand_contract::{CaptureExtent, InputAction};
use actingcommand_recognition::Scene;

const BASE: (u32, u32) = (1280, 720);

/// A synthetic scene of `width` x `height`, one colour throughout.
fn scene(width: u32, height: u32) -> Scene {
    let pixels = (0..width * height)
        .flat_map(|_| [200_u8, 40, 40])
        .collect::<Vec<u8>>();
    Scene::from_rgb8(width, height, &pixels).expect("a synthetic scene")
}

/// The stored 1334x750 scene is read on the base, reduced from 1334x750. Presses planned on it in
/// the base leave inside the device boxes of their boxes, by hand: (1, 1) in (1, 1, 2, 2), inward
/// (2, 2, 1, 1), goes to (1, 1) (1.04 and 1.04) and moves one into it, (2, 2); (12, 12) in
/// (11, 11, 2, 2), inward (12, 12, 1, 1), goes to (13, 13) (12.506 and 12.5, up) and moves one
/// back, (12, 12); the base's centre (640, 360) in (600, 340, 80, 40) goes to (667, 375), and the
/// base's far corner (1279, 719) in (1270, 710, 10, 10) to (1333, 749) (1332.96 and 748.96), the
/// frame's last pixel, both unmoved.
#[test]
fn nearest_a_press_planned_on_a_stored_1334x750_frame_leaves_inside_its_device_box() {
    let (reduced, coordinates) = scene_in_base(Some(BASE), scene(1334, 750))
        .unwrap_or_else(|error| panic!("{}: {}", error.code, error.message));
    assert_eq!((reduced.width(), reduced.height()), BASE);
    assert_eq!(
        coordinates,
        Some(FrameCoordinates::observed(BASE, (1334, 750)))
    );
    let map = lab_display_map(BASE, (1334, 750)).expect("the frame gate's map of 1334x750");
    let device = CaptureExtent::new(1334, 750);
    for (point, input_box, sent) in [
        ((1, 1), DisplayRect::new(1, 1, 2, 2), (2, 2)),
        ((12, 12), DisplayRect::new(11, 11, 2, 2), (12, 12)),
        ((640, 360), DisplayRect::new(600, 340, 80, 40), (667, 375)),
        (
            (1279, 719),
            DisplayRect::new(1270, 710, 10, 10),
            (1333, 749),
        ),
    ] {
        assert_eq!(
            map.send_input(
                &InputAction::Tap {
                    x: point.0,
                    y: point.1
                },
                &[input_box],
                device
            ),
            Ok(InputAction::Tap {
                x: sent.0,
                y: sent.1
            }),
            "{point:?} in {input_box:?}"
        );
    }
}
