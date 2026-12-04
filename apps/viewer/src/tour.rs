//! A guided flight around a scene: the camera glides through a list of
//! viewpoints, in a loop, while the day goes by.

use tarn::prelude::*;

/// One viewpoint of a [`Tour`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stop {
    /// Where the camera is.
    pub(crate) position: Vec3,
    /// What it looks at.
    pub(crate) target: Vec3,
    /// Time of day when the camera is here, in hours. The clock only runs
    /// forward: a stop at an earlier hour than the one before is on the next
    /// day.
    pub(crate) hour: f32,
    /// Seconds the flight from here to the next stop takes.
    pub(crate) seconds: f32,
}

/// How often the path's clearance above the ground is recorded, in seconds.
const LIFT_STEP: f32 = 0.1;

/// A looping flight through a list of [`Stop`]s.
pub(crate) struct Tour {
    stops: Vec<Stop>,
    /// How far the smooth path through the stops is raised to clear the
    /// ground, every [`LIFT_STEP`] seconds around the loop.
    lift: Vec<f32>,
}

/// The point a fraction `t` of the way from `b` to `c` on the smooth curve
/// through `a`, `b`, `c` and `d` (a Catmull-Rom spline).
fn spline(a: Vec3, b: Vec3, c: Vec3, d: Vec3, t: f32) -> Vec3 {
    0.5 * (2.0 * b
        + (c - a) * t
        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
        + (3.0 * b - a - 3.0 * c + d) * t * t * t)
}

/// The values of a loop of samples from `window` before `index` to `window`
/// after it.
fn around(values: &[f32], index: usize, window: usize) -> impl Iterator<Item = f32> + '_ {
    let count = values.len();
    (0..=2 * window).map(move |offset| values[(index + offset + count * window - window) % count])
}

impl Tour {
    /// A tour through `stops` that stays at least `clearance` meters above
    /// `ground`, a function from a position's x and z to the height of
    /// whatever is there (land or water).
    ///
    /// Panics if `stops` is empty.
    pub(crate) fn new(stops: Vec<Stop>, ground: impl Fn(f32, f32) -> f32, clearance: f32) -> Self {
        assert!(!stops.is_empty(), "a tour needs somewhere to go");
        let mut tour = Self { stops, lift: Vec::new() };
        let samples = (tour.duration() / LIFT_STEP).ceil().max(1.0) as usize;
        // How much the path would have to rise at each moment...
        let needed: Vec<f32> = (0..samples)
            .map(|index| {
                let (position, _, _) = tour.path(index as f32 * LIFT_STEP);
                (ground(position.x, position.z) + clearance - position.y).max(0.0)
            })
            .collect();
        // ...spread over the seconds before and after, so the camera starts
        // to climb ahead of a hill and comes down gently behind it.
        let window = (3.0 / LIFT_STEP) as usize;
        let raised: Vec<f32> =
            (0..samples).map(|index| around(&needed, index, window).fold(0.0, f32::max)).collect();
        tour.lift = (0..samples)
            .map(|index| around(&raised, index, window).sum::<f32>() / (2 * window + 1) as f32)
            .collect();
        tour
    }

    /// Seconds one loop takes.
    pub(crate) fn duration(&self) -> f32 {
        self.stops.iter().map(|stop| stop.seconds.max(0.01)).sum()
    }

    /// Position, target and hour of the day on the smooth path through the
    /// stops at `time`, before the path is raised to clear the ground.
    fn path(&self, time: f32) -> (Vec3, Vec3, f32) {
        let count = self.stops.len();
        let mut time = time.rem_euclid(self.duration());
        let mut leg = 0;
        while leg + 1 < count && time >= self.stops[leg].seconds.max(0.01) {
            time -= self.stops[leg].seconds.max(0.01);
            leg += 1;
        }
        let t = time / self.stops[leg].seconds.max(0.01);
        let stop = |offset: usize| &self.stops[(leg + count + offset - 1) % count];
        let [a, b, c, d] = [stop(0), stop(1), stop(2), stop(3)];
        (
            spline(a.position, b.position, c.position, d.position, t),
            spline(a.target, b.target, c.target, d.target, t),
            // Ease the clock between stops so that the light never jerks.
            (b.hour + (c.hour - b.hour).rem_euclid(24.0) * (t * t * (3.0 - 2.0 * t)))
                .rem_euclid(24.0),
        )
    }

    /// The camera at `time` seconds into the tour, and the hour of the day.
    pub(crate) fn sample(&self, time: f32) -> (Camera, f32) {
        let (mut position, target, hour) = self.path(time);
        if !self.lift.is_empty() {
            let at = time.rem_euclid(self.duration()) / LIFT_STEP;
            let index = at as usize % self.lift.len();
            let next = (index + 1) % self.lift.len();
            position.y += self.lift[index] + (self.lift[next] - self.lift[index]) * at.fract();
        }
        (Camera::looking_at(position, target), hour)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Vec<Stop> {
        [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]
            .iter()
            .enumerate()
            .map(|(index, &(x, z))| Stop {
                position: vec3(x, 10.0, z),
                target: vec3(50.0, 0.0, 50.0),
                hour: 6.0 + 5.0 * index as f32,
                seconds: 2.0 + index as f32,
            })
            .collect()
    }

    #[test]
    fn the_tour_visits_every_stop_and_loops() {
        let tour = Tour::new(square(), |_, _| 0.0, 2.0);
        assert_eq!(tour.duration(), 2.0 + 3.0 + 4.0 + 5.0);
        let mut time = 0.0;
        for stop in &square() {
            let (camera, hour) = tour.sample(time);
            assert!(camera.position.distance(stop.position) < 1e-3, "at {time}");
            assert!((hour - stop.hour).abs() < 1e-3);
            time += stop.seconds;
        }
        let (start, _) = tour.sample(0.0);
        let (again, _) = tour.sample(tour.duration());
        assert!(start.position.distance(again.position) < 1e-3);
        // Between stops the camera is between them, and keeps moving.
        let (between, _) = tour.sample(1.0);
        assert!(between.position.x > 20.0 && between.position.x < 80.0);
        // From the last stop (21:00) back to the first (06:00) the clock
        // runs on through the night rather than back through the day.
        let (_, night) = tour.sample(tour.duration() - 2.5);
        assert!(!(6.0..21.0).contains(&night), "{night}");
    }

    #[test]
    fn the_camera_clears_hills_smoothly() {
        // A ridge 60 m high across the first leg.
        let ridge = |x: f32, _z: f32| if (40.0..60.0).contains(&x) { 60.0 } else { 0.0 };
        let tour = Tour::new(square(), ridge, 5.0);
        let mut previous = tour.sample(0.0).0.position;
        let mut highest = 0.0f32;
        for step in 1..=(tour.duration() * 20.0) as usize {
            let position = tour.sample(step as f32 / 20.0).0.position;
            // (The ground is sampled every tenth of a second, so a cliff edge
            // can cost a little of the clearance.)
            assert!(position.y >= ridge(position.x, position.z) + 4.0, "at {position}");
            assert!((position.y - previous.y).abs() < 3.0, "no jumps: {previous} to {position}");
            highest = highest.max(position.y);
            previous = position;
        }
        assert!(highest > 64.0 && highest < 80.0, "{highest}");
    }
}
