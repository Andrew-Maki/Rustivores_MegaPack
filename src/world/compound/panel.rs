//! The compounds' section of the dev panel.
//!
//! Drawn from [`devpanel`](crate::devpanel) with one call, so the panel only
//! has to know that compounds exist. Two halves, as everywhere in the panel:
//! **where they go** is cut into the terrain and needs the island
//! regenerated; **what they are and how they behave** is live — the shape
//! rebuilds the compounds in place on the next frame, the rest is read every
//! frame.
//!
//! Every slider's range includes its default: egui clamps a value to the
//! slider's range the moment it is drawn, so a default outside it would be
//! silently changed by opening the panel.

use bevy_egui::egui;

use super::{CompoundParams, CompoundShape, CompoundSiting, Compounds};

fn slide<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    label: &str,
    suffix: &str,
) -> bool {
    ui.add(egui::Slider::new(value, range).text(label).suffix(suffix))
        .drag_stopped()
}

/// Draw the section. Returns whether a structural slider was just released,
/// for the panel's auto-rebuild.
pub fn section(
    ui: &mut egui::Ui,
    siting: &mut CompoundSiting,
    params: &mut CompoundParams,
    compounds: &Compounds,
) -> bool {
    let mut released = false;
    egui::CollapsingHeader::new("Compounds").show(ui, |ui| {
        ui.label(format!(
            "{} on this island{}",
            compounds.sites.len(),
            compounds
                .sites
                .iter()
                .map(|site| format!(
                    "  ·  gate {:.0}%{}",
                    site.gate.open * 100.0,
                    if site.gate.opening { " opening" } else { "" }
                ))
                .collect::<String>(),
        ));

        ui.label("where they go — regenerate the island to apply");
        released |= slide(ui, &mut siting.count, 0..=4, "per island", "");
        ui.checkbox(&mut siting.on_glacier, "on the glacier island too");
        released |= slide(ui, &mut siting.side, 20.0..=60.0, "wall length", " m");
        released |= slide(ui, &mut siting.apron, 0.0..=20.0, "level apron", " m");
        released |= slide(ui, &mut siting.blend, 4.0..=40.0, "blend", " m");
        released |= slide(
            ui,
            &mut siting.drop_zone_clearance,
            50.0..=800.0,
            "from drop zone, at least",
            " m",
        );
        released |= slide(
            ui,
            &mut siting.preferred_distance,
            100.0..=1400.0,
            "from drop zone, ideally",
            " m",
        );
        released |= slide(ui, &mut siting.separation, 50.0..=1500.0, "apart", " m");
        released |= slide(
            ui,
            &mut siting.hazard_clearance,
            0.0..=200.0,
            "clear of lava, lake, sea",
            " m",
        );
        released |= slide(ui, &mut siting.max_relief, 1.0..=40.0, "max relief", " m");
        if ui.button("reset siting").clicked() {
            *siting = CompoundSiting::default();
            released = true;
        }

        ui.add_space(4.0);
        ui.label("what they are — rebuilds the compounds at once");
        let shape = &mut params.shape;
        slide(ui, &mut shape.wall_height, 2.0..=8.0, "wall height", " m");
        slide(
            ui,
            &mut shape.wall_thickness,
            0.2..=1.5,
            "wall thickness",
            " m",
        );
        slide(ui, &mut shape.gate_width, 1.0..=8.0, "gate width", " m");
        slide(
            ui,
            &mut shape.building_width,
            4.0..=14.0,
            "building across",
            " m",
        );
        slide(
            ui,
            &mut shape.building_depth,
            4.0..=12.0,
            "building deep",
            " m",
        );
        slide(ui, &mut shape.roof_height, 2.0..=8.0, "roof height", " m");
        slide(
            ui,
            &mut shape.catwalk_height,
            1.0..=6.0,
            "catwalk height",
            " m",
        );
        slide(
            ui,
            &mut shape.catwalk_width,
            0.8..=3.0,
            "catwalk width",
            " m",
        );
        slide(
            ui,
            &mut shape.catwalk_length,
            4.0..=30.0,
            "catwalk length",
            " m",
        );
        slide(
            ui,
            &mut shape.stair_pitch_degrees,
            20.0..=75.0,
            "stair pitch",
            "°",
        );
        slide(ui, &mut shape.stair_width, 0.5..=2.5, "stair width", " m");
        ui.label("animals take no slope steeper than steering's max steepness (~46°)");
        if ui.button("reset shape").clicked() {
            *shape = CompoundShape::default();
        }

        ui.add_space(4.0);
        ui.label("the gate — live");
        slide(
            ui,
            &mut params.gate_trigger,
            1.0..=15.0,
            "opens within",
            " m",
        );
        slide(
            ui,
            &mut params.gate_open_seconds,
            0.2..=10.0,
            "opens in",
            " s",
        );
        slide(
            ui,
            &mut params.gate_hold_seconds,
            0.0..=20.0,
            "holds open",
            " s",
        );
        slide(
            ui,
            &mut params.gate_close_seconds,
            0.5..=30.0,
            "closes in",
            " s",
        );

        ui.add_space(4.0);
        ui.label("ladder and bodies — live");
        slide(
            ui,
            &mut params.ladder_reach,
            0.5..=4.0,
            "ladder reach",
            " m",
        );
        slide(
            ui,
            &mut params.ladder_seconds,
            0.3..=8.0,
            "ladder climb",
            " s",
        );
        slide(
            ui,
            &mut params.body_clearance,
            0.0..=1.0,
            "spare width to pass",
            " m",
        );
        slide(
            ui,
            &mut params.wall_probe,
            1.0..=20.0,
            "wall look-ahead",
            " m",
        );
        slide(
            ui,
            &mut params.wall_penalty,
            0.0..=200.0,
            "wall avoidance",
            "",
        );

        ui.add_space(4.0);
        ui.label("raptors — applied at the next island roll");
        ui.checkbox(
            &mut params.ensure_pack,
            "an island with compounds always has a pack",
        );
        ui.checkbox(
            &mut params.packs_haunt,
            "packs make their territory near one",
        );
        slide(
            ui,
            &mut params.haunt_distance,
            0.0..=400.0,
            "that far outside",
            " m",
        );
        if ui.button("reset live values").clicked() {
            *params = CompoundParams {
                shape: params.shape.clone(),
                ..CompoundParams::default()
            };
        }
    });
    released
}
