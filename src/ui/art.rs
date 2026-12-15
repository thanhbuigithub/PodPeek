//! Vector illustrations, drawn from scratch. Each one is drawn at the origin in its own frame.

use super::canvas::{Canvas, Color, Paint, Rect, Shape, Step, Stop};

pub const EARBUD: (f32, f32) = (60.0, 120.0);
pub const CASE: (f32, f32) = (150.0, 116.0);
pub const HEADPHONES: (f32, f32) = (140.0, 140.0);

type Direction = ((f32, f32), (f32, f32));
const DIAGONAL: Direction = ((0.0, 0.0), (1.0, 1.0));
const DOWN: Direction = ((0.0, 0.0), (0.0, 1.0));
const ACROSS: Direction = ((0.0, 0.0), (1.0, 0.0));

/// The right earbud. The left one is this, mirrored.
pub fn earbud(c: &mut Canvas) {
    let outline = Color(0x26000000);

    let tip = Shape::Ellipse { x: 14.0, y: 28.0, rx: 12.0, ry: 14.0 };
    let silicone = [(0.0, Color(0xFFECECEF)), (1.0, Color(0xFFBDBDC4))];
    c.fill(tip, linear(Rect::new(2.0, 14.0, 24.0, 28.0), DIAGONAL, &silicone));

    let stem_area = Rect::new(35.0, 30.0, 17.0, 84.0);
    let stem = Shape::rounded(stem_area, 8.5);
    let shine = [(0.0, Color(0xFFD6D6DB)), (0.45, Color(0xFFFFFFFF)), (1.0, Color(0xFFCACAD0))];
    c.fill(stem, linear(stem_area, ACROSS, &shine));
    c.stroke(stem, outline, 0.6);
    c.fill(Shape::Ellipse { x: 43.5, y: 110.5, rx: 5.6, ry: 2.3 }, Color(0xFF9C9CA3));

    let head = Shape::Ellipse { x: 33.0, y: 26.0, rx: 22.0, ry: 21.0 };
    let glossy = Paint::Radial {
        area: Rect::new(11.0, 5.0, 44.0, 42.0),
        center: (0.45, 0.4),
        origin: (0.38, 0.28),
        radius: 0.72,
        stops: &[(0.0, Color(0xFFFFFFFF)), (0.5, Color(0xFFF4F4F7)), (1.0, Color(0xFFCFCFD6))],
    };
    c.fill(head, glossy);
    c.stroke(head, outline, 0.6);

    c.fill(Shape::Ellipse { x: 43.0, y: 16.0, rx: 3.6, ry: 2.6 }, Color(0xFF4A4A50));
    c.fill(Shape::Ellipse { x: 22.0, y: 34.0, rx: 2.2, ry: 3.8 }, Color(0xFF5A5A60));
}

pub fn case(c: &mut Canvas) {
    let body_area = Rect::new(1.0, 1.0, 148.0, 114.0);
    let body = Shape::rounded(body_area, 38.0);
    let white = [(0.0, Color(0xFFFFFFFF)), (0.45, Color(0xFFF5F5F7)), (1.0, Color(0xFFD7D7DC))];
    c.fill(body, linear(body_area, DOWN, &white));
    c.stroke(body, Color(0x2A000000), 0.8);

    let lid_area = Rect::new(10.0, 4.0, 130.0, 30.0);
    let shine = [(0.0, Color(0xC0FFFFFF)), (1.0, Color(0x00FFFFFF))];
    c.fill(Shape::Rounded { rect: lid_area, rx: 26.0, ry: 20.0 }, linear(lid_area, DOWN, &shine));

    c.stroke(Shape::Path(&[Step::Move(3.0, 38.0), Step::Line(147.0, 38.0)]), Color(0x30000000), 1.1);
    c.stroke(Shape::Path(&[Step::Move(4.0, 39.2), Step::Line(146.0, 39.2)]), Color(0x90FFFFFF), 0.8);
    c.fill(Shape::circle(75.0, 64.0, 2.6), Color(0xFF34C759));
}

pub fn headphones(c: &mut Canvas) {
    let band = [Step::Move(22.0, 74.0), Step::Curve([22.0, 14.0, 118.0, 14.0, 118.0, 74.0])];
    c.stroke(Shape::Path(&band), Color(0xFFD1D1D6), 9.0);
    let inner_band = [Step::Move(32.0, 70.0), Step::Curve([34.0, 30.0, 106.0, 30.0, 108.0, 70.0])];
    c.stroke(Shape::Path(&inner_band), Color(0xFF8E8E93), 5.0);

    for x in [36.0, 92.0] {
        c.fill(Shape::rounded(Rect::new(x, 70.0, 12.0, 54.0), 6.0), Color(0xFF636366));
    }

    let cups = Rect::new(6.0, 64.0, 128.0, 66.0);
    let silver = [(0.0, Color(0xFFF2F2F5)), (1.0, Color(0xFFC4C4CA))];
    for x in [6.0, 100.0] {
        let cup = Shape::rounded(Rect::new(x, 64.0, 34.0, 66.0), 16.0);
        c.fill(cup, linear(cups, DIAGONAL, &silver));
        c.stroke(cup, Color(0x2A000000), 0.8);
    }
}

fn linear(area: Rect, (from, to): Direction, stops: &[Stop]) -> Paint<'_> {
    Paint::Linear { area, from, to, stops }
}
