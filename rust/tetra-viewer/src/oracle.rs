//! The GPU oracle of a camera view (kaynak:docs/mimari/gorunen-yuzeyler.md "8. Doğrulama", the image oracle): from the
//! eye of the view two images of facet ids are drawn off the screen. One holds the triangles of the objects'
//! representations with the depth buffer, so a pixel shows the facet a ray through it hits first (K26: the first hit
//! is what is seen, from inside too); the other holds the visible cells the core computed, without a depth test. The
//! two must agree but on the boundaries between ids, where the rasteriser decides.
//!
//! The oracle is independent of the mesh and not exact. This module is its side without a window: the triangles with
//! their ids, and the comparison of the two images. The images are drawn by `gpu.rs`.

use std::collections::BTreeMap;

use tetra::grid::to_display;
use tetra::inspect::camera_header;

use crate::draw::{ColorVertex, ViewCamera, cells_view_camera, seen_cells, view_camera};
use crate::sectors::Sectors;
use crate::session::Session;

/// The pixels across an image of the oracle, as in the source project's viewer.
pub const WIDTH: u32 = 480;
/// The near and far planes of the oracle's camera in display units (the cube's edge is 1). The near plane is that of
/// the window's camera while it looks through the tet mesh camera; the depth of the images is turned round
/// (`orbit::view_proj_reversed`), so the depth buffer orders the surfaces well behind a plane this near.
pub const NEAR: f32 = crate::orbit::EYE_NEAR;
pub const FAR: f32 = 4.0;

/// The id of a facet of an object as the bytes of a pixel: (object << 16 | facet) + 1, low byte first; 0 is the
/// background. An object past 65,535 or a facet past 65,535 of its object would share an id with another: a
/// difference could then be missed, never invented.
pub fn id_bytes(object: u32, facet: u32) -> [u8; 4] {
    ((object << 16) | (facet & 0xffff)).wrapping_add(1).to_le_bytes()
}

/// What the two images are drawn from: triangles whose colour is their facet's id, and the camera of the view.
pub struct OracleDraw {
    /// The triangles of the representations at their poses; a facet several objects share once, from its first owner.
    pub surfaces: Vec<ColorVertex>,
    /// The visible cells of the view as fans; a cell of a shared facet has the id of the owner that draws the facet.
    pub cells: Vec<ColorVertex>,
    pub camera: ViewCamera,
}

/// The oracle's draw data of the session's last view; none without a view. A scene of cells draws its view through
/// the membranes (`cells_oracle_draw`).
pub fn oracle_draw(session: &Session) -> Option<OracleDraw> {
    if let Some(cells) = session.sectors() {
        return cells_oracle_draw(session, cells);
    }
    let packet = session.camera_packet()?;
    let camera = view_camera(&session.viewed()?.spec, &packet);
    let world = session.world();
    let arrangement = world.arrangement();
    // The (object, facet) that draws each owner's copy of a shared facet: its first owner's.
    let mut drawer: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    for shared in &arrangement.shared_facets {
        let first = (shared.owners[0].0, shared.owners[0].1);
        for &(object, facet, _) in &shared.owners {
            drawer.insert((object, facet), first);
        }
    }
    let mut surfaces = Vec::new();
    for object in 0..arrangement.representations.len() as u32 {
        let s = world.representation(object);
        for (t, triangle) in s.triangles.iter().enumerate() {
            let facet = s.facet_of[t];
            if drawer.get(&(object, facet)).is_some_and(|first| first.0 != object) {
                continue;
            }
            let color = id_bytes(object, facet);
            surfaces.extend(triangle.iter().map(|&v| ColorVertex { position: to_display(&s.vertices[v as usize]), color }));
        }
    }
    let h = &packet[..];
    let corner = |i: usize| -> [f32; 3] {
        let at = h[camera_header::CELL_CORNER_LIST] as usize + 3 * i;
        [0, 1, 2].map(|k| f32::from_bits(h[at + k]))
    };
    let (mut cells, mut first) = (Vec::new(), 0);
    for c in 0..h[camera_header::CELLS] as usize {
        let at = h[camera_header::CELL_LIST] as usize + 4 * c;
        let (object, facet, corners) = (h[at], h[at + 1], h[at + 2] as usize);
        let (object, facet) = drawer.get(&(object, facet)).copied().unwrap_or((object, facet));
        let color = id_bytes(object, facet);
        for k in 1..corners.saturating_sub(1) {
            cells.extend([0, k, k + 1].map(|i| ColorVertex { position: corner(first + i), color }));
        }
        first += corners;
    }
    Some(OracleDraw { surfaces, cells, camera })
}

/// The oracle's draw data of the last view of a scene of cells (T1.7c): every object's representation once, from the
/// world of its home and by its global id (it is the single world's), a shared facet by its first owner (the same in
/// every cell, docs/mimari/sahne-hucreleri.md "6.3"); the visible cells as the view's draw data names them
/// (`draw::seen_cells`).
fn cells_oracle_draw(session: &Session, cells: &Sectors) -> Option<OracleDraw> {
    let camera = cells_view_camera(session.cells_viewed()?);
    let ledger = cells.ledger();
    let mut drawer: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    for (c, world) in cells.worlds().iter().enumerate() {
        let ids = ledger.ids(c as u32);
        for shared in &world.arrangement().shared_facets {
            let first = (ids[shared.owners[0].0 as usize], shared.owners[0].1);
            for &(object, facet, _) in &shared.owners {
                drawer.insert((ids[object as usize], facet), first);
            }
        }
    }
    let mut surfaces = Vec::new();
    for object in 0..ledger.objects().len() as u32 {
        let Some(home) = ledger.home(object) else { continue };
        let Some(local) = ledger.local(object, home) else { continue };
        let s = cells.worlds()[home as usize].representation(local);
        for (t, triangle) in s.triangles.iter().enumerate() {
            let facet = s.facet_of[t];
            if drawer.get(&(object, facet)).is_some_and(|first| first.0 != object) {
                continue;
            }
            let color = id_bytes(object, facet);
            surfaces.extend(triangle.iter().map(|&v| ColorVertex { position: to_display(&s.vertices[v as usize]), color }));
        }
    }
    let mut seen = Vec::new();
    for c in seen_cells(session, cells) {
        let (object, facet) = drawer.get(&(c.object, c.facet)).copied().unwrap_or((c.object, c.facet));
        let color = id_bytes(object, facet);
        for k in 1..c.corners.len().saturating_sub(1) {
            seen.extend([0, k, k + 1].map(|i| ColorVertex { position: c.corners[i], color }));
        }
    }
    Some(OracleDraw { surfaces, cells: seen, camera })
}

/// The size of the oracle's images for a camera of this aspect.
pub fn size(width: u32, aspect: f32) -> [u32; 2] {
    [width, ((width as f32 / aspect).round() as u32).max(1)]
}

/// What the comparison of the two images found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compared {
    pub width: u32,
    pub height: u32,
    /// Pixels with a facet in the image of the surfaces.
    pub covered: u32,
    /// Pixels whose ids differ in the two images.
    pub differing: u32,
    /// Those of them that are not on a boundary: there should be none.
    pub inner: u32,
}

impl Compared {
    /// The line of the Camera view panel, as the source project's panel writes it.
    pub fn line(&self) -> String {
        tf!(
            "GPU: {} × {} pixels, {} covered; {} differing, {} outside the border",
            "GPU: {} × {} piksel, {} dolu; {} farklı, {} sınır dışında",
            self.width,
            self.height,
            self.covered,
            self.differing,
            self.inner
        )
    }
}

/// Compares the image of the surfaces with the image of the cells (RGBA rows of `width` pixels, an id a pixel). A
/// pixel whose ids differ is on a boundary if one of the pixels around it has another id than it in either image.
pub fn compare(width: u32, height: u32, surfaces: &[u8], cells: &[u8]) -> Compared {
    let id = |pixels: &[u8], i: usize| u32::from_le_bytes([pixels[4 * i], pixels[4 * i + 1], pixels[4 * i + 2], pixels[4 * i + 3]]);
    let (w, h) = (width as i64, height as i64);
    let mut found = Compared { width, height, covered: 0, differing: 0, inner: 0 };
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let (a, b) = (id(surfaces, i), id(cells, i));
            found.covered += (a != 0) as u32;
            if a == b {
                continue;
            }
            found.differing += 1;
            let around = (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy))).filter(|&(u, v)| u >= 0 && v >= 0 && u < w && v < h);
            let boundary = around.map(|(u, v)| (v * w + u) as usize).any(|j| id(surfaces, j) != a || id(cells, j) != b);
            found.inner += !boundary as u32;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image of `width` by `height` pixels whose pixel (x, y) has the id `of(x, y)`.
    fn image(width: u32, height: u32, of: impl Fn(u32, u32) -> u32) -> Vec<u8> {
        (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).flat_map(|(x, y)| of(x, y).to_le_bytes()).collect()
    }

    #[test]
    fn ids_fill_the_four_bytes_of_a_pixel() {
        assert_eq!(id_bytes(0, 0), [1, 0, 0, 0], "0 is the background");
        assert_eq!(id_bytes(1, 0x1234), [0x35, 0x12, 1, 0]);
        assert_eq!(id_bytes(1599, 11), [12, 0, 0x3f, 6], "an object past 255 keeps its own id");
        assert_ne!(id_bytes(2, 0), id_bytes(1, 0xffff));
    }

    #[test]
    fn a_difference_counts_against_the_view_only_away_from_a_boundary() {
        // Two facets side by side; the cells' image has the boundary a pixel to the right: a column differs, and all
        // of it lies on the boundary.
        let surfaces = image(8, 6, |x, _| if x < 4 { 7 } else { 9 });
        let shifted = image(8, 6, |x, _| if x < 5 { 7 } else { 9 });
        assert_eq!(compare(8, 6, &surfaces, &surfaces), Compared { width: 8, height: 6, covered: 48, differing: 0, inner: 0 });
        assert_eq!(compare(8, 6, &surfaces, &shifted), Compared { width: 8, height: 6, covered: 48, differing: 6, inner: 0 });
        // A facet the view missed: its pixels differ, and those inside it are no boundary in either image.
        let (seen, missed) = (image(9, 9, |x, y| if (2..7).contains(&x) && (2..7).contains(&y) { 5 } else { 0 }), image(9, 9, |_, _| 0));
        let found = compare(9, 9, &seen, &missed);
        assert_eq!((found.covered, found.differing, found.inner), (25, 25, 9));
        assert_eq!(found.line(), "GPU: 9 × 9 pixels, 25 covered; 25 differing, 9 outside the border");
        // A single pixel of another id is its own boundary.
        let speck = image(9, 9, |x, y| if (x, y) == (4, 4) { 3 } else { 0 });
        assert_eq!(compare(9, 9, &speck, &missed).inner, 0);
    }

    #[test]
    fn the_images_have_the_cameras_aspect() {
        assert_eq!(size(480, 16.0 / 9.0), [480, 270]);
        assert_eq!(size(480, 1.78), [480, 270]);
        assert_eq!(size(480, 1000.0), [480, 1]);
    }
}
