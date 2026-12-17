//! The flyers' section of the dev panel, drawn from
//! [`devpanel`](crate::devpanel) with one call.
//!
//! What they are made of and how many there are is baked in, so a change to
//! those rebuilds the flocks on the next frame; how they fly, flush and call
//! is read every frame. Every slider's range includes its default, because
//! egui clamps a value to its slider the moment it is drawn.

use bevy_egui::egui;

use super::{Flocks, FlyerParams, FlyerSpecies, Haunt};

fn slide<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    label: &str,
    suffix: &str,
) {
    ui.add(egui::Slider::new(value, range).text(label).suffix(suffix));
}

/// Draw the section. `editing` is which kind the per-kind sliders show.
pub fn section(ui: &mut egui::Ui, params: &mut FlyerParams, flocks: &Flocks, editing: &mut usize) {
    egui::CollapsingHeader::new("Flyers  (live; bodies and numbers rebuild the flocks)").show(
        ui,
        |ui| {
            ui.checkbox(&mut params.enabled, "flyers");
            let [soaring, flushed, carrion] = flocks.modes();
            ui.label(format!(
                "{} flocks, {} flyers on this island  —  {soaring} circling, {flushed} flushed, \
                 {carrion} over a kill",
                flocks.list.len(),
                flocks.flyer_count(),
            ));

            ui.label("every flock");
            slide(
                ui,
                &mut params.clearance,
                1.0..=40.0,
                "clear of the ground by",
                " m",
            );
            slide(
                ui,
                &mut params.flushed_seconds,
                1.0..=90.0,
                "flushed, flies off for",
                " s",
            );
            slide(
                ui,
                &mut params.circling_seconds[0],
                5.0..=300.0,
                "circles one spot, at least",
                " s",
            );
            slide(
                ui,
                &mut params.circling_seconds[1],
                5.0..=600.0,
                "and at most",
                " s",
            );
            ui.label("scavengers at a kill");
            slide(
                ui,
                &mut params.carrion_range,
                0.0..=2000.0,
                "notice it from",
                " m",
            );
            slide(
                ui,
                &mut params.carrion_seconds,
                10.0..=1800.0,
                "for this long after it died",
                " s",
            );
            slide(
                ui,
                &mut params.carrion_height,
                4.0..=80.0,
                "circle it at",
                " m up",
            );
            slide(
                ui,
                &mut params.carrion_radius,
                5.0..=80.0,
                "in a circle of",
                " m",
            );

            if params.species.is_empty() {
                return;
            }
            *editing = (*editing).min(params.species.len() - 1);
            ui.horizontal_wrapped(|ui| {
                ui.label("editing:");
                for (index, species) in params.species.iter().enumerate() {
                    ui.radio_value(editing, index, &species.name);
                }
            });
            let species = &mut params.species[*editing];
            ui.label(format!(
                "{}: {:.1} m across the wings, over the {} island",
                species.name,
                species.body.wingspan,
                species.island.name(),
            ));
            ui.label("how many — rebuilds the flocks");
            slide(ui, &mut species.flocks, 0..=10, "flocks", "");
            slide(ui, &mut species.flock[0], 1..=12, "in a flock, fewest", "");
            slide(ui, &mut species.flock[1], 1..=12, "most", "");
            slide(ui, &mut species.body.wingspan, 0.5..=12.0, "wingspan", " m");
            ui.label("how it flies");
            slide(ui, &mut species.airspeed, 2.0..=30.0, "airspeed", " m/s");
            slide(
                ui,
                &mut species.turn_radius,
                1.0..=60.0,
                "tightest turn",
                " m",
            );
            slide(ui, &mut species.flap_rate, 0.2..=8.0, "wingbeats", "/s");
            slide(ui, &mut species.flap_swing, 0.0..=1.2, "wingbeat", " rad");
            slide(
                ui,
                &mut species.flaps,
                0.0..=1.0,
                "share of the time flapping",
                "",
            );
            slide(
                ui,
                &mut species.dihedral,
                -0.2..=0.5,
                "wings held up by",
                " rad",
            );
            slide(
                ui,
                &mut species.height[0],
                2.0..=200.0,
                "circles at least",
                " m up",
            );
            slide(
                ui,
                &mut species.height[1],
                2.0..=300.0,
                "and at most",
                " m up",
            );
            slide(
                ui,
                &mut species.circle[0],
                5.0..=300.0,
                "circle, smallest",
                " m",
            );
            slide(ui, &mut species.circle[1], 5.0..=400.0, "largest", " m");
            slide(
                ui,
                &mut species.roam,
                50.0..=1500.0,
                "ranges from home",
                " m",
            );
            ui.horizontal(|ui| {
                ui.label("lives over:");
                for haunt in Haunt::ALL {
                    ui.radio_value(&mut species.haunt, haunt, haunt.name());
                }
            });
            ui.label("what it does");
            slide(
                ui,
                &mut species.flush_distance,
                0.0..=200.0,
                "flushes from the hunter at",
                " m",
            );
            ui.checkbox(&mut species.scavenger, "comes to a fresh kill");
            slide(
                ui,
                &mut species.call_interval,
                1.0..=120.0,
                "calls every",
                " s",
            );
            slide(
                ui,
                &mut species.call_distance,
                10.0..=600.0,
                "heard to",
                " m",
            );
            if ui.button("reset this kind").clicked() {
                let name = species.name.clone();
                if let Some(fresh) = FlyerSpecies::all().into_iter().find(|it| it.name == name) {
                    *species = fresh;
                }
            }
            if ui.button("reset section").clicked() {
                *params = FlyerParams::default();
            }
        },
    );
}
