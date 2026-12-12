//! How an edge's thumbnails are laid out in one sprite image (FR-U4). All pure.

use serde::{Deserialize, Serialize};

/// The most thumbnails one sprite holds.
const MOST_TILES: f64 = 120.0;
/// The granularity of the interval and its minimum, in seconds.
const STEP_SECONDS: f64 = 0.5;
/// How many thumbnails sit in a row.
const COLUMNS: u32 = 10;
/// The width of a thumbnail, in pixels.
const TILE_WIDTH: u32 = 160;
/// The height of a thumbnail, in pixels.
const TILE_HEIGHT: u32 = 90;

/// How an edge's thumbnails sit in its sprite image: tile i shows the video at `start + i * interval`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpriteLayout {
    /// The time of the first tile.
    pub start: f64,
    /// Seconds between two tiles.
    pub interval: f64,
    /// How many tiles there are.
    pub count: u32,
    /// Tiles in a row.
    pub columns: u32,
    /// Rows of tiles.
    pub rows: u32,
    /// The width of a tile, in pixels.
    pub tile_width: u32,
    /// The height of a tile, in pixels.
    pub tile_height: u32,
}

/// Lays out thumbnails evenly over `start` to `end`, or `None` when the window is empty.
pub fn sprite_layout(start: f64, end: f64) -> Option<SpriteLayout> {
    let length = end - start;
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    let interval = ((length / MOST_TILES / STEP_SECONDS).ceil() * STEP_SECONDS).max(STEP_SECONDS);
    let count = ((length / interval).ceil() as u32).max(1);
    let columns = COLUMNS.min(count);
    Some(SpriteLayout {
        start,
        interval,
        count,
        columns,
        rows: count.div_ceil(columns),
        tile_width: TILE_WIDTH,
        tile_height: TILE_HEIGHT,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fifty_second_window_gets_a_tile_every_half_second() {
        let layout = sprite_layout(100.0, 150.0).unwrap();

        assert_eq!(layout.start, 100.0);
        assert_eq!(layout.interval, 0.5);
        assert_eq!(layout.count, 100);
        assert_eq!((layout.columns, layout.rows), (10, 10));
        assert_eq!((layout.tile_width, layout.tile_height), (160, 90));
    }

    #[test]
    fn a_long_window_widens_the_interval_to_stay_within_the_most_tiles() {
        let layout = sprite_layout(0.0, 180.0).unwrap();

        assert_eq!(layout.interval, 1.5);
        assert_eq!(layout.count, 120);
        assert_eq!(layout.rows, 12);
    }

    #[test]
    fn a_short_window_gets_a_single_row() {
        let layout = sprite_layout(0.0, 3.0).unwrap();

        assert_eq!(layout.interval, 0.5);
        assert_eq!(layout.count, 6);
        assert_eq!((layout.columns, layout.rows), (6, 1));
    }

    #[test]
    fn an_empty_or_reversed_window_has_no_layout() {
        assert_eq!(sprite_layout(5.0, 5.0), None);
        assert_eq!(sprite_layout(5.0, 1.0), None);
        assert_eq!(sprite_layout(0.0, f64::NAN), None);
    }
}
