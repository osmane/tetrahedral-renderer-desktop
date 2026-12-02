//! City scenes (T6.1; docs/mimari/olcek.md "2."): boxes and icospheres on a grid of 10 x 10 parcels, one object per
//! parcel, for the measurement of scale (rust/tetra/tests/scale.rs, tools/olcek.js). Three layouts: apart (the objects
//! stand on the plane z = 0 and touch nothing), grounded (they stand on a floor slab: exact contacts) and sunk (they
//! sink into the floor: crossings); the last two also with the floor cut into a tile per parcel (K51,
//! docs/mimari/parca-guncelleme.md "6.1"): the tiles touch their neighbours along whole sides and each object stands
//! on, or in, its own tile. Sizes and places come from the seed (xorshift), with basic IEEE operations only, so the
//! native and the Wasm builds give bit-identical positions. The apart city on a floor (K55 of this repository;
//! docs/mimari/sehir-zemini.md) has the objects of the apart city over a floor slab that none of them touches.

use crate::rng::Rng;
use crate::surface::ObjectInput;

use super::objects::icosphere;
use super::{ObjectKind, object_scene};

/// The side of a parcel (world units).
pub const PARCEL: f64 = 10.0;

/// The thickness of the floor slab; its top is the plane z = 0.
pub const FLOOR: f64 = 1.0;

/// An object keeps this far from its parcel's border, so two objects are at least twice as far apart.
pub const MARGIN: f64 = 0.5;

/// How far the top of the floor of `CityLayout::ApartFloor` lies below the plane z = 0 the objects stand on (K55): no
/// object touches it, and on the grid the gap is some hundred lattice steps wide in the cities of the first phases (a
/// step is the scene's extent / 2^23: 1.8e-5 at 200 boxes, 4.8e-5 at 1,600).
pub const FLOOR_GAP: f64 = 0.01;

/// How the objects stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CityLayout {
    /// On the plane z = 0, without a floor: no object touches another.
    Apart = 0,
    /// On the top of a floor slab (object 0): each touches it exactly, a box with its bottom face, an icosphere with
    /// its lowest vertex.
    Grounded = 1,
    /// Sunk into the floor slab (object 0) by a quarter to three quarters of its thickness: each crosses its top face.
    Sunk = 2,
    /// As `Grounded` and `Sunk` with the same objects, the floor cut into one tile per parcel (the tiles before the
    /// other objects, in parcel order): the large object many objects touch comes divided (K51).
    GroundedTiles = 3,
    SunkTiles = 4,
    /// The objects of `Apart` (the same numbers) over a floor slab (object 0) whose top lies `FLOOR_GAP` below them:
    /// none touches it (K55). The slab is one object with the triangles of a box, as the grounded city's floor: cut by
    /// the parcels it made the steps of many boxes slower, and its top was still one facet (docs/mimari/sehir-zemini.md
    /// "3.").
    ApartFloor = 5,
}

impl CityLayout {
    /// The layouts of the first measurements (T6.1), without tiles.
    pub const ALL: [CityLayout; 3] = [Self::Apart, Self::Grounded, Self::Sunk];

    /// The layouts whose floor is cut into tiles.
    pub const TILED: [CityLayout; 2] = [Self::GroundedTiles, Self::SunkTiles];

    /// Every layout, in the order of their codes.
    pub const EVERY: [CityLayout; 6] = [Self::Apart, Self::Grounded, Self::Sunk, Self::GroundedTiles, Self::SunkTiles, Self::ApartFloor];

    pub fn from_code(code: u32) -> Option<Self> {
        Self::EVERY.iter().copied().find(|l| *l as u32 == code)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Apart => "apart",
            Self::Grounded => "grounded",
            Self::Sunk => "sunk",
            Self::GroundedTiles => "grounded-tiles",
            Self::SunkTiles => "sunk-tiles",
            Self::ApartFloor => "apart-floor",
        }
    }

    /// The layout with the floor in one piece: the objects of a tiled city are its objects.
    pub fn whole(self) -> Self {
        match self {
            Self::GroundedTiles => Self::Grounded,
            Self::SunkTiles => Self::Sunk,
            other => other,
        }
    }

    /// Whether the floor is cut into tiles.
    pub fn tiled(self) -> bool {
        self != self.whole()
    }

    /// The layout whose objects on parcels this one has: a tiled city has those of its city with the floor in one
    /// piece, the apart city on a floor those of the apart city (K55).
    pub fn objects_like(self) -> Self {
        match self {
            Self::ApartFloor => Self::Apart,
            other => other.whole(),
        }
    }
}

/// A city: its layout, the number of objects on parcels (the floor not counted), the share of icospheres among them in
/// thousandths, the icospheres' subdivisions (2 gives 320 triangles) and the seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct City {
    pub layout: CityLayout,
    pub objects: u32,
    pub spheres: u32,
    pub subdivisions: u32,
    pub seed: u64,
}

impl City {
    /// A city of boxes only.
    pub fn boxes(layout: CityLayout, objects: u32, seed: u64) -> Self {
        Self { layout, objects, spheres: 0, subdivisions: 2, seed }
    }

    /// The parcels per row: the parcels fill a square row by row.
    pub fn columns(&self) -> u32 {
        (1..).find(|c| c * c >= self.objects).unwrap_or(1)
    }

    /// The parcels of the grid: the rows are full, so there may be more of them than objects.
    pub fn parcels(&self) -> u32 {
        let c = self.columns();
        c * self.objects.div_ceil(c).max(1)
    }

    /// The objects of the floor, which come first: none, the slab, or a tile per parcel of the grid.
    pub fn floor_objects(&self) -> u32 {
        match self.layout {
            CityLayout::Apart => 0,
            CityLayout::Grounded | CityLayout::Sunk | CityLayout::ApartFloor => 1,
            CityLayout::GroundedTiles | CityLayout::SunkTiles => self.parcels(),
        }
    }

    /// The id of the object on parcel p (the objects of the floor come before it).
    pub fn object_on(&self, parcel: u32) -> u32 {
        parcel + self.floor_objects()
    }

    /// The id of the floor object under parcel p: the slab, or the parcel's tile; none in a city without a floor.
    pub fn floor_under(&self, parcel: u32) -> Option<u32> {
        match self.floor_objects() {
            0 => None,
            1 => Some(0),
            _ => Some(parcel),
        }
    }

    /// The parcel in the middle of the grid (the row and the column in the middle, or the last parcel).
    pub fn middle(&self) -> u32 {
        let c = self.columns();
        let rows = self.objects.div_ceil(c).max(1);
        ((rows / 2) * c + c / 2).min(self.objects.saturating_sub(1))
    }
}

/// The objects of a city: the floor first (the slab `floor` of a grounded, sunk or apart city on a floor, or the tiles
/// `tile-<parcel>` in parcel order), then one object per parcel in parcel order, named `box-<parcel>` and
/// `ball-<parcel>`. A box has half sizes 1.5 to 4 across and a height of 3 to 25; an icosphere a radius of 1.5 to 4.
/// Each stays MARGIN inside its parcel. Subdivisions are clamped to 0..=4. A tiled city has the objects of the city
/// with the floor in one piece, the apart city on a floor those of the apart city (`CityLayout::objects_like`).
pub fn city_scene(city: &City) -> Vec<ObjectInput> {
    let layout = city.layout.objects_like();
    let mut rng = Rng::new(city.seed ^ 0xc1_77_5c_e0 ^ (layout as u64) << 40);
    let columns = city.columns();
    let rows = city.objects.div_ceil(columns).max(1);
    let mut objects = Vec::with_capacity((city.objects + city.floor_objects()) as usize);
    let (x, y) = (columns as f64 * PARCEL, rows as f64 * PARCEL);
    match city.layout {
        CityLayout::GroundedTiles | CityLayout::SunkTiles => {
            // A tile has the sides of its parcel: the corners of its neighbours are the same numbers.
            for p in 0..columns * rows {
                let (x, y) = ((p % columns) as f64 * PARCEL, (p / columns) as f64 * PARCEL);
                objects.push(cuboid(&format!("tile-{p}"), [x, y, -FLOOR], [x + PARCEL, y + PARCEL, 0.0]));
            }
        }
        CityLayout::Grounded | CityLayout::Sunk => objects.push(cuboid("floor", [0.0, 0.0, -FLOOR], [x, y, 0.0])),
        CityLayout::ApartFloor => objects.push(cuboid("floor", [0.0, 0.0, -FLOOR_GAP - FLOOR], [x, y, -FLOOR_GAP])),
        CityLayout::Apart => {}
    }
    let (unit, triangles) = icosphere(city.subdivisions.min(4));
    for p in 0..city.objects {
        let origin = [(p % columns) as f64 * PARCEL, (p / columns) as f64 * PARCEL];
        let sphere = rng.below(1000) < city.spheres as u64;
        let half = if sphere {
            let r = between(&mut rng, 1.5, 4.0);
            [r, r]
        } else {
            [between(&mut rng, 1.5, 4.0), between(&mut rng, 1.5, 4.0)]
        };
        // The centre across: the parcel's middle moved by at most the room left inside the margin.
        let centre = [0, 1].map(|k| {
            let room = PARCEL / 2.0 - MARGIN - half[k];
            origin[k] + PARCEL / 2.0 + between(&mut rng, -room, room)
        });
        let base = match layout {
            CityLayout::Sunk => -between(&mut rng, 0.25, 0.75) * FLOOR,
            _ => 0.0,
        };
        if sphere {
            let r = half[0];
            // The unit icosphere's lowest vertex is (0, 0, -1) exactly: r * -1 + r is 0, so it lies on z = base.
            let positions = unit.iter().map(|u| [centre[0] + r * u[0], centre[1] + r * u[1], (r * u[2] + r) + base]).collect();
            objects.push(ObjectInput { name: format!("ball-{p}"), positions, triangles: triangles.clone() });
        } else {
            let height = between(&mut rng, 3.0, 25.0);
            let lo = [centre[0] - half[0], centre[1] - half[1], base];
            let hi = [centre[0] + half[0], centre[1] + half[1], base + height];
            objects.push(cuboid(&format!("box-{p}"), lo, hi));
        }
    }
    objects
}

/// Uniform in [lo, hi).
fn between(rng: &mut Rng, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * rng.unit_f64()
}

/// The axis-aligned box from `lo` to `hi`, with the triangles of `ObjectKind::Box` (outward).
fn cuboid(name: &str, lo: [f64; 3], hi: [f64; 3]) -> ObjectInput {
    let mut o = object_scene(ObjectKind::Box, 0, 0).remove(0);
    // The unit box's corner k has the signs of bits (x, y, z) of k.
    o.positions = (0..8).map(|k| [0, 1, 2].map(|i| if k >> i & 1 == 1 { hi[i] } else { lo[i] })).collect();
    o.name = name.into();
    o
}


#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(o: &ObjectInput) -> ([f64; 3], [f64; 3]) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in &o.positions {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        (lo, hi)
    }

    #[test]
    fn cities_are_reproducible_and_keep_their_objects_in_their_parcels() {
        for layout in CityLayout::ALL {
            let city = City { layout, objects: 30, spheres: 300, subdivisions: 2, seed: 4 };
            let objects = city_scene(&city);
            assert_eq!(objects, city_scene(&city), "{layout:?}");
            let floor = layout != CityLayout::Apart;
            assert_eq!(objects.len(), 30 + floor as usize);
            let columns = city.columns();
            assert_eq!(columns, 6);
            let mut balls = 0;
            for p in 0..30 {
                let o = &objects[city.object_on(p) as usize];
                o.validate().unwrap();
                balls += o.name.starts_with("ball") as u32;
                let (lo, hi) = bounds(o);
                let origin = [(p % columns) as f64 * PARCEL, (p / columns) as f64 * PARCEL];
                for k in 0..2 {
                    assert!(lo[k] >= origin[k] + MARGIN && hi[k] <= origin[k] + PARCEL - MARGIN, "{layout:?} {}", o.name);
                }
                match layout {
                    // Exactly on the plane of the floor's top: a contact, not a crossing.
                    CityLayout::Sunk => assert!(lo[2] > -FLOOR && lo[2] < 0.0 && hi[2] > 0.0, "{}", o.name),
                    _ => assert_eq!(lo[2], 0.0, "{}", o.name),
                }
            }
            assert!((5..=15).contains(&balls), "{layout:?}: {balls} icospheres of 30");
            if floor {
                assert_eq!(bounds(&objects[0]), ([0.0, 0.0, -FLOOR], [60.0, 50.0, 0.0]));
            }
        }
        let boxes = city_scene(&City::boxes(CityLayout::Apart, 50, 4));
        assert!(boxes.iter().all(|o| o.name.starts_with("box") && o.triangles.len() == 12));
        assert_eq!(City::boxes(CityLayout::Apart, 50, 4).middle(), 3 * 8 + 4);
        assert_eq!(City::boxes(CityLayout::Grounded, 1, 4).middle(), 0);
        let one = City { layout: CityLayout::Apart, objects: 2, spheres: 1000, subdivisions: 0, seed: 1 };
        assert!(city_scene(&one).iter().all(|o| o.triangles.len() == 20));
    }

    #[test]
    fn a_tiled_city_has_the_objects_of_the_city_with_one_floor() {
        for (tiled, whole) in CityLayout::TILED.into_iter().zip([CityLayout::Grounded, CityLayout::Sunk]) {
            assert_eq!((tiled.whole(), tiled.tiled(), whole.tiled(), CityLayout::from_code(tiled as u32)), (whole, true, false, Some(tiled)));
            let city = City { layout: tiled, objects: 30, spheres: 300, subdivisions: 1, seed: 4 };
            let (objects, with_floor) = (city_scene(&city), city_scene(&City { layout: whole, ..city }));
            // 6 columns and 5 rows of tiles, then the objects of the city on one slab.
            assert_eq!((city.parcels(), city.floor_objects(), objects.len()), (30, 30, 60));
            assert_eq!(&objects[30..], &with_floor[1..], "{tiled:?}");
            for p in 0..30 {
                let (tile, origin) = (&objects[city.floor_under(p).unwrap() as usize], [(p % 6) as f64 * PARCEL, (p / 6) as f64 * PARCEL]);
                assert_eq!(tile.name, format!("tile-{p}"));
                assert_eq!(bounds(tile), ([origin[0], origin[1], -FLOOR], [origin[0] + PARCEL, origin[1] + PARCEL, 0.0]));
                assert!(objects[city.object_on(p) as usize].name.ends_with(&format!("-{p}")));
            }
        }
        let city = City::boxes(CityLayout::GroundedTiles, 7, 1);
        assert_eq!((city.columns(), city.parcels(), city.object_on(city.middle())), (3, 9, 9 + 4));
        assert_eq!(City::boxes(CityLayout::Sunk, 7, 1).floor_under(3), Some(0));
        assert_eq!(City::boxes(CityLayout::Apart, 7, 1).floor_under(3), None);
    }

    #[test]
    fn an_apart_city_on_a_floor_has_the_apart_city_s_objects_over_one_slab() {
        // K55: the objects of the apart city, bit for bit, after one slab FLOOR_GAP below them.
        let l = CityLayout::ApartFloor;
        assert_eq!((l.whole(), l.tiled(), l.objects_like(), l.name(), CityLayout::from_code(5)), (l, false, CityLayout::Apart, "apart-floor", Some(l)));
        assert!(CityLayout::EVERY.iter().enumerate().all(|(k, l)| *l as usize == k && CityLayout::from_code(k as u32) == Some(*l)));
        let city = City { layout: l, objects: 30, spheres: 300, subdivisions: 1, seed: 4 };
        let objects = city_scene(&city);
        assert_eq!(&objects[1..], &city_scene(&City { layout: CityLayout::Apart, ..city })[..]);
        assert_eq!((city.floor_objects(), city.object_on(0), city.floor_under(7)), (1, 1, Some(0)));
        let floor = &objects[0];
        assert_eq!(floor.name, "floor");
        assert_eq!(bounds(floor), ([0.0, 0.0, -FLOOR_GAP - FLOOR], [60.0, 50.0, -FLOOR_GAP]));
        // The triangles of a box: closed and outward, nothing welded or dropped, six facets.
        assert_eq!((floor.positions.len(), floor.triangles.len()), (8, 12));
        let (map, prepared) = crate::surface::prepare_scene(&objects).unwrap();
        let r = &prepared[0].report;
        assert_eq!((r.rejected.is_none(), r.open, r.flipped, r.facets, r.welded_vertices, r.dropped_repeated + r.dropped_collinear), (true, 0, false, 6, 8, 0), "{r:?}");
        // On the grid the floor's top lies more than 2^7 lattice steps below the objects, here and at 1,600 boxes.
        for city in [city, City::boxes(l, 1600, 1)] {
            let objects = city_scene(&city);
            let map = if city.objects == 30 { map } else { crate::surface::prepare_scene(&objects).unwrap().0 };
            let z = |p: [f64; 3]| map.to_grid(p).unwrap()[2];
            let top = objects[0].positions.iter().map(|&p| z(p)).max().unwrap();
            let lowest = objects[1..].iter().flat_map(|o| o.positions.iter()).map(|&p| z(p)).min().unwrap();
            assert!(lowest - top > 128 * crate::grid::Q, "{city:?}: {} steps", (lowest - top) / crate::grid::Q);
        }
    }
}
