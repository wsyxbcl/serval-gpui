use super::{Draw, Picture};
use gpui_kit::{Bounds, Pixels, Point, point, px};

pub(super) fn percentages(picture: Picture) -> String {
    let percent = |v: u16| (f64::from(v) / 100.).to_string();
    match picture {
        Picture::Unchanged => String::new(),
        Picture::Crop { top, bottom } => [top, bottom].map(percent).join(", "),
        Picture::Mask {
            left,
            top,
            right,
            bottom,
        } => [left, top, right, bottom].map(percent).join(", "),
    }
}

pub(super) fn parse_region(text: &str) -> Option<Picture> {
    let values: Vec<u16> = text
        .replace('，', ",")
        .split(',')
        .map(|s| {
            let v = s.trim().trim_end_matches('%').parse::<f64>().ok()?;
            (0.0..=100.0)
                .contains(&v)
                .then(|| (v * 100.).round() as u16)
        })
        .collect::<Option<_>>()?;
    match values.as_slice() {
        [0, 0] => Some(Picture::Unchanged),
        [top, bottom] if u32::from(*top) + u32::from(*bottom) < 10000 => Some(Picture::Crop {
            top: *top,
            bottom: *bottom,
        }),
        [left, top, right, bottom] if left < right && top < bottom => Some(Picture::Mask {
            left: *left,
            top: *top,
            right: *right,
            bottom: *bottom,
        }),
        _ => None,
    }
}

pub(super) fn clamp_point(bounds: Bounds<Pixels>, p: Point<Pixels>) -> Point<Pixels> {
    point(
        p.x.clamp(bounds.left(), bounds.right()),
        p.y.clamp(bounds.top(), bounds.bottom()),
    )
}

// Only snap the outside edges. Snapping both ends to the nearest border
// would erase a narrow strip next to that border.
pub(super) fn mask_bounds(
    area: Bounds<Pixels>,
    a: Point<Pixels>,
    b: Point<Pixels>,
) -> Option<Bounds<Pixels>> {
    let a = clamp_point(area, a);
    let b = clamp_point(area, b);
    if a.x == b.x || a.y == b.y {
        return None;
    }
    let snap = px(3.);
    let mut start = point(a.x.min(b.x), a.y.min(b.y));
    let mut end = point(a.x.max(b.x), a.y.max(b.y));
    if start.x - area.left() <= snap {
        start.x = area.left();
    }
    if start.y - area.top() <= snap {
        start.y = area.top();
    }
    if area.right() - end.x <= snap {
        end.x = area.right();
    }
    if area.bottom() - end.y <= snap {
        end.y = area.bottom();
    }
    Some(Bounds::from_corners(start, end))
}

pub(super) fn selection(
    draw: Draw,
    current: Picture,
    area: Bounds<Pixels>,
    start: Point<Pixels>,
    end: Point<Pixels>,
) -> Option<Picture> {
    // Use the actual end points. A fractional letterbox offset can otherwise
    // turn the right or bottom edge into 10001 after rounding outwards.
    let x = |p: Pixels| (p - area.left()) / (area.right() - area.left()) * 10000.;
    let y = |p: Pixels| (p - area.top()) / (area.bottom() - area.top()) * 10000.;
    if draw == Draw::Mask {
        let rect = mask_bounds(area, start, end)?;
        return Some(Picture::Mask {
            left: x(rect.left()).floor() as u16,
            top: y(rect.top()).floor() as u16,
            right: x(rect.right()).ceil() as u16,
            bottom: y(rect.bottom()).ceil() as u16,
        });
    }

    let (mut top, mut bottom) = match current {
        Picture::Crop { top, bottom } => (top, bottom),
        _ => (0, 0),
    };
    let boundary = y(clamp_point(area, end).y).round() as u16;
    if draw == Draw::Top {
        top = boundary;
    } else {
        bottom = 10000 - boundary;
    }
    match top + bottom {
        0 => Some(Picture::Unchanged),
        1..10000 => Some(Picture::Crop { top, bottom }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::size;

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn tiny_reverse_drag_snaps_outward_and_survives_numeric_editing() {
        let area = Bounds::new(at(10., 20.), size(px(200.), px(100.)));
        let mask = |a, b| selection(Draw::Mask, Picture::Unchanged, area, a, b);
        let rule = mask(at(209., 119.), at(208., 118.)).unwrap();
        assert_eq!(
            rule,
            Picture::Mask {
                left: 9900,
                top: 9800,
                right: 10000,
                bottom: 10000
            }
        );
        assert_eq!(parse_region(&percentages(rule)), Some(rule));
        assert_eq!(
            mask(at(11., 21.), at(-1., -1.)),
            Some(Picture::Mask {
                left: 0,
                top: 0,
                right: 50,
                bottom: 100
            })
        );
        assert_eq!(mask(at(11., 21.), at(11., 21.)), None);
    }

    #[test]
    fn a_second_crop_preserves_the_first_and_cannot_cross_it() {
        let area = Bounds::new(at(0., 0.), size(px(100.), px(100.)));
        let crop = |mode, rule, y| selection(mode, rule, area, at(5., y), at(5., y));
        let first = crop(Draw::Bottom, Picture::Unchanged, 95.).unwrap();
        assert_eq!(crop(Draw::Top, first, 3.), parse_region("3, 5"));
        assert_eq!(crop(Draw::Top, first, 95.), None);
    }
}
