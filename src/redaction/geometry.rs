//! Coordinates are expressed in ten-thousandths of the display-oriented frame.
const SCALE: u64 = 10_000;

/// Pixel bounds for a mask along one axis, with an exclusive upper edge.
pub fn mask_interval(size: u32, start: u16, end: u16) -> Option<(u32, u32)> {
    if size == 0 || start >= end || u64::from(end) > SCALE {
        return None;
    }
    let size = u64::from(size);
    Some((
        (size * u64::from(start) / SCALE) as u32,
        (size * u64::from(end)).div_ceil(SCALE) as u32,
    ))
}

/// Return output width, first retained row and output height.
pub fn crop_rows(
    width: u32,
    height: u32,
    top: u16,
    bottom: u16,
    even: bool,
) -> Option<(u32, u32, u32)> {
    if u64::from(top) + u64::from(bottom) >= SCALE {
        return None;
    }
    let removed = |fraction| (u64::from(height) * u64::from(fraction)).div_ceil(SCALE) as u32;
    let step = if even { 2 } else { 1 };
    let first = removed(top).div_ceil(step).checked_mul(step)?;
    let width = width / step * step;
    let height = height.checked_sub(removed(bottom))?.checked_sub(first)? / step * step;
    (width > 0 && height > 0).then_some((width, first, height))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crop_is_inward_and_mask_is_outward_on_odd_frames() {
        assert_eq!(crop_rows(101, 99, 1000, 1000, true), Some((100, 10, 78)));
        assert_eq!(mask_interval(101, 2500, 7500), Some((25, 76)));
        assert_eq!(crop_rows(101, 1, 0, 0, true), None);
    }
}
