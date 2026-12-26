//! Line charts with a soft fill.

use gpui::{Bounds, IntoElement, PathBuilder, Pixels, Styled, Window, canvas, linear_color_stop, linear_gradient, point, px};

use crate::theme;

/// Points as fractions of the chart: `x` from left to right, `y` from the bottom to the top.
pub type Points = Vec<(f32, f32)>;

pub fn chart(points: Points, color: u32, width: f32) -> impl IntoElement + Styled {
    canvas(|_, _, _| (), move |bounds, _, window, _| paint(&points, color, width, bounds, window))
}

fn paint(points: &Points, color: u32, width: f32, bounds: Bounds<Pixels>, window: &mut Window) {
    if points.len() < 2 {
        return;
    }
    let at = |&(x, y): &(f32, f32)| {
        // Keep the whole stroke inside, so a flat line at 0 or 100 % stays visible.
        let height = bounds.size.height - px(width);
        point(bounds.left() + bounds.size.width * x, bounds.bottom() - px(width / 2.0) - height * y.clamp(0.0, 1.0))
    };
    let mut fill = PathBuilder::fill();
    fill.move_to(point(at(&points[0]).x, bounds.bottom()));
    points.iter().for_each(|p| fill.line_to(at(p)));
    fill.line_to(point(at(&points[points.len() - 1]).x, bounds.bottom()));
    fill.close();
    if let Ok(path) = fill.build() {
        let fade = linear_gradient(180., linear_color_stop(theme::alpha(color, 0.34), 0.), linear_color_stop(theme::alpha(color, 0.), 1.));
        window.paint_path(path, fade);
    }
    let mut line = PathBuilder::stroke(px(width));
    line.move_to(at(&points[0]));
    points[1..].iter().for_each(|p| line.line_to(at(p)));
    if let Ok(path) = line.build() {
        window.paint_path(path, theme::alpha(color, 1.0));
    }
}
