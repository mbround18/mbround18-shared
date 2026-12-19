//! Overlapping tiles over a 2-D grid and the weights that blend them without seams.
//!
//! Used for decoding latents in pieces (bounded memory) and for refining an upscaled picture
//! tile by tile. All sizes are in the grid's own units (latent pixels).

/// One tile: its top-left corner and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    /// Top row.
    pub y: usize,
    /// Left column.
    pub x: usize,
    /// Height.
    pub h: usize,
    /// Width.
    pub w: usize,
}

/// Tiles covering a `height` × `width` grid, each `tile` square (clamped to the grid), sharing
/// `overlap` with each neighbour. The last tile on each axis is flush with the far edge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileLayout {
    /// Grid height.
    pub height: usize,
    /// Grid width.
    pub width: usize,
    /// Overlap between neighbours, after clamping.
    pub overlap: usize,
    /// Tiles, row by row.
    pub tiles: Vec<Tile>,
}

impl TileLayout {
    /// The layout. `overlap` is clamped below half the tile so tiles always advance.
    #[must_use]
    pub fn new(height: usize, width: usize, tile: usize, overlap: usize) -> Self {
        let (th, tw) = (tile.min(height).max(1), tile.min(width).max(1));
        let overlap = overlap.min(th.min(tw).saturating_sub(1) / 2);
        let mut tiles = Vec::new();
        for y in starts(height, th, overlap) {
            for x in starts(width, tw, overlap) {
                tiles.push(Tile { y, x, h: th, w: tw });
            }
        }
        Self {
            height,
            width,
            overlap,
            tiles,
        }
    }

    /// Per-axis blend weights for `t`: (rows, columns). The tile's weight at (i, j) is
    /// `rows[i] * cols[j]`; it ramps linearly across the overlap on every side that has a
    /// neighbour and is 1 elsewhere, so it is never 0 inside the tile.
    #[cfg_attr(not(feature = "upscale"), allow(dead_code))]
    #[must_use]
    pub fn weights(&self, t: &Tile) -> (Vec<f32>, Vec<f32>) {
        self.weights_scaled(t, 1)
    }

    /// [`weights`](Self::weights) for the tile's output at `scale` units per grid unit (8 for
    /// a decoded latent tile), ramping over `overlap · scale`.
    #[must_use]
    pub fn weights_scaled(&self, t: &Tile, scale: usize) -> (Vec<f32>, Vec<f32>) {
        let r = self.overlap * scale;
        (
            ramp(t.h * scale, r, t.y > 0, t.y + t.h < self.height),
            ramp(t.w * scale, r, t.x > 0, t.x + t.w < self.width),
        )
    }
}

/// Tile origins along one axis of length `n`.
fn starts(n: usize, tile: usize, overlap: usize) -> Vec<usize> {
    if n <= tile {
        return vec![0];
    }
    let stride = tile - overlap;
    let mut out = Vec::new();
    let mut s = 0;
    while s + tile < n {
        out.push(s);
        s += stride;
    }
    out.push(n - tile);
    out.dedup();
    out
}

/// Linear ramp of length `n`: rising over the first `r` entries when `lo`, falling over the
/// last `r` when `hi`, 1 elsewhere.
fn ramp(n: usize, r: usize, lo: bool, hi: bool) -> Vec<f32> {
    #[allow(clippy::cast_precision_loss)] // tile sizes are far below 2^23
    let rf = r as f32;
    (0..n)
        .map(|i| {
            let mut w = 1.0_f32;
            if r > 0 && lo && i < r {
                #[allow(clippy::cast_precision_loss)]
                let v = (i as f32 + 0.5) / rf;
                w = w.min(v);
            }
            if r > 0 && hi && i >= n - r {
                #[allow(clippy::cast_precision_loss)]
                let v = ((n - i) as f32 - 0.5) / rf;
                w = w.min(v);
            }
            w
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every pixel covered, every tile inside, summed weight > 0, normalised weights sum to 1.
    fn check(h: usize, w: usize, tile: usize, overlap: usize) {
        let layout = TileLayout::new(h, w, tile, overlap);
        let mut sum = vec![0.0_f64; h * w];
        let mut cover = vec![0_u32; h * w];
        for t in &layout.tiles {
            assert!(
                t.y + t.h <= h && t.x + t.w <= w,
                "tile {t:?} outside {h}x{w}"
            );
            let (rows, cols) = layout.weights(t);
            for (i, r) in rows.iter().enumerate() {
                for (j, c) in cols.iter().enumerate() {
                    let k = (t.y + i) * w + t.x + j;
                    sum[k] += f64::from(r * c);
                    cover[k] += 1;
                }
            }
        }
        assert!(
            cover.iter().all(|&c| c > 0),
            "{h}x{w} tile {tile} overlap {overlap}: gap"
        );
        assert!(sum.iter().all(|&s| s > 0.0), "{h}x{w}: zero weight");
        // Normalising by the per-pixel sum is what blending does; check it is well defined
        // and that the last tile is flush with each edge.
        let last = layout.tiles.last().copied().expect("at least one tile");
        assert_eq!(last.y + last.h, h);
        assert_eq!(last.x + last.w, w);
    }

    #[test]
    fn layouts_cover_every_pixel_with_positive_weight() {
        for extent in [64, 96, 128, 160, 256, 512, 1024] {
            for (tile, overlap) in [(64, 16), (96, 16), (128, 32)] {
                check(extent, extent, tile, overlap);
            }
        }
        check(96, 160, 64, 16); // non-square
        check(1024, 512, 128, 32);
    }

    #[test]
    fn grid_smaller_than_a_tile_is_one_tile() {
        let layout = TileLayout::new(48, 40, 64, 16);
        assert_eq!(
            layout.tiles,
            vec![Tile {
                y: 0,
                x: 0,
                h: 48,
                w: 40
            }]
        );
        let (rows, cols) = layout.weights(&layout.tiles[0]);
        assert!(
            rows.iter()
                .chain(&cols)
                .all(|&v| (v - 1.0).abs() < f32::EPSILON)
        );
    }

    #[test]
    fn spike_grids_match() {
        // 4K refine: 512 latent px, 128 tiles, 32 overlap -> 5 x 5 (as measured in the spike).
        assert_eq!(TileLayout::new(512, 512, 128, 32).tiles.len(), 25);
        // 8K refine: 1024 latent px -> 11 x 11.
        assert_eq!(TileLayout::new(1024, 1024, 128, 32).tiles.len(), 121);
        // 1024 px picture decoded in 512 px tiles: 128 latent px, 64 tiles, 16 overlap -> 3 x 3.
        assert_eq!(TileLayout::new(128, 128, 64, 16).tiles.len(), 9);
    }

    #[test]
    fn ramps_rise_and_fall_symmetrically() {
        let r = ramp(8, 4, true, true);
        for i in 0..8 {
            assert!((r[i] - r[7 - i]).abs() < 1e-6);
        }
        assert!(r[0] > 0.0 && r[0] < r[1]);
    }

    #[test]
    fn overlap_is_clamped_below_half_the_tile() {
        let layout = TileLayout::new(256, 256, 64, 64);
        assert!(layout.overlap < 32);
        check(256, 256, 64, 64);
    }
}
