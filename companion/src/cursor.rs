//! The companion's own cursor position.
//!
//! The phone already applies the acceleration curve, so the companion injects absolute positions:
//! the OS's pointer acceleration ("Enhance pointer precision" on Windows) never sees a relative
//! move and cannot double-accelerate. Positions are clamped to the virtual desktop so excess
//! movement at an edge is discarded and returning motion responds at once.

/// The virtual desktop in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Leftmost x (negative when a monitor sits left of the primary one).
    pub left: i32,
    /// Topmost y.
    pub top: i32,
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
}

impl Rect {
    fn clamp(self, (x, y): (i64, i64)) -> (i32, i32) {
        let right = i64::from(self.left) + i64::from(self.width.max(1)) - 1;
        let bottom = i64::from(self.top) + i64::from(self.height.max(1)) - 1;
        let x = x.clamp(i64::from(self.left), right);
        let y = y.clamp(i64::from(self.top), bottom);
        (
            i32::try_from(x).unwrap_or(self.left),
            i32::try_from(y).unwrap_or(self.top),
        )
    }

    /// Maps a pixel to the 0–65535 range used for absolute input on the whole virtual desktop.
    #[must_use]
    pub fn normalized(self, (x, y): (i32, i32)) -> (i32, i32) {
        let axis = |v: i32, origin: i32, size: i32| {
            let span = i64::from(size.max(2)) - 1;
            let offset = (i64::from(v) - i64::from(origin)).clamp(0, span);
            i32::try_from((offset * 65_535 + span / 2) / span).unwrap_or(0)
        };
        (
            axis(x, self.left, self.width),
            axis(y, self.top, self.height),
        )
    }
}

/// Tracks where the companion last put the cursor.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    last: Option<(i32, i32)>,
}

/// Further than this from our last position means someone else moved the cursor.
const RESYNC_PX: u32 = 1;

impl Cursor {
    /// Applies a whole-pixel delta. `actual` is where the OS cursor is now: if it differs from
    /// our last position by more than rounding, the physical mouse moved and we continue from
    /// there. Returns the new, clamped position to inject.
    pub fn step(&mut self, actual: (i32, i32), bounds: Rect, (dx, dy): (i32, i32)) -> (i32, i32) {
        let base = match self.last {
            Some(last)
                if last.0.abs_diff(actual.0) <= RESYNC_PX
                    && last.1.abs_diff(actual.1) <= RESYNC_PX =>
            {
                last
            }
            _ => actual,
        };
        let next = bounds.clamp((
            i64::from(base.0) + i64::from(dx),
            i64::from(base.1) + i64::from(dy),
        ));
        self.last = Some(next);
        next
    }

    /// Forgets the tracked position, e.g. when a new phone session starts.
    pub fn reset(&mut self) {
        self.last = None;
    }
}
