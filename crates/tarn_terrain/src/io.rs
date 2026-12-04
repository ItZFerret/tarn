//! Saving and loading a [`Terrain`] as a simple binary cache file.
//!
//! Generation takes seconds; loading takes a fraction of one. The format is
//! private to this crate and versioned: a file written by a different
//! version is rejected, and the caller should just generate again.
//!
//! Layout, all little-endian:
//!
//! ```text
//! magic "TARNTERR", version: u32
//! the TerrainDesc, field by field (the landform as a u32: 0 coastal,
//! 1 volcanic)
//! river count: u32, then per river: point count: u32, points (6 x f32 each)
//! lake count: u32, then per lake: 5 x f32
//! waterfall count: u32, then per waterfall: point count: u32, points
//! (3 x f32 each), width, speed, into_sea (1.0 or 0.0) as f32
//! vent count: u32, then per vent: 4 x f32
//! lava flow count: u32, then per flow: point count: u32, points
//! (3 x f32 each), width as f32
//! heights, water_surface, water_flow, wetness, sediment,
//! flow_accumulation, shore_distance: resolution^2 values each (f32)
//! ```

use crate::desc::{Landform, TerrainDesc};
use crate::falls::Waterfall;
use crate::lake::Lake;
use crate::lava::{LavaFlow, Vent};
use crate::river::{River, RiverPoint};
use crate::terrain::Terrain;
use glam::{Vec2, Vec3};
use std::fs::File;
use std::io::{BufReader, BufWriter, Error, ErrorKind, Read, Result, Write};
use std::path::Path;

/// First bytes of every terrain file.
const MAGIC: &[u8; 8] = b"TARNTERR";
/// Bumped whenever the layout above or the meaning of the data changes, and
/// whenever the generator changes what it produces, so that caches of
/// terrain made by an older generator are regenerated.
const VERSION: u32 = 5;
/// Number of `f32` values stored per grid sample across all layers.
const FLOATS_PER_SAMPLE: u64 = 8;

/// An "invalid data" error with a message.
fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidData, format!("terrain file: {message}"))
}

/// Writes a slice of floats as raw little-endian bytes.
fn write_floats(out: &mut impl Write, values: &[f32]) -> Result<()> {
    let mut bytes = Vec::with_capacity(4 * 16384);
    for chunk in values.chunks(16384) {
        bytes.clear();
        chunk.iter().for_each(|value| bytes.extend_from_slice(&value.to_le_bytes()));
        out.write_all(&bytes)?;
    }
    Ok(())
}

/// Writes a list of points as its length and the points' coordinates.
fn write_points(out: &mut impl Write, points: &[Vec3]) -> Result<()> {
    out.write_all(&(points.len() as u32).to_le_bytes())?;
    let values: Vec<f32> = points.iter().flat_map(|p| p.to_array()).collect();
    write_floats(out, &values)
}

/// A file being read, which knows how many bytes are left so that sizes
/// claimed by the file can be checked before any memory is allocated.
struct Reader {
    input: BufReader<File>,
    remaining: u64,
}

impl Reader {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0u8; N];
        self.input.read_exact(&mut bytes)?;
        self.remaining = self.remaining.saturating_sub(N as u64);
        Ok(bytes)
    }

    fn u32(&mut self) -> Result<u32> {
        self.bytes().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64> {
        self.bytes().map(u64::from_le_bytes)
    }

    fn f32(&mut self) -> Result<f32> {
        self.bytes().map(f32::from_le_bytes)
    }

    /// Reads a list length and checks that a list of that many items of
    /// `item_bytes` each can still fit in the file.
    fn count(&mut self, item_bytes: u64) -> Result<usize> {
        let count = u64::from(self.u32()?);
        if count * item_bytes > self.remaining {
            return Err(invalid("a list is longer than the file"));
        }
        Ok(count as usize)
    }

    /// Reads a list written by [`write_points`].
    fn points(&mut self) -> Result<Vec<Vec3>> {
        let count = self.count(12)?;
        let values = self.floats(count * 3)?;
        Ok(values.as_chunks::<3>().0.iter().map(|&[x, y, z]| Vec3::new(x, y, z)).collect())
    }

    /// Reads `count` floats. The caller has checked that they fit.
    fn floats(&mut self, count: usize) -> Result<Vec<f32>> {
        let mut values = Vec::with_capacity(count);
        let mut bytes = vec![0u8; 4 * 16384];
        while values.len() < count {
            let take = (count - values.len()).min(16384);
            let chunk = &mut bytes[..take * 4];
            self.input.read_exact(chunk)?;
            values.extend(chunk.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
        }
        self.remaining = self.remaining.saturating_sub(4 * count as u64);
        Ok(values)
    }
}

impl Terrain {
    /// Writes the terrain to a binary cache file, replacing any file
    /// already there. Read it back with [`Terrain::load`].
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut out = BufWriter::new(File::create(path)?);
        out.write_all(MAGIC)?;
        out.write_all(&VERSION.to_le_bytes())?;

        let desc = &self.desc;
        let landform: u32 = match desc.landform {
            Landform::Coastal => 0,
            Landform::Volcanic => 1,
        };
        out.write_all(&landform.to_le_bytes())?;
        out.write_all(&desc.seed.to_le_bytes())?;
        out.write_all(&desc.resolution.to_le_bytes())?;
        write_floats(&mut out, &[desc.world_size, desc.max_height, desc.sea_level])?;
        write_floats(&mut out, &[desc.ocean_depth])?;
        out.write_all(&desc.fluvial_iterations.to_le_bytes())?;
        out.write_all(&desc.erosion_droplets.to_le_bytes())?;
        out.write_all(&desc.thermal_iterations.to_le_bytes())?;
        write_floats(&mut out, &[desc.talus_angle, desc.river_source_width])?;
        write_floats(&mut out, &[desc.river_mouth_width])?;
        out.write_all(&desc.tributaries.to_le_bytes())?;
        out.write_all(&desc.rivers.to_le_bytes())?;
        write_floats(&mut out, &[desc.lake_area, desc.glaciation, desc.glacier_line])?;

        out.write_all(&(self.rivers.len() as u32).to_le_bytes())?;
        for river in &self.rivers {
            out.write_all(&(river.points.len() as u32).to_le_bytes())?;
            for point in &river.points {
                let p = point.position;
                write_floats(&mut out, &[p.x, p.y, p.z, point.width, point.depth, point.speed])?;
            }
        }
        out.write_all(&(self.lakes.len() as u32).to_le_bytes())?;
        for lake in &self.lakes {
            let fields = [lake.surface, lake.area, lake.center.x, lake.center.y, lake.max_depth];
            write_floats(&mut out, &fields)?;
        }
        out.write_all(&(self.waterfalls.len() as u32).to_le_bytes())?;
        for fall in &self.waterfalls {
            write_points(&mut out, &fall.points)?;
            write_floats(&mut out, &[fall.width, fall.speed, f32::from(u8::from(fall.into_sea))])?;
        }
        out.write_all(&(self.vents.len() as u32).to_le_bytes())?;
        for vent in &self.vents {
            write_floats(&mut out, &[vent.position.x, vent.position.y, vent.position.z, vent.radius])?;
        }
        out.write_all(&(self.lava_flows.len() as u32).to_le_bytes())?;
        for lava in &self.lava_flows {
            write_points(&mut out, &lava.points)?;
            write_floats(&mut out, &[lava.width])?;
        }

        write_floats(&mut out, &self.heights)?;
        write_floats(&mut out, &self.water_surface)?;
        write_floats(&mut out, self.water_flow.as_flattened())?;
        write_floats(&mut out, &self.wetness)?;
        write_floats(&mut out, &self.sediment)?;
        write_floats(&mut out, &self.flow_accumulation)?;
        write_floats(&mut out, &self.shore_distance)?;
        out.flush()
    }

    /// Reads a terrain written by [`Terrain::save`].
    ///
    /// Fails with [`ErrorKind::InvalidData`] if the file is not a terrain
    /// file, was written by a different version of this crate, or its size
    /// does not match what its header promises. Nothing large is allocated
    /// before those checks pass.
    pub fn load(path: &Path) -> Result<Terrain> {
        let file = File::open(path)?;
        let remaining = file.metadata()?.len();
        let mut reader = Reader { input: BufReader::new(file), remaining };
        if &reader.bytes::<8>()? != MAGIC {
            return Err(invalid("not a terrain file"));
        }
        if reader.u32()? != VERSION {
            return Err(invalid("written by a different version"));
        }
        let landform = match reader.u32()? {
            0 => Landform::Coastal,
            1 => Landform::Volcanic,
            _ => return Err(invalid("unknown landform")),
        };
        let desc = TerrainDesc {
            landform,
            seed: reader.u64()?,
            resolution: reader.u32()?,
            world_size: reader.f32()?,
            max_height: reader.f32()?,
            sea_level: reader.f32()?,
            ocean_depth: reader.f32()?,
            fluvial_iterations: reader.u32()?,
            erosion_droplets: reader.u32()?,
            thermal_iterations: reader.u32()?,
            talus_angle: reader.f32()?,
            river_source_width: reader.f32()?,
            river_mouth_width: reader.f32()?,
            tributaries: reader.u32()?,
            rivers: reader.u32()?,
            lake_area: reader.f32()?,
            glaciation: reader.f32()?,
            glacier_line: reader.f32()?,
        };
        if desc != desc.sanitized() {
            return Err(invalid("description is out of range"));
        }

        let mut rivers = Vec::new();
        for _ in 0..reader.count(4)? {
            let count = reader.count(24)?;
            let values = reader.floats(count * 6)?;
            let points = values
                .as_chunks::<6>()
                .0
                .iter()
                .map(|&[x, y, z, width, depth, speed]| RiverPoint {
                    position: Vec3::new(x, y, z),
                    width,
                    depth,
                    speed,
                })
                .collect();
            rivers.push(River { points });
        }
        let mut lakes = Vec::new();
        for _ in 0..reader.count(20)? {
            let v = reader.floats(5)?;
            lakes.push(Lake {
                surface: v[0],
                area: v[1],
                center: Vec2::new(v[2], v[3]),
                max_depth: v[4],
            });
        }

        let mut waterfalls = Vec::new();
        for _ in 0..reader.count(16)? {
            let points = reader.points()?;
            let v = reader.floats(3)?;
            waterfalls.push(Waterfall { points, width: v[0], speed: v[1], into_sea: v[2] != 0.0 });
        }
        let mut vents = Vec::new();
        for _ in 0..reader.count(16)? {
            let v = reader.floats(4)?;
            vents.push(Vent { position: Vec3::new(v[0], v[1], v[2]), radius: v[3] });
        }
        let mut lava_flows = Vec::new();
        for _ in 0..reader.count(8)? {
            let points = reader.points()?;
            let width = reader.f32()?;
            lava_flows.push(LavaFlow { points, width });
        }

        let samples = u64::from(desc.resolution).pow(2);
        if reader.remaining != samples * FLOATS_PER_SAMPLE * 4 {
            return Err(invalid("size does not match its resolution"));
        }
        let samples = samples as usize;
        let heights = reader.floats(samples)?;
        let water_surface = reader.floats(samples)?;
        let flow = reader.floats(samples * 2)?;
        Ok(Terrain {
            desc,
            heights,
            water_surface,
            water_flow: flow.as_chunks::<2>().0.to_vec(),
            wetness: reader.floats(samples)?,
            sediment: reader.floats(samples)?,
            flow_accumulation: reader.floats(samples)?,
            shore_distance: reader.floats(samples)?,
            rivers,
            lakes,
            waterfalls,
            vents,
            lava_flows,
        })
    }
}
