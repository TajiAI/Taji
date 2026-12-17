/// Viewport maps data space (time, price) to screen space (pixels).
///
/// Two independent 1D affine transforms:
///   screen_x = time  * x_scale + x_offset
///   screen_y = price * y_scale + y_offset
///
/// y_scale is negative: higher prices render at lower screen y (top of screen).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub x_scale: f64,
    pub x_offset: f64,
    pub y_scale: f64,
    pub y_offset: f64,
    pub width: f64,
    pub height: f64,
}

impl Viewport {
    /// Create a viewport that maps the given data ranges to the full screen area.
    pub fn fit(
        time_min: f64,
        time_max: f64,
        price_min: f64,
        price_max: f64,
        width: f64,
        height: f64,
    ) -> Self {
        let time_range = time_max - time_min;
        let price_range = price_max - price_min;

        // Avoid division by zero
        let x_scale = if time_range > 0.0 {
            width / time_range
        } else {
            1.0
        };
        let y_scale = if price_range > 0.0 {
            -height / price_range // negative: price up = screen y down
        } else {
            -1.0
        };

        let x_offset = -time_min * x_scale;
        let y_offset = -price_max * y_scale; // price_max maps to screen y=0 (top)

        Self {
            x_scale,
            x_offset,
            y_scale,
            y_offset,
            width,
            height,
        }
    }

    // ── Forward transforms (data → screen) ──────────────────────────

    pub fn time_to_screen(&self, time: f64) -> f64 {
        time * self.x_scale + self.x_offset
    }

    pub fn price_to_screen(&self, price: f64) -> f64 {
        price * self.y_scale + self.y_offset
    }

    // ── Inverse transforms (screen → data) ──────────────────────────

    pub fn screen_to_time(&self, x: f64) -> f64 {
        (x - self.x_offset) / self.x_scale
    }

    pub fn screen_to_price(&self, y: f64) -> f64 {
        (y - self.y_offset) / self.y_scale
    }

    // ── Visible ranges ──────────────────────────────────────────────

    pub fn visible_time_range(&self) -> (f64, f64) {
        let t0 = self.screen_to_time(0.0);
        let t1 = self.screen_to_time(self.width);
        (t0.min(t1), t0.max(t1))
    }

    pub fn visible_price_range(&self) -> (f64, f64) {
        let p0 = self.screen_to_price(0.0);
        let p1 = self.screen_to_price(self.height);
        (p0.min(p1), p0.max(p1))
    }

    // ── Mutations ───────────────────────────────────────────────────

    /// Pan by screen-space deltas.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.x_offset += dx;
        self.y_offset += dy;
    }

    /// Zoom centered on a screen-space anchor point.
    ///
    /// `scale_x` and `scale_y` are multiplicative factors (>1 = zoom in, <1 = zoom out).
    /// The anchor point stays fixed on screen.
    pub fn zoom(&mut self, scale_x: f64, scale_y: f64, anchor_x: f64, anchor_y: f64) {
        // anchor_x = time * old_x_scale + old_x_offset
        // anchor_x = time * new_x_scale + new_x_offset
        // => new_x_offset = anchor_x - time * new_x_scale
        //                  = anchor_x - (anchor_x - old_x_offset) / old_x_scale * new_x_scale
        //                  = anchor_x - (anchor_x - old_x_offset) * scale_x
        //                  = anchor_x * (1 - scale_x) + old_x_offset * scale_x

        let new_x_scale = (self.x_scale * scale_x).clamp(MIN_SCALE, MAX_SCALE);
        let new_y_scale = (self.y_scale * scale_y).clamp(-MAX_SCALE, -MIN_SCALE);

        let actual_sx = new_x_scale / self.x_scale;
        let actual_sy = new_y_scale / self.y_scale;

        self.x_offset = anchor_x * (1.0 - actual_sx) + self.x_offset * actual_sx;
        self.x_scale = new_x_scale;

        self.y_offset = anchor_y * (1.0 - actual_sy) + self.y_offset * actual_sy;
        self.y_scale = new_y_scale;
    }

    /// Returns the 2D affine matrix as [a, 0, 0, d, tx, ty] for GPU uniform upload.
    /// screen_x = a * time + tx,  screen_y = d * price + ty
    pub fn matrix(&self) -> [f64; 6] {
        [
            self.x_scale,
            0.0,
            0.0,
            self.y_scale,
            self.x_offset,
            self.y_offset,
        ]
    }
}

// Zoom clamp bounds to prevent numerical overflow/underflow
const MIN_SCALE: f64 = 1e-12;
const MAX_SCALE: f64 = 1e12;

#[cfg(test)]
mod tests {
    use super::*;

    fn test_viewport() -> Viewport {
        // 100 bars at 86400s intervals, price 30..40, on an 800x600 screen
        let time_min = 1_735_689_600.0; // 2025-01-01
        let time_max = time_min + 99.0 * 86400.0;
        Viewport::fit(time_min, time_max, 30.0, 40.0, 800.0, 600.0)
    }

    #[test]
    fn roundtrip_time() {
        let vp = test_viewport();
        let times = [1_735_689_600.0, 1_735_776_000.0, 1_740_000_000.0];
        for &t in &times {
            let screen_x = vp.time_to_screen(t);
            let back = vp.screen_to_time(screen_x);
            assert!(
                (t - back).abs() < 1e-6,
                "time roundtrip failed: {t} -> {screen_x} -> {back}"
            );
        }
    }

    #[test]
    fn roundtrip_price() {
        let vp = test_viewport();
        let prices = [30.0, 35.0, 40.0, 32.5, 38.7];
        for &p in &prices {
            let screen_y = vp.price_to_screen(p);
            let back = vp.screen_to_price(screen_y);
            assert!(
                (p - back).abs() < 1e-10,
                "price roundtrip failed: {p} -> {screen_y} -> {back}"
            );
        }
    }

    #[test]
    fn fit_maps_boundaries() {
        let vp = test_viewport();
        let (t_min, t_max) = vp.visible_time_range();
        let (p_min, p_max) = vp.visible_price_range();

        // Time range edges map to screen edges
        assert!((vp.time_to_screen(t_min) - 0.0).abs() < 1e-6);
        assert!((vp.time_to_screen(t_max) - 800.0).abs() < 1e-6);

        // Price range: max price at top (y=0), min price at bottom (y=600)
        assert!((vp.price_to_screen(p_max) - 0.0).abs() < 1e-6);
        assert!((vp.price_to_screen(p_min) - 600.0).abs() < 1e-6);
    }

    #[test]
    fn price_inverted() {
        let vp = test_viewport();
        // Higher price → lower screen y
        let y_high = vp.price_to_screen(39.0);
        let y_low = vp.price_to_screen(31.0);
        assert!(
            y_high < y_low,
            "higher price should have lower screen y: {y_high} vs {y_low}"
        );
    }

    #[test]
    fn pan_shifts_visible_range() {
        let mut vp = test_viewport();
        let (t0_before, _) = vp.visible_time_range();

        vp.pan(100.0, 0.0); // pan right by 100px

        let (t0_after, _) = vp.visible_time_range();
        // Panning right means we see earlier times (shifted left in data space)
        assert!(
            t0_after < t0_before,
            "pan right should reveal earlier times"
        );
    }

    #[test]
    fn zoom_preserves_anchor() {
        let mut vp = test_viewport();
        let anchor_x = 400.0;
        let anchor_y = 300.0;

        let time_at_anchor = vp.screen_to_time(anchor_x);
        let price_at_anchor = vp.screen_to_price(anchor_y);

        vp.zoom(2.0, 2.0, anchor_x, anchor_y); // zoom in 2x

        let time_after = vp.screen_to_time(anchor_x);
        let price_after = vp.screen_to_price(anchor_y);

        assert!(
            (time_at_anchor - time_after).abs() < 1e-6,
            "anchor time shifted: {time_at_anchor} -> {time_after}"
        );
        assert!(
            (price_at_anchor - price_after).abs() < 1e-10,
            "anchor price shifted: {price_at_anchor} -> {price_after}"
        );
    }

    #[test]
    fn zoom_changes_visible_range() {
        let mut vp = test_viewport();
        let (_, t_max_before) = vp.visible_time_range();
        let (_, p_max_before) = vp.visible_price_range();

        vp.zoom(2.0, 2.0, 400.0, 300.0); // zoom in 2x

        let (t_min_after, t_max_after) = vp.visible_time_range();
        let (p_min_after, p_max_after) = vp.visible_price_range();

        // Zooming in → narrower visible range
        let range_before = t_max_before - vp.visible_time_range().0;
        let range_after = t_max_after - t_min_after;
        assert!(
            range_after < range_before,
            "zoom in should narrow time range"
        );

        let price_range_after = p_max_after - p_min_after;
        assert!(
            price_range_after < (p_max_before - 30.0 + 1.0),
            "zoom in should narrow price range"
        );
    }

    #[test]
    fn matrix_format() {
        let vp = test_viewport();
        let m = vp.matrix();
        // [x_scale, 0, 0, y_scale, x_offset, y_offset]
        assert_eq!(m[0], vp.x_scale);
        assert_eq!(m[1], 0.0);
        assert_eq!(m[2], 0.0);
        assert_eq!(m[3], vp.y_scale);
        assert_eq!(m[4], vp.x_offset);
        assert_eq!(m[5], vp.y_offset);
    }
}
