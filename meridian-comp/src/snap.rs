//! Window snapping (issue #63): drag a window to an edge or corner of the
//! monitor to give it half or a quarter of the screen, or the top edge to
//! maximize it. `Mod+Left`, `Mod+Right`, `Mod+Up` and `Mod+Down` do the
//! same from the keyboard.
//!
//! This file holds the geometry only (which zone a pointer position asks
//! for, and the rectangle of each zone), so it can be tested without a
//! compositor. The compositor side is in `snap_window` and friends below.
//!
//! Reference: COSMIC's `cosmic-comp/src/shell/grabs/moving.rs` (snap while
//! moving) and niri's interactive move, read for ideas; nothing is copied.

use smithay::{
    desktop::Window,
    output::Output,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel,
    utils::{Logical, Point},
};

use crate::{
    decorations::{TITLE_HEIGHT, is_decorated},
    layout::Rect,
    state::Meridian,
};

/// Where a snapped window goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Left,
    Right,
    /// The whole usable area (the top edge).
    Maximize,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// The zone a pointer at `pointer` asks for, on a monitor covering
/// `screen`. The pointer cannot leave the monitor, so "at the edge" means
/// within `threshold` pixels of it. Near the ends of an edge (a fifth of
/// its length, at least `threshold`) the corner's quarter is chosen, if
/// `quarters` is on. The bottom edge alone asks for nothing.
pub fn zone_at(pointer: Point<f64, Logical>, screen: Rect, threshold: i32, quarters: bool) -> Option<Zone> {
    let threshold = threshold.max(1) as f64;
    let (w, h) = (screen.size.w as f64, screen.size.h as f64);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let x = pointer.x - screen.loc.x as f64;
    let y = pointer.y - screen.loc.y as f64;
    if x < 0.0 || y < 0.0 || x >= w || y >= h {
        return None; // on another monitor
    }

    let left = x < threshold;
    let right = x >= w - threshold;
    let top = y < threshold;
    let bottom = y >= h - threshold;
    // How far along an edge counts as "near the corner".
    let band_x = (w / 5.0).max(threshold);
    let band_y = (h / 5.0).max(threshold);
    let near_top = y < band_y;
    let near_bottom = y >= h - band_y;
    let near_left = x < band_x;
    let near_right = x >= w - band_x;

    if quarters {
        // On a side edge near its top or bottom, or on the top/bottom edge
        // near its left or right end.
        let corner = |side: bool, along_start: bool, along_end: bool| side && (along_start || along_end);
        if corner(left, near_top, false) || corner(top, near_left, false) {
            return Some(Zone::TopLeft);
        }
        if corner(right, near_top, false) || corner(top, near_right, false) {
            return Some(Zone::TopRight);
        }
        if corner(left, false, near_bottom) || corner(bottom, near_left, false) {
            return Some(Zone::BottomLeft);
        }
        if corner(right, false, near_bottom) || corner(bottom, near_right, false) {
            return Some(Zone::BottomRight);
        }
    }
    if left {
        Some(Zone::Left)
    } else if right {
        Some(Zone::Right)
    } else if top {
        Some(Zone::Maximize)
    } else {
        None
    }
}

/// The rectangle a zone gives a window, title bar included, inside the
/// usable `area` (the monitor minus the bar and dock). Halves and quarters
/// share the odd pixel so that together they cover the area exactly.
pub fn zone_rect(zone: Zone, area: Rect) -> Rect {
    let (x, y, w, h) = (area.loc.x, area.loc.y, area.size.w.max(1), area.size.h.max(1));
    let left_w = w / 2;
    let right_w = w - left_w;
    let top_h = h / 2;
    let bottom_h = h - top_h;
    let (loc, size) = match zone {
        Zone::Maximize => ((x, y), (w, h)),
        Zone::Left => ((x, y), (left_w, h)),
        Zone::Right => ((x + left_w, y), (right_w, h)),
        Zone::TopLeft => ((x, y), (left_w, top_h)),
        Zone::TopRight => ((x + left_w, y), (right_w, top_h)),
        Zone::BottomLeft => ((x, y + top_h), (left_w, bottom_h)),
        Zone::BottomRight => ((x + left_w, y + top_h), (right_w, bottom_h)),
    };
    Rect::new(loc.into(), (size.0.max(1), size.1.max(1)).into())
}

/// Where a window that is dragged out of a zone goes: its old size, placed
/// so that the pointer holds it at the same fraction of its width as
/// before (a title bar grabbed in the middle stays grabbed in the middle),
/// and at the same height above or below the pointer.
pub fn unsnapped_location(
    pointer: Point<f64, Logical>,
    snapped: Rect,
    restored_width: i32,
) -> Point<i32, Logical> {
    let fraction = if snapped.size.w > 0 {
        ((pointer.x - snapped.loc.x as f64) / snapped.size.w as f64).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let x = pointer.x - fraction * restored_width.max(1) as f64;
    // The top does not move, so the grab's height above or below the
    // pointer stays the same.
    Point::from((x.round() as i32, snapped.loc.y))
}

impl Meridian {
    /// The part of `output` that windows may use: the monitor minus the
    /// space the bar, dock and other layer surfaces reserve.
    pub fn usable_area_on(&self, output: &Output) -> Option<Rect> {
        let output_geo = self.space.output_geometry(output)?;
        let mut area = smithay::desktop::layer_map_for_output(output).non_exclusive_zone();
        area.loc += output_geo.loc; // the zone is relative to the output
        Some(area)
    }

    /// The zone the pointer at `pos` asks for while a window is dragged,
    /// with the frame rectangle it would get, or `None`.
    pub fn snap_target(&self, pos: Point<f64, Logical>) -> Option<(Zone, Output, Rect)> {
        let settings = self.config.snapping;
        if !settings.enabled || self.layout_is_managed() {
            return None;
        }
        let output = self.space.output_under(pos).next()?.clone();
        let screen = self.space.output_geometry(&output)?;
        let zone = zone_at(pos, screen, settings.edge_threshold, settings.quarters)?;
        let area = self.usable_area_on(&output)?;
        Some((zone, output, zone_rect(zone, area)))
    }

    /// Give `window` a zone on `output`. The size and place from before are
    /// kept (only the first time, so going from one zone to another still
    /// remembers the size before the first).
    pub fn snap_window(&mut self, window: &Window, zone: Zone, output: &Output) {
        if self.layout_is_managed() || crate::fullscreen::is_fullscreen(window) {
            return;
        }
        let Some(toplevel) = window.toplevel() else { return };
        let Some(area) = self.usable_area_on(output) else { return };
        let placement = self.placement(window);
        if placement.restore.get().is_none() {
            let location = self.space.element_location(window).unwrap_or(area.loc);
            placement.restore.set(Some(Rect::new(location, window.geometry().size)));
        }
        placement.snapped.set(Some(zone));

        let frame = zone_rect(zone, area);
        let bar = if is_decorated(window) { TITLE_HEIGHT } else { 0 };
        toplevel.with_pending_state(|state| {
            state.size = Some((frame.size.w, (frame.size.h - bar).max(1)).into());
            if zone == Zone::Maximize {
                state.states.set(xdg_toplevel::State::Maximized);
                for edge in TILED_EDGES {
                    state.states.unset(edge);
                }
            } else {
                // "Tiled" tells the client its edges touch other windows or
                // the screen: no shadows or rounded corners there.
                state.states.unset(xdg_toplevel::State::Maximized);
                for edge in TILED_EDGES {
                    state.states.set(edge);
                }
            }
        });
        toplevel.send_pending_configure();
        self.space
            .map_element(window.clone(), (frame.loc.x, frame.loc.y + bar), true);
        tracing::debug!("window snapped to {zone:?} on {}", output.name());
        self.ipc_broadcast();
        self.queue_redraw("snap");
    }

    /// Take `window` out of its zone (or out of maximize): tell it its old
    /// size and return where it was before. `None` if it was not snapped.
    pub fn unsnap(&mut self, window: &Window) -> Option<Rect> {
        let placement = self.placement(window);
        placement.snapped.take()?;
        let before = placement.restore.take();
        if let Some(toplevel) = window.toplevel() {
            toplevel.with_pending_state(|state| {
                state.size = before.map(|rect| rect.size);
                state.states.unset(xdg_toplevel::State::Maximized);
                for edge in TILED_EDGES {
                    state.states.unset(edge);
                }
            });
            toplevel.send_pending_configure();
        }
        self.ipc_broadcast();
        self.queue_redraw("snap");
        before
    }

    /// `Mod+Down`, or the maximize button on a maximized window: back to
    /// the size and place from before.
    pub fn restore_window(&mut self, window: &Window) {
        if let Some(before) = self.unsnap(window) {
            self.space.map_element(window.clone(), before.loc, true);
        }
    }

    /// Keyboard snapping (`Mod+Left`, `Mod+Right`, `Mod+Up`) on the
    /// focused window, on its own monitor.
    pub fn snap_focused(&mut self, zone: Zone) {
        let Some(window) = self.focused_window() else { return };
        let Some(output) = self.window_output(&window) else { return };
        self.snap_window(&window, zone, &output);
    }

    /// True while the window fills its monitor's usable area through
    /// maximize (title bar button, double-click, `Mod+Up`, a top-edge drag).
    pub fn is_maximized(&self, window: &Window) -> bool {
        self.placement(window).snapped.get() == Some(Zone::Maximize)
    }
}

/// The four xdg_toplevel "tiled" edge states.
const TILED_EDGES: [xdg_toplevel::State; 4] = [
    xdg_toplevel::State::TiledLeft,
    xdg_toplevel::State::TiledRight,
    xdg_toplevel::State::TiledTop,
    xdg_toplevel::State::TiledBottom,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rect {
        Rect::new((0, 0).into(), (1280, 800).into())
    }

    fn at(x: f64, y: f64) -> Option<Zone> {
        zone_at((x, y).into(), screen(), 8, true)
    }

    #[test]
    fn edges_and_corners() {
        assert_eq!(at(0.0, 400.0), Some(Zone::Left));
        assert_eq!(at(1279.0, 400.0), Some(Zone::Right));
        assert_eq!(at(640.0, 0.0), Some(Zone::Maximize));
        assert_eq!(at(640.0, 799.0), None, "the bottom edge alone asks for nothing");
        assert_eq!(at(640.0, 400.0), None);
        // Corners, from either edge.
        assert_eq!(at(0.0, 10.0), Some(Zone::TopLeft));
        assert_eq!(at(20.0, 0.0), Some(Zone::TopLeft));
        assert_eq!(at(1279.0, 30.0), Some(Zone::TopRight));
        assert_eq!(at(0.0, 790.0), Some(Zone::BottomLeft));
        assert_eq!(at(1270.0, 799.0), Some(Zone::BottomRight));
    }

    #[test]
    fn threshold_is_respected() {
        assert_eq!(at(7.9, 400.0), Some(Zone::Left));
        assert_eq!(at(8.0, 400.0), None);
        assert_eq!(at(1272.0, 400.0), Some(Zone::Right));
        assert_eq!(at(1271.9, 400.0), None);
    }

    #[test]
    fn without_quarters_corners_are_halves_or_maximize() {
        let at = |x, y| zone_at(Point::from((x, y)), screen(), 8, false);
        assert_eq!(at(0.0, 5.0), Some(Zone::Left));
        assert_eq!(at(1279.0, 795.0), Some(Zone::Right));
        assert_eq!(at(5.0, 0.0), Some(Zone::Left));
        assert_eq!(at(300.0, 0.0), Some(Zone::Maximize));
    }

    #[test]
    fn a_second_monitor_is_measured_from_its_own_corner() {
        let second = Rect::new((1280, 0).into(), (1920, 1080).into());
        assert_eq!(zone_at((1280.0, 540.0).into(), second, 8, true), Some(Zone::Left));
        assert_eq!(zone_at((3199.0, 540.0).into(), second, 8, true), Some(Zone::Right));
        assert_eq!(zone_at((100.0, 540.0).into(), second, 8, true), None, "a point on another monitor");
    }

    /// Every zone rectangle stays inside the area, halves and quarters
    /// cover it exactly with no overlap, for many area sizes (a small
    /// property test without extra dependencies).
    #[test]
    fn zones_tile_the_area_for_many_sizes() {
        let mut seed: u64 = 0x5eed;
        let mut next = |max: i32| {
            // A tiny linear congruential generator: deterministic, so a
            // failure can be reproduced.
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as i32).rem_euclid(max)
        };
        for _ in 0..500 {
            let area = Rect::new(
                (next(3000) - 500, next(2000) - 300).into(),
                (next(4000) + 1, next(3000) + 1).into(),
            );
            let all = [
                Zone::Maximize,
                Zone::Left,
                Zone::Right,
                Zone::TopLeft,
                Zone::TopRight,
                Zone::BottomLeft,
                Zone::BottomRight,
            ];
            for zone in all {
                let rect = zone_rect(zone, area);
                assert!(area.contains_rect(rect) || area.size.w == 1 || area.size.h == 1, "{zone:?} {rect:?} outside {area:?}");
            }
            let (left, right) = (zone_rect(Zone::Left, area), zone_rect(Zone::Right, area));
            if area.size.w >= 2 {
                assert!(!left.overlaps(right), "halves overlap in {area:?}");
                assert_eq!(left.size.w + right.size.w, area.size.w);
                assert_eq!(left.loc.x + left.size.w, right.loc.x, "gap between halves in {area:?}");
            }
            if area.size.w >= 2 && area.size.h >= 2 {
                let quarters = [Zone::TopLeft, Zone::TopRight, Zone::BottomLeft, Zone::BottomRight].map(|z| zone_rect(z, area));
                let total: i64 = quarters.iter().map(|r| r.size.w as i64 * r.size.h as i64).sum();
                assert_eq!(total, area.size.w as i64 * area.size.h as i64, "quarters leave a gap in {area:?}");
                for (i, a) in quarters.iter().enumerate() {
                    for b in &quarters[i + 1..] {
                        assert!(!a.overlaps(*b), "{a:?} overlaps {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn dragging_out_keeps_the_grab_point() {
        // Snapped to the left half of a 1280-wide area, 640 wide; grabbed
        // a quarter of the way along its title bar.
        let snapped = Rect::new((0, 34).into(), (640, 730).into());
        let pointer = Point::from((160.0, 50.0));
        let loc = unsnapped_location(pointer, snapped, 400);
        // A quarter of 400 is 100: the window's left edge is 100 px left
        // of the pointer, and its top does not jump.
        assert_eq!(loc, Point::from((60, 34)));
    }
}
