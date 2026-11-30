use gpui::{Bounds, Pixels, Point, point, px};
use hubble::Point as WorldPoint;

const MIN_ZOOM: f64 = 0.01;
const MAX_ZOOM: f64 = 10.0;
/// Share of the viewport a fitted graph fills.
const FIT_FILL: f64 = 0.92;

/// Maps world units to window pixels: `screen = viewport center + (world − center) · zoom`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    pub(crate) zoom: f64,
    center: WorldPoint,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            zoom: 1.0,
            center: WorldPoint::default(),
        }
    }
}

impl Camera {
    /// Frames the world rectangle `min`–`max` in the viewport, never zooming in past 1.
    pub(crate) fn fitting(min: WorldPoint, max: WorldPoint, viewport: Bounds<Pixels>) -> Self {
        let width = (max.x - min.x).max(1.0);
        let height = (max.y - min.y).max(1.0);
        let zoom = (FIT_FILL * f64::from(viewport.size.width) / width)
            .min(FIT_FILL * f64::from(viewport.size.height) / height)
            .clamp(MIN_ZOOM, 1.0);
        Camera {
            zoom,
            center: WorldPoint {
                x: 0.5 * (min.x + max.x),
                y: 0.5 * (min.y + max.y),
            },
        }
    }

    pub(crate) fn to_screen(self, world: WorldPoint, viewport: Bounds<Pixels>) -> Point<Pixels> {
        let middle = viewport.center();
        point(
            px((f64::from(middle.x) + (world.x - self.center.x) * self.zoom) as f32),
            px((f64::from(middle.y) + (world.y - self.center.y) * self.zoom) as f32),
        )
    }

    pub(crate) fn to_world(self, screen: Point<Pixels>, viewport: Bounds<Pixels>) -> WorldPoint {
        let middle = viewport.center();
        WorldPoint {
            x: self.center.x + f64::from(screen.x - middle.x) / self.zoom,
            y: self.center.y + f64::from(screen.y - middle.y) / self.zoom,
        }
    }

    /// Zooms by `factor` while the world point under `screen` stays put.
    pub(crate) fn zoom_about(
        &mut self,
        screen: Point<Pixels>,
        factor: f64,
        viewport: Bounds<Pixels>,
    ) {
        let anchor = self.to_world(screen, viewport);
        self.zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let middle = viewport.center();
        self.center = WorldPoint {
            x: anchor.x - f64::from(screen.x - middle.x) / self.zoom,
            y: anchor.y - f64::from(screen.y - middle.y) / self.zoom,
        };
    }

    /// Moves the view with the pointer by `delta` screen pixels.
    pub(crate) fn pan(&mut self, delta: Point<Pixels>) {
        self.center.x -= f64::from(delta.x) / self.zoom;
        self.center.y -= f64::from(delta.y) / self.zoom;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    fn viewport() -> Bounds<Pixels> {
        Bounds::new(point(px(100.0), px(50.0)), size(px(800.0), px(600.0)))
    }

    #[test]
    fn screen_and_world_round_trip() {
        let camera = Camera {
            zoom: 0.5,
            center: WorldPoint { x: 40.0, y: -20.0 },
        };
        let world = WorldPoint { x: 130.0, y: 70.0 };
        let back = camera.to_world(camera.to_screen(world, viewport()), viewport());
        assert!((back.x - world.x).abs() < 1e-3 && (back.y - world.y).abs() < 1e-3);
    }

    #[test]
    fn zooming_keeps_the_pointer_anchored() {
        let mut camera = Camera::default();
        let pointer = point(px(300.0), px(200.0));
        let before = camera.to_world(pointer, viewport());
        camera.zoom_about(pointer, 1.1, viewport());
        let after = camera.to_world(pointer, viewport());
        assert!((before.x - after.x).abs() < 1e-3 && (before.y - after.y).abs() < 1e-3);
    }

    #[test]
    fn fitting_never_zooms_in_past_one() {
        let small = Camera::fitting(
            WorldPoint { x: -5.0, y: -5.0 },
            WorldPoint { x: 5.0, y: 5.0 },
            viewport(),
        );
        assert_eq!(small.zoom, 1.0);
        let large = Camera::fitting(
            WorldPoint { x: 0.0, y: 0.0 },
            WorldPoint {
                x: 8000.0,
                y: 1000.0,
            },
            viewport(),
        );
        assert!((large.zoom - FIT_FILL * 800.0 / 8000.0).abs() < 1e-9);
    }
}
