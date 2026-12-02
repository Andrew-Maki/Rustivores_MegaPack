//! World generation and presentation: the island itself, its sea, its sky and
//! the things scattered across it.

pub mod foliage;
pub mod heightfield;
pub mod plants;
pub mod sky;
pub mod terrain;
pub mod volcano;
pub mod water;

use bevy::prelude::*;

pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            terrain::TerrainPlugin,
            sky::SkyPlugin,
            water::WaterPlugin,
            foliage::FoliagePlugin,
            volcano::VolcanoPlugin,
        ));
    }
}
