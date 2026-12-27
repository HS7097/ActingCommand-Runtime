// SPDX-License-Identifier: AGPL-3.0-only

//! The display adapter's outcome codes, its vocabulary `display_problem` and its locations
//! (Workflow #392 DA-1; model 392 v1.2 §9.1). Every entry is listed in the fragment
//! `contracts/outcome-codes/display-adapter.json`; the outcome guard checks both directions.

actingcommand_contract::outcome_codes! {
    /// Mapping, geometry and first-run calibration.
    pub enum DisplayCode {
        /// A frame, a region or an input box cannot be mapped (value `display_problem`): the run
        /// ends with no input, or the code is the cause of the run's own end (an orientation
        /// mismatch).
        MapUnresolved => "display_map_unresolved": error / declaration_error,
        /// The geometry changed after a frame was taken and before its input: that step sends
        /// nothing. Workflow #392 DA-3 emits it: the host sends no input decided on a frame of
        /// another size than the frame the run's map was built for, and the run ends with it.
        MapStale => "display_map_stale": warning / stability_warning,
        /// Workflow #522 C3 (the coordinator's rulings of 12-20 on the first-run calibration, item
        /// 23): a publication other than the Runtime's own write of an instance's calibration
        /// named `display.calibration`. Refused before the fact write gate; nothing is appended.
        CalibrationKeyReserved => "display_calibration_key_reserved": error / none,
        /// Workflow #522 C3 (item 23; Fail Loud): a run of a calibrated instance met a stored
        /// `display.calibration` record its format cannot read whole: no row of it is taken, and
        /// the run's next calibration replaces it whole.
        CalibrationRecordUnreadable => "display_calibration_record_unreadable": warning / none,
        /// Workflow #522, since 0.12.198 (the coordinator's rulings of 12-28): a run's calibration
        /// took the factor the places of its marks gave in place of the one its sweep had placed.
        CalibrationRefined => "display_calibration_refined": info / none,
        /// Workflow #522, since 0.12.198: the factor the places of a run's calibration's marks gave
        /// did not hold when measured on the same frame (value `display_problem`), so the one the
        /// sweep had placed stands, as if there had been none.
        CalibrationRefinementRefused => "display_calibration_refinement_refused": info / none,
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a frame, a region or an input box cannot be mapped (vocabulary `display_problem`,
    /// model 392 v1.2 §9.1).
    pub enum DisplayProblem: "display_problem" {
        /// The frame is not a pure scale of the package's base, or insets are in use, and the
        /// game declares no display layout.
        LayoutUndeclared => "layout_undeclared",
        /// The scale factor would be below 1: the device is smaller than the base.
        ScaleBelowBase => "scale_below_base",
        /// The mapped region, input box or area has no width or no height left. Workflow #392
        /// DA-2b-B fix round 1 (the coordinator's ruling of 2026-12-03, replacing DA-NEAREST's): an
        /// input box at least one pixel wide and high is never refused with it on the device
        /// side; one with no whole device pixel inward along an axis takes the device pixel
        /// holding the centre of its exact device range there.
        Collapsed => "collapsed",
        /// The mapped region or point lies wholly outside the frame. Workflow #522 S4a: or a
        /// positional box or an input box placed with an anchor does not lie wholly inside it (no
        /// package declares an anchor yet and no production caller gives one).
        OutsideFrame => "outside_frame",
        /// A positional box crosses a third line, names no anchor, and the map is a
        /// translation. Workflow #392 DA-2b-A (0.12.123; the owner's ruling of 2026-12-03): no
        /// longer given; such a box moves whole with the zone of its centre. The word stays
        /// registered for the records of builds before it.
        StraddlesZones => "straddles_zones",
        /// The frame disagrees with the package's orientation, and its display does too or no
        /// rotation says it is a turned frame of an agreeing display: the application is not in
        /// its orientation yet. Until DA-2b the run ends with it; DA-2b makes it only a cause.
        OrientationMismatch => "orientation_mismatch",
        /// Workflow #392 DA-2a: the map moves regions (a translation, or a frame cropped from its
        /// display), which this Runtime does not map yet: translations and crops come with
        /// DA-2b. The run ends with no input. Workflow #392 DA-2b-A: the frame gate maps a
        /// translation of an uncropped frame whose anchor area holds the base, so it names a
        /// cropped frame there and (fix round 1) a translation whose anchor area is smaller than
        /// the base along either axis; under a translation it names an input (the host's, and the
        /// kernel's before it draws one) and a scan's or a list reading's viewports, which move the
        /// list by input. Workflow #392 DA-2b-B: the input side sends under the translations the
        /// frame gate admits, so it names an input only under a cropped frame or a translation
        /// whose anchor area is smaller than the base; a scan's and a list reading's viewports
        /// still.
        TranslationUnsupported => "translation_unsupported",
        /// Workflow #392 DA-2a: the map is not the plain identity (a pure scale) and the input
        /// side does not map the input to the device frame: the step sends nothing and the run
        /// ends. Workflow #392 DA-3 maps every input under a pure scale whose double is a whole
        /// number (3/2, 2, 5/2, 3, ...) except a vertical-brake drag, whose brake the contract
        /// holds at exactly 100 pixels while the map would change it; it refuses every input under
        /// any other pure scale, where a point on a box's edge can map outside the box's device
        /// box. Workflow #392 DA-3b sends the vertical-brake drag under those scales as a drag
        /// with a pause and a brake, so the token no longer names it. Workflow #392 DA-5ab: a Lab
        /// operation's input (an element, coordinates or a declared operation) on a frame of
        /// another size than its package leaves under that frame's map as a run's input does, so
        /// the token names it only under such a scale (5/4), as a run's. Workflow #392
        /// DA-NEAREST: the input side sends under every pure scale, a point that rounds outside
        /// its device box going to the box's nearest pixel, so no input is refused with it.
        InputScaleUnsupported => "input_scale_unsupported",
        /// Workflow #392 DA-2a: the game's declaration measures on the safe area and the frame's
        /// geometry has no insets: a handset that declares no device model (Workflow #392
        /// DA-4b-D: no backend reads a cutout); the value of the host's
        /// `contained_task_geometry_unavailable`.
        SafeAreaUnavailable => "safe_area_unavailable",
        /// Workflow #392 DA-4b-D: the safe-area declaration directory or one of its files cannot
        /// be read, or a file breaks `actingcommand.display-safe-area.v1` (value `json_pointer`).
        SafeAreaDeclarationInvalid => "safe_area_declaration_invalid",
        /// Workflow #392 DA-4b-D: two declaration files declare one device model.
        SafeAreaModelRepeated => "safe_area_model_repeated",
        /// Workflow #392 DA-4b-D: no declaration file declares the device model the instance
        /// declares.
        SafeAreaModelUndeclared => "safe_area_model_undeclared",
        /// Workflow #392 DA-4b-D: the device model's declaration file covers no display size and
        /// rotation the frame shows.
        SafeAreaFormUndeclared => "safe_area_form_undeclared",
        /// Workflow #392 DA-L0: the frame's width over its height is below the base's (a frame
        /// taller than the base's ratio), so that, brought to the base's height, it is narrower
        /// than the base. No map refuses with it: the Lab's layout probe, which measures the room
        /// a frame of the base's ratio or wider has across, refuses such a frame with it.
        RatioBelowBase => "ratio_below_base",
        /// Workflow #392 DA-2b-B: under a translation a box or a point the kernel found on the
        /// scale frame (a template's match, a located text, a candidate's click placed from its
        /// anchor's match), which an input follows, lies in the room between two zones' stretches,
        /// where the nine-grid places no base box or point: the input cannot be made in base
        /// coordinates and nothing is sent. Fix round 1 (the coordinator's ruling): only a box or
        /// a point lying wholly in that room along an axis; one with a part outside it is clicked
        /// in its longest part that has a base box, a `target_center` tap at the point of it
        /// nearest its centre that has a base point.
        BetweenZones => "between_zones",
        /// Workflow #392 (`runtime-client` 22; the coordinator's rulings of 12-05): a
        /// `DisplayRuleView` names no base and the task package registry holds no admitted
        /// package of its game (none admitted yet, the admission after the start included): there
        /// is no base to judge the frame by. No map refuses with it.
        BaseUndeclared => "base_undeclared",
        /// Workflow #392 (`runtime-client` 22; the coordinator's rulings of 12-05): a
        /// `DisplayRuleView` names no base and the admitted packages of its game the task package
        /// registry holds have more than one coordinate space: no one base to judge the frame by.
        /// No map refuses with it.
        BaseNotUnique => "base_not_unique",
        /// Workflow #392 (`runtime-client` 22; the coordinator's rulings of 12-05, item 19): a
        /// `DisplayRuleView` states no known rotation of the frame's display (none, or
        /// `not_provided_by_source`), and the instance declares a device model under a rule on
        /// the safe area, whose declaration gives insets by the display's size and rotation: the
        /// Runtime cannot judge the frame. It does not say a run would be refused. No map refuses
        /// with it.
        RotationUnknown => "rotation_unknown",
        /// Workflow #522 C2b (the coordinator's rulings of 12-20 on the first-run calibration,
        /// items 4 and 5): the instance's rule is `calibrated` and the Runtime holds no
        /// calibration of the display to use. Since C3 a run finds its own; a request that
        /// cannot calibrate a display still answers this word.
        CalibrationMissing => "calibration_missing",
        /// Workflow #522 C3 (the coordinator's rulings of 12-20 on the first-run calibration, items
        /// 2, 11 and 27): a run's calibration of its first frame of a display found no candidate
        /// factor on which each mark of a declared page is found exactly once, over the frame's
        /// range and the factor's whole range.
        CalibrationUnmatched => "calibration_unmatched",
        /// Workflow #522 C3 (items 2, 12 and 27): a run's calibration found qualifying candidates,
        /// but the one whose marks lie nearest where the map moves them lies beyond the tolerance.
        CalibrationMisplaced => "calibration_misplaced",
        /// Workflow #522 C3 (items 7, 25 and 27): a run's calibration placed a factor, but under it
        /// the feature package's pages did not recognise the declared page alone, on the frame it
        /// was found on or on the frame taken after it.
        CalibrationUnverified => "calibration_unverified",
        /// Workflow #522 C3 (item 27): the instance's rule is `calibrated`, but its game root
        /// holds no `display-calibration.json` (or one the Runtime refuses), no `pages.json`, or no
        /// feature package of the run's server, or a mark of the declaration is not one the
        /// feature package can measure by.
        CalibrationUndeclared => "calibration_undeclared",
    }
}

actingcommand_contract::outcome_locations! {
    /// Where in the adapter a mapping failed (the value of `stage`).
    pub enum DisplayLocation {
        /// Building the map of one frame.
        MapBuild => "display_map_build",
        /// Mapping a region of the package into the scale frame.
        RegionMap => "display_region_map",
        /// Mapping an input box or point of the package to the device frame.
        InputMap => "display_input_map",
        /// Workflow #522 C3 (the coordinator's rulings of 12-20 on the first-run calibration, item
        /// 27): a run's calibration of a display's factor on its frame (its sweep, its placement,
        /// its verification and its record).
        Calibration => "display_calibration",
    }
}
