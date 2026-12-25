//! Compact frame metadata and local verification contracts.

use crate::desktop::{MonitorInfo, Observation, Rect, WindowInfo};

pub const GRID_WIDTH: usize = 256;
pub const GRID_HEIGHT: usize = 160;

/// Whether every pixel is black. Alpha is ignored because captures are normally
/// opaque even when nothing was drawn.
pub fn is_blank(frame: &image::RgbaImage) -> bool {
    frame.pixels().all(|p| p[0] | p[1] | p[2] == 0)
}

#[derive(Clone, PartialEq, Eq)]
pub struct FrameSignature {
    /// Row-major luminance, one byte per cell.
    pub luma: Box<[u8; GRID_WIDTH * GRID_HEIGHT]>,
    pub digest: u64,
}

/// Dirty bounds use the same virtual desktop pixels as the source observation.
pub type DirtyRect = Rect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OsDelta {
    pub focus_changed: bool,
    pub title_changed: bool,
    pub geometry_changed: bool,
}

impl OsDelta {
    pub(crate) fn between(
        before: Option<&WindowInfo>,
        after: Option<&WindowInfo>,
        geometry_changed: bool,
    ) -> Self {
        Self {
            focus_changed: before.map(|w| (&w.id, &w.app)) != after.map(|w| (&w.id, &w.app)),
            title_changed: before.map(|w| &w.title) != after.map(|w| &w.title),
            geometry_changed: geometry_changed
                || before.and_then(|w| w.bounds) != after.and_then(|w| w.bounds),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoiComparison {
    MeaningfulChange,
    CursorFlickerOnly,
    Unchanged,
    Inconclusive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameDecision {
    pub reason: FrameReason,
    pub send_frame: bool,
    pub dirty_rect: Option<DirtyRect>,
    pub os_delta: OsDelta,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameReason {
    Initial,
    Uncompared,
    ContentChanged,
    GeometryChanged,
    MonitorChanged,
    FocusChanged,
    Unchanged,
}

/// Local adapter acknowledgement, never a tool argument. Only an unchanged
/// capture can reuse an earlier upload. Failed uploads do not qualify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameDelivery {
    Sent(u64),
    Unchanged {
        observation_id: u64,
        last_sent_observation_id: u64,
    },
}

/// A stream may alias its latest offered frame to the last successful upload.
/// Review captures and MCP observations are never offered through this path.
#[derive(Default)]
pub(crate) struct TransmittedObservations {
    tracking: bool,
    offered: Option<(u64, Rect, u64)>,
    sent: Option<(u64, Rect, u64)>,
    unchanged: Option<u64>,
}

impl TransmittedObservations {
    /// A new socket needs a fresh upload acknowledgement, but may resend the
    /// frame already offered to this stream without another desktop capture.
    pub fn begin_epoch(&mut self, latest: Option<&Observation>, scene_revision: u64) {
        if self.offered.is_none()
            && let Some(frame) = latest
        {
            self.offer(frame, scene_revision);
        }
        self.tracking = true;
        self.sent = None;
        self.unchanged = None;
    }

    pub fn offer(&mut self, frame: &Observation, scene_revision: u64) {
        let next = (frame.observation_id, frame.bounds, scene_revision);
        if self.offered != Some(next) {
            self.offered = Some(next);
            self.unchanged = None;
        }
    }

    pub fn acknowledge(&mut self, delivery: FrameDelivery) {
        let Some((id, bounds, revision)) = self.offered else {
            return;
        };
        match delivery {
            FrameDelivery::Sent(sent) if sent == id => {
                self.tracking = true;
                self.sent = self.offered;
                self.unchanged = None;
            }
            FrameDelivery::Unchanged {
                observation_id,
                last_sent_observation_id,
            } if observation_id == id
                && self.sent == Some((last_sent_observation_id, bounds, revision)) =>
            {
                self.unchanged = Some(id);
            }
            _ => {}
        }
    }

    pub fn visible_id(&self, current: u64, revision: u64) -> Option<u64> {
        // Existing adapters without delivery acknowledgements send every frame.
        if !self.tracking {
            return Some(current);
        }
        let (id, _, sent_revision) = self.sent?;
        ((id == current || self.unchanged == Some(current)) && revision == sent_revision)
            .then_some(id)
    }
}

fn bin(i: usize, count: usize, size: u32) -> std::ops::Range<u32> {
    let edge = |n: usize| (n as u64 * u64::from(size) / count as u64) as u32;
    let start = edge(i);
    start..edge(i + 1).max(start + 1)
}

impl FrameSignature {
    pub fn new(frame: &image::RgbaImage) -> Self {
        let mut luma = Box::new([0; GRID_WIDTH * GRID_HEIGHT]);
        let (width, height) = frame.dimensions();
        // Average all pixels in each bin. Repeat source pixels for tiny captures.
        if width != 0 && height != 0 {
            let raw = frame.as_raw();
            let stride = width as usize * 4;
            let x_bins: [(usize, usize); GRID_WIDTH] = std::array::from_fn(|gx| {
                let xs = bin(gx, GRID_WIDTH, width);
                (xs.start as usize, xs.end as usize)
            });
            for gy in 0..GRID_HEIGHT {
                let ys = bin(gy, GRID_HEIGHT, height);
                let y_count = ys.len() as u64;
                let mut row_sums = [0u64; GRID_WIDTH];
                for y in ys {
                    let row_start = y as usize * stride;
                    let row = &raw[row_start..row_start + stride];
                    for (sum, &(x0, x1)) in row_sums.iter_mut().zip(&x_bins) {
                        let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                        for px in row[x0 * 4..x1 * 4].as_chunks::<4>().0 {
                            r += u32::from(px[0]);
                            g += u32::from(px[1]);
                            b += u32::from(px[2]);
                        }
                        *sum += 77 * u64::from(r) + 150 * u64::from(g) + 29 * u64::from(b);
                    }
                }
                let luma_row = &mut luma[gy * GRID_WIDTH..(gy + 1) * GRID_WIDTH];
                for ((cell, &sum), &(x0, x1)) in luma_row.iter_mut().zip(&row_sums).zip(&x_bins) {
                    let count = (x1 - x0) as u64 * y_count;
                    *cell = ((sum + 128 * count) / (256 * count)) as u8;
                }
            }
        }
        Self {
            digest: xxhash_rust::xxh3::xxh3_64(luma.as_slice()),
            luma,
        }
    }

    fn dirty(&self, other: &Self, bounds: Rect, raster: (u32, u32)) -> Option<Rect> {
        if self.digest == other.digest && self.luma == other.luma {
            return None;
        }
        let (mut left, mut top, mut right, mut bottom) = (GRID_WIDTH, GRID_HEIGHT, 0, 0);
        for (i, (a, b)) in self.luma.iter().zip(other.luma.iter()).enumerate() {
            if a != b {
                let (x, y) = (i % GRID_WIDTH, i / GRID_WIDTH);
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
        // Map the actual source bins, including rounding at fractional scales.
        let axis = |lo: usize, hi: usize, size: u32, cells: usize, pixels: u32| {
            let scale = |n: u32| u64::from(n) * u64::from(size);
            let first = scale(bin(lo, cells, pixels).start) / u64::from(pixels);
            let end = scale(bin(hi - 1, cells, pixels).end).div_ceil(u64::from(pixels));
            (first as u32, (end - first) as u32)
        };
        let (dx, width) = axis(left, right, bounds.width, GRID_WIDTH, raster.0);
        let (dy, height) = axis(top, bottom, bounds.height, GRID_HEIGHT, raster.1);
        Some(Rect {
            x: bounds.x.saturating_add_unsigned(dx),
            y: bounds.y.saturating_add_unsigned(dy),
            width,
            height,
        })
    }
}

struct Scene {
    id: u64,
    bounds: Rect,
    size: (u32, u32),
    monitors: Vec<MonitorInfo>,
    window: Option<WindowInfo>,
    signature: FrameSignature,
}

#[derive(Default)]
pub struct FrameGate {
    last_sent: Option<u64>,
    committed: Option<Scene>,
    pending: Option<Scene>,
}

impl FrameGate {
    /// Only the matching upload can promote a candidate to the comparison baseline.
    pub fn mark_sent(&mut self, observation_id: u64) {
        self.last_sent = Some(observation_id);
        if self
            .pending
            .as_ref()
            .is_some_and(|s| s.id == observation_id)
        {
            self.committed = self.pending.take();
        } else if self
            .committed
            .as_ref()
            .is_some_and(|s| s.id != observation_id)
        {
            self.committed = None;
        }
    }

    pub fn last_sent_observation_id(&self) -> Option<u64> {
        self.last_sent
    }

    pub fn observe(&mut self, observation: &Observation) -> FrameDecision {
        let next = self.pending.insert(Scene {
            id: observation.observation_id,
            bounds: observation.bounds,
            size: observation.frame.dimensions(),
            monitors: observation.monitors.clone(),
            window: observation.active_window.clone(),
            signature: FrameSignature::new(&observation.frame),
        });
        let Some(prev) = &self.committed else {
            return FrameDecision {
                reason: FrameReason::Initial,
                send_frame: true,
                dirty_rect: Some(next.bounds),
                os_delta: OsDelta::default(),
            };
        };
        let geometry = prev.bounds != next.bounds || prev.size != next.size;
        let monitors = prev.monitors != next.monitors;
        let os_delta = OsDelta::between(prev.window.as_ref(), next.window.as_ref(), geometry);
        let dirty_rect = if geometry || monitors {
            Some(next.bounds)
        } else {
            prev.signature
                .dirty(&next.signature, next.bounds, next.size)
        };
        let reason = if monitors {
            FrameReason::MonitorChanged
        } else if os_delta.geometry_changed {
            FrameReason::GeometryChanged
        } else if os_delta.focus_changed || os_delta.title_changed {
            FrameReason::FocusChanged
        } else if dirty_rect.is_some() {
            FrameReason::ContentChanged
        } else {
            FrameReason::Unchanged
        };
        FrameDecision {
            reason,
            send_frame: reason != FrameReason::Unchanged,
            dirty_rect,
            os_delta,
        }
    }

    pub fn compare_roi(
        &self,
        before: &Observation,
        after: &Observation,
        roi: Rect,
    ) -> RoiComparison {
        compare_roi(before, after, roi, CaretContext::Public)
    }
}

pub(crate) enum CaretContext {
    Public,
    Progress,
    Review {
        plain_enter: bool,
        text_action: bool,
        outside_checked_spatial_pins: bool,
    },
}

pub(crate) fn display_scale(frame: &Observation, roi: Rect) -> Option<f64> {
    let right = roi.x.checked_add_unsigned(roi.width.checked_sub(1)?)?;
    let bottom = roi.y.checked_add_unsigned(roi.height.checked_sub(1)?)?;
    let mut displays = frame
        .monitors
        .iter()
        .filter(|m| m.bounds.contains(roi.x, roi.y) && m.bounds.contains(right, bottom));
    let scale = displays.next()?.scale_factor;
    (displays.next().is_none() && scale.is_finite() && scale > 0.).then_some(scale)
}

impl CaretContext {
    fn limits(
        self,
        frame: &Observation,
        left: u32,
        top: u32,
        width: u32,
        height: u32,
    ) -> (u32, u32) {
        let bounds = frame.bounds;
        let (w, h) = frame.frame.dimensions();
        let ratio =
            |pixels: u32, source: u32| f64::from(pixels - 1) / f64::from((source - 1).max(1));
        let (rx, ry) = (ratio(w, bounds.width), ratio(h, bounds.height));
        let narrow = (2. * rx).ceil().clamp(1., 2.) as u32;
        let (plain_enter, text_action, spatial) = match self {
            Self::Public => return (4, 48),
            Self::Progress => return (narrow, (48. * ry.min(1.)).ceil() as u32),
            Self::Review {
                plain_enter,
                text_action,
                outside_checked_spatial_pins,
            } => (plain_enter, text_action, outside_checked_spatial_pins),
        };
        // Project the stroke endpoints, including the ROI offset, back to the source.
        let axis = |origin: i32, start: u32, size: u32, r: f64| {
            let offset = |p: u32| {
                if r == 0. {
                    0
                } else {
                    (f64::from(p) / r).round() as u32
                }
            };
            let first = offset(start);
            Some((
                origin.checked_add_unsigned(first)?,
                offset(start + size - 1) - first + 1,
            ))
        };
        let scale = axis(bounds.x, left, width, rx)
            .zip(axis(bounds.y, top, height, ry))
            .and_then(|((x, width), (y, height))| {
                display_scale(
                    frame,
                    Rect {
                        x,
                        y,
                        width,
                        height,
                    },
                )
            });
        let wide = (w, h) == (bounds.width, bounds.height)
            && scale.is_some_and(|s| s >= 2.)
            && (plain_enter || spatial);
        let source_height = match scale {
            Some(s) if width == 1 && (plain_enter || text_action) => (50. * s).ceil().min(64.),
            _ => 48.,
        };
        (
            if wide { 4 } else { narrow },
            (source_height * ry).ceil().min(64.) as u32,
        )
    }
}

pub(crate) fn compare_roi(
    before: &Observation,
    after: &Observation,
    roi: Rect,
    context: CaretContext,
) -> RoiComparison {
    use RoiComparison::*;
    if before.bounds != after.bounds
        || before.frame.dimensions() != after.frame.dimensions()
        || before.monitors != after.monitors
    {
        return Inconclusive;
    }
    let Some((x, y, w, h)) = frame_roi(before, roi) else {
        return Inconclusive;
    };
    if std::sync::Arc::ptr_eq(&before.frame, &after.frame) {
        return Unchanged;
    }
    let stride = before.frame.width() as usize * 4;
    let (mut left, mut top, mut right, mut bottom) = (x + w, y + h, 0, 0);
    let mut previous = None;
    let mut shortest = w;
    let mut changed = 0;
    for row in y..y + h {
        let start = row as usize * stride + x as usize * 4;
        let end = start + w as usize * 4;
        let a = &before.frame.as_raw()[start..end];
        let b = &after.frame.as_raw()[start..end];
        if a == b {
            continue;
        }
        let (mut first, mut last) = (x + w, 0);
        for (i, (a, b)) in a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .enumerate()
        {
            if (0..3).all(|c| a[c].abs_diff(b[c]) <= 3) {
                continue;
            }
            let col = x + i as u32;
            if last != 0 && col != last {
                return MeaningfulChange;
            }
            first = first.min(col);
            last = col + 1;
            if last - first > 4 {
                return MeaningfulChange;
            }
        }
        if last == 0 {
            continue;
        }
        // Overlapping, contiguous runs also rule out empty columns. Keep the
        // original row number so a skipped blank row still splits the stroke.
        if let Some((prev_first, prev_last)) = previous
            && (row != bottom || first >= prev_last || last <= prev_first)
        {
            return MeaningfulChange;
        }
        previous = Some((first, last));
        top = top.min(row);
        bottom = row + 1;
        left = left.min(first);
        right = right.max(last);
        if right - left > 4 || bottom - top > 64 {
            return MeaningfulChange;
        }
        shortest = shortest.min(last - first);
        changed += last - first;
    }
    if changed == 0 {
        return Unchanged;
    }
    let (width, height) = (right - left, bottom - top);
    let (max_width, max_height) = context.limits(before, left, top, width, height);
    if width <= max_width
        && (8..=max_height).contains(&height)
        && height >= width * 4
        && shortest >= width.div_ceil(2)
        && changed * 4 >= width * height * 3
    {
        CursorFlickerOnly
    } else {
        MeaningfulChange
    }
}

/// Map inclusive source pixel endpoints into a possibly reduced capture.
pub(crate) fn frame_roi(obs: &Observation, roi: Rect) -> Option<(u32, u32, u32, u32)> {
    fn axis(origin: i32, length: u32, start: i32, size: u32, pixels: u32) -> Option<(u32, u32)> {
        let first = u32::try_from(origin.checked_sub(start)?).ok()?;
        let last = first.checked_add(length.checked_sub(1)?)?;
        if last >= size || pixels == 0 {
            return None;
        }
        let scale = f64::from(pixels - 1) / f64::from((size - 1).max(1));
        let first = (f64::from(first) * scale).round() as u32;
        let last = (f64::from(last) * scale).round() as u32;
        Some((first, last - first + 1))
    }
    let bounds = obs.bounds;
    let (x, w) = axis(roi.x, roi.width, bounds.x, bounds.width, obs.frame.width())?;
    let (y, h) = axis(
        roi.y,
        roi.height,
        bounds.y,
        bounds.height,
        obs.frame.height(),
    )?;
    Some((x, y, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};
    use std::sync::Arc;

    const ROI: Rect = Rect {
        x: 10,
        y: 10,
        width: 160,
        height: 120,
    };

    fn observation(id: u64, paint: &[(u32, u32, u32, u32)]) -> Observation {
        // paint entries are (x, y, width, height) blocks of white in frame pixels.
        let mut frame = RgbaImage::new(200, 200);
        for &(x, y, w, h) in paint {
            for row in y..y + h {
                for col in x..x + w {
                    frame.put_pixel(col, row, Rgba([255; 4]));
                }
            }
        }
        Observation {
            observation_id: id,
            captured_at: tokio::time::Instant::now(),
            bounds: Rect {
                x: 0,
                y: 0,
                width: 200,
                height: 200,
            },
            frame: Arc::new(frame),
            monitors: vec![],
            active_window: None,
            pointer: None,
        }
    }

    fn compare(before: &Observation, after: &Observation) -> RoiComparison {
        FrameGate::default().compare_roi(before, after, ROI)
    }

    #[test]
    fn identical_frames_are_unchanged() {
        let before = observation(1, &[]);
        let after = observation(2, &[]);
        assert_eq!(compare(&before, &after), RoiComparison::Unchanged);
    }

    #[test]
    fn a_caret_blink_is_flicker_only() {
        let before = observation(1, &[]);
        let after = observation(2, &[(50, 40, 2, 16)]);
        assert_eq!(compare(&before, &after), RoiComparison::CursorFlickerOnly);
    }

    #[test]
    fn a_scaled_caret_blink_is_flicker_only() {
        // A caret on a 2x display is about 4 frame pixels wide; it must not
        // read as a meaningful change just for being rendered larger.
        let before = observation(1, &[]);
        let after = observation(2, &[(50, 40, 4, 32)]);
        assert_eq!(compare(&before, &after), RoiComparison::CursorFlickerOnly);
    }

    /// A 4x32 stroke whose edge columns only clear the noise floor on half
    /// their rows: the left edge on the top half, the right edge on the
    /// bottom half. The measured box stays 4 wide on both sides, and exactly
    /// 96 of its 128 pixels changed, the 75% density boundary. Dropping one
    /// more pixel leaves every other caret property intact (box, aspect,
    /// contiguity), so only the density rule can reject it.
    fn antialiased_caret(drop_one: bool) -> Observation {
        let mut after = observation(2, &[(51, 40, 2, 32), (50, 40, 1, 16), (53, 56, 1, 16)]);
        if drop_one {
            Arc::make_mut(&mut after.frame).put_pixel(51, 40, Rgba([0, 0, 0, 255]));
        }
        after
    }

    #[test]
    fn a_caret_with_antialiased_edges_is_flicker_only() {
        // 96/128 changed pixels is exactly the density boundary.
        let before = observation(1, &[]);
        assert_eq!(
            compare(&before, &antialiased_caret(false)),
            RoiComparison::CursorFlickerOnly
        );
    }

    #[test]
    fn a_stroke_below_the_density_boundary_is_a_meaningful_change() {
        // 95/128 changed pixels, same 4x32 box: just under the boundary.
        let before = observation(1, &[]);
        assert_eq!(
            compare(&before, &antialiased_caret(true)),
            RoiComparison::MeaningfulChange
        );
    }

    #[test]
    fn a_dot_is_a_meaningful_change() {
        // A solid 4x4 status dot or bullet is 100% dense, but it is not a
        // vertical stroke: too short, and no taller than it is wide.
        let before = observation(1, &[]);
        let after = observation(2, &[(50, 40, 4, 4)]);
        assert_eq!(compare(&before, &after), RoiComparison::MeaningfulChange);
    }

    #[test]
    fn a_short_thick_bar_is_a_meaningful_change() {
        // 4x12 is solid and contiguous, but only 3x taller than wide; a caret
        // rendered 4px wide by scaling is proportionally taller than this.
        let before = observation(1, &[]);
        let after = observation(2, &[(50, 40, 4, 12)]);
        assert_eq!(compare(&before, &after), RoiComparison::MeaningfulChange);
    }

    #[test]
    fn a_disconnected_glyph_is_a_meaningful_change() {
        // An i (dot over stem) and an exclamation mark (stem over dot) are
        // each dense inside their box, but the blank gap rows break the
        // stroke, so neither is a caret blink.
        let before = observation(1, &[]);
        let dotted_i = observation(2, &[(50, 40, 2, 2), (50, 44, 2, 10)]);
        assert_eq!(compare(&before, &dotted_i), RoiComparison::MeaningfulChange);
        let exclamation = observation(2, &[(50, 40, 2, 10), (50, 52, 2, 2)]);
        assert_eq!(
            compare(&before, &exclamation),
            RoiComparison::MeaningfulChange
        );
    }

    #[test]
    fn separated_bars_are_a_meaningful_change() {
        // Two solid 4x18 bars with 12 blank rows between them fill exactly
        // 75% of their 4x48 box; the blank rows are what give them away.
        let before = observation(1, &[]);
        let after = observation(2, &[(50, 20, 4, 18), (50, 50, 4, 18)]);
        assert_eq!(compare(&before, &after), RoiComparison::MeaningfulChange);
    }

    #[test]
    fn a_split_row_or_disconnected_adjacent_rows_break_a_stroke() {
        let before = observation(1, &[]);
        for blocks in [
            [(50, 40, 4, 15), (50, 55, 1, 1), (52, 55, 2, 1)],
            [(50, 40, 4, 14), (50, 54, 2, 1), (52, 55, 2, 1)],
        ] {
            assert_eq!(
                compare(&before, &observation(2, &blocks)),
                RoiComparison::MeaningfulChange
            );
        }
    }

    #[test]
    fn side_by_side_marks_are_a_meaningful_change() {
        // Marks filling 75% of a 4x16 box but leaving a blank column inside
        // it are not one caret; only the blank column rejects this shape.
        let before = observation(1, &[]);
        let after = observation(2, &[(50, 40, 2, 16), (53, 40, 1, 16)]);
        assert_eq!(compare(&before, &after), RoiComparison::MeaningfulChange);
    }

    #[test]
    fn a_filled_region_is_a_meaningful_change() {
        let before = observation(1, &[]);
        let after = observation(2, &[(40, 30, 60, 40)]);
        assert_eq!(compare(&before, &after), RoiComparison::MeaningfulChange);
    }

    #[test]
    fn a_horizontal_rule_is_a_meaningful_change() {
        let before = observation(1, &[]);
        let after = observation(2, &[(30, 60, 30, 3)]);
        assert_eq!(compare(&before, &after), RoiComparison::MeaningfulChange);
    }

    #[test]
    fn mismatched_geometry_is_inconclusive() {
        let before = observation(1, &[]);
        let mut after = observation(2, &[]);
        after.bounds.width = 320;
        assert_eq!(compare(&before, &after), RoiComparison::Inconclusive);
    }

    #[test]
    fn progress_uses_inclusive_raster_scale_and_handles_singleton_axes() {
        for (width, height, expected) in [
            (1, 24, RoiComparison::CursorFlickerOnly),
            (1, 25, RoiComparison::MeaningfulChange),
            (2, 16, RoiComparison::MeaningfulChange),
        ] {
            let mut before = observation(1, &[]);
            before.bounds.width = 399;
            before.bounds.height = 399;
            let mut after = observation(2, &[(60, 10, width, height)]);
            after.bounds = before.bounds;
            assert_eq!(
                compare_roi(&before, &after, before.bounds, CaretContext::Progress),
                expected
            );
            assert_eq!(compare(&before, &after), RoiComparison::CursorFlickerOnly);
        }
        for (w, h) in [(1, 1), (1, 20), (20, 1)] {
            let mut before = observation(1, &[]);
            before.bounds.width = w;
            before.bounds.height = h;
            before.frame = Arc::new(RgbaImage::new(w, h));
            let mut after = before.clone();
            Arc::make_mut(&mut after.frame).put_pixel(0, 0, Rgba([4, 0, 0, 0]));
            assert_eq!(
                compare_roi(&before, &after, before.bounds, CaretContext::Progress),
                RoiComparison::MeaningfulChange
            );
        }
    }

    #[test]
    fn row_major_signature_matches_pixel_by_pixel_reference() {
        fn reference(frame: &image::RgbaImage) -> FrameSignature {
            let mut luma = Box::new([0; GRID_WIDTH * GRID_HEIGHT]);
            let (width, height) = frame.dimensions();
            if width != 0 && height != 0 {
                for (i, cell) in luma.iter_mut().enumerate() {
                    let xs = bin(i % GRID_WIDTH, GRID_WIDTH, width);
                    let ys = bin(i / GRID_WIDTH, GRID_HEIGHT, height);
                    let count = xs.len() as u64 * ys.len() as u64;
                    let mut sum = 0u64;
                    for y in ys {
                        for x in xs.clone() {
                            let [r, g, b, _] = frame.get_pixel(x, y).0;
                            sum += 77 * u64::from(r) + 150 * u64::from(g) + 29 * u64::from(b);
                        }
                    }
                    *cell = ((sum + 128 * count) / (256 * count)) as u8;
                }
            }
            FrameSignature {
                digest: xxhash_rust::xxh3::xxh3_64(luma.as_slice()),
                luma,
            }
        }

        for (w, h) in [
            (0, 0),
            (1, 1),
            (7, 5),
            (255, 159),
            (256, 160),
            (257, 161),
            (1366, 768),
            (1920, 1080),
        ] {
            let img = image::RgbaImage::from_fn(w, h, |x, y| {
                image::Rgba([
                    ((x.wrapping_mul(31) ^ y.wrapping_mul(17)) & 0xff) as u8,
                    ((x.wrapping_mul(7) + y.wrapping_mul(53)) & 0xff) as u8,
                    ((x.wrapping_add(y).wrapping_mul(13)) & 0xff) as u8,
                    255,
                ])
            });
            let actual = FrameSignature::new(&img);
            let expected = reference(&img);
            assert_eq!(
                actual.digest, expected.digest,
                "digest mismatch for {w}x{h}"
            );
            assert_eq!(actual.luma, expected.luma, "luma mismatch for {w}x{h}");
        }
    }
}
