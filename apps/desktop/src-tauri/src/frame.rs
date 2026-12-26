//! Where the window stands on the screen, and whether it can still stand there.

use serde::{Deserialize, Serialize};

/// In pixels of the screen, as they are, because two screens can be enlarged differently. On a Mac in points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// It fills the screen. The other numbers then say where it goes back to.
    pub full: bool,
}

/// The part of a screen that windows can use.
#[derive(Debug, Clone, Copy)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// So much of the title bar has to be on a screen, or nobody could take hold of the window.
const GRIP: (i64, i64) = (160, 32);

impl Frame {
    /// A screen may have been unplugged, or have become smaller, since the window was last open.
    pub fn is_within_reach(&self, screens: &[Area]) -> bool {
        let sensible = self.width >= 200 && self.height >= 150 && self.width <= 40_000 && self.height <= 40_000;
        sensible
            && screens.iter().any(|s| {
                let (left, right) = (i64::from(self.x), i64::from(self.x) + i64::from(self.width));
                let (from, to) = (i64::from(s.x), i64::from(s.x) + i64::from(s.width));
                let top = i64::from(self.y);
                let (above, below) = (i64::from(s.y), i64::from(s.y) + i64::from(s.height));
                right.min(to) - left.max(from) >= GRIP.0 && top >= above - 8 && top + GRIP.1 <= below
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_comes_back_only_where_somebody_can_reach_it() {
        let screens =
            [Area { x: 0, y: 0, width: 3840, height: 2100 }, Area { x: -1920, y: 300, width: 1920, height: 1040 }];
        let at = |x, y| Frame { x, y, width: 1400, height: 900, full: false };
        for (frame, fine) in [
            (at(100, 80), true),
            (at(-1700, 320), true),
            // Half of it hangs over the edge, but its title bar can be reached.
            (at(3600, 500), true),
            (at(3800, 500), false),
            (at(5000, 100), false),
            (at(100, -400), false),
            (at(100, 2090), false),
            (at(-1700, 100), false),
            (Frame { width: 3, ..at(100, 100) }, false),
        ] {
            assert_eq!(frame.is_within_reach(&screens), fine, "{frame:?}");
        }
        assert!(!at(100, 100).is_within_reach(&[]));
        assert!(
            !Frame { x: i32::MIN, y: i32::MAX, width: u32::MAX, height: u32::MAX, full: true }
                .is_within_reach(&screens)
        );
    }
}
