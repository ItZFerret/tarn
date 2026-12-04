//! Stage 5 and 6: the water. Ties together flow routing ([`crate::flow`]),
//! lakes ([`crate::lake`]), the choice of rivers ([`crate::network`]), their
//! center lines ([`crate::river`]) and their channels ([`crate::channel`]).
//!
//! The order matters, because each step changes the ground the next one
//! reads:
//!
//! 1. Route water over the eroded terrain to find the main valley.
//! 2. Dam that valley at the best site for a lake.
//! 3. Route again. The dammed valley now fills up, which gives the lake its
//!    level and outline, and sends the river through it and over the dam.
//! 4. Trace the rivers on this final routing and carve their channels.

use crate::channel::carve;
use crate::desc::TerrainDesc;
use crate::flow::{route, seal_inland_basins, trace_upstream};
use crate::grid::Grid;
use crate::lake::{Lake, build_dam, find_lakes};
use crate::network::{SOURCE_AREA, main_mouth, trace_network};
use crate::river::River;

/// Everything the hydrology stage produces.
pub(crate) struct Hydrology {
    /// See [`crate::Terrain::water_surface`].
    pub(crate) water_surface: Vec<f32>,
    /// See [`crate::Terrain::water_flow`].
    pub(crate) water_flow: Vec<[f32; 2]>,
    /// See [`crate::Terrain::flow_accumulation`].
    pub(crate) flow_accumulation: Vec<f32>,
    /// See [`crate::Terrain::rivers`].
    pub(crate) rivers: Vec<River>,
    /// See [`crate::Terrain::lakes`].
    pub(crate) lakes: Vec<Lake>,
}

/// Adds the lake and the rivers to `heights` and returns the water data.
pub(crate) fn build(heights: &mut [f32], grid: Grid, desc: &TerrainDesc) -> Hydrology {
    seal_inland_basins(heights, grid);
    let first = route(heights, grid);
    if let Some(mouth) = main_mouth(heights, grid, &first) {
        let source_area = SOURCE_AREA * (desc.world_size / 8192.0).powi(2);
        let path = trace_upstream(&first, grid, mouth, source_area);
        build_dam(heights, grid, &first, &path, desc);
    }
    drop(first);

    let flow = route(heights, grid);
    let lakes = find_lakes(heights, grid, &flow);
    let network = trace_network(heights, grid, &flow, &lakes, desc);
    let (water_surface, water_flow) = carve(heights, grid, &network, &lakes);
    Hydrology {
        water_surface,
        water_flow,
        flow_accumulation: flow.area,
        rivers: network.rivers(),
        lakes: lakes.lakes,
    }
}
