// Shape helpers every pipeline shares, put before its own shader: the
// distance to a rounded box, a pixel's coverage across an edge, and the
// rounded clip ([`Frame::clipped_rounded`]) every kind of draw is cut by.

// The signed distance from `p` to the edge of a box centered at the origin
// with half size `half` and corners rounded by `radius`: negative inside.
fn rounded_box_distance(p: vec2<f32>, half: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - (half - vec2<f32>(radius));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

// How much of the pixel at `distance` from an edge is inside it: a pixel
// wide ramp when `soft`, all or nothing at the pixel's center otherwise.
fn coverage(distance: f32, soft: bool) -> f32 {
    if soft {
        return clamp(0.5 - distance, 0.0, 1.0);
    }
    return select(0.0, 1.0, distance <= 0.0);
}

// How much of the pixel at window position `p` lies inside the area `area`
// with its corners rounded by `radius`, antialiased along the curve: all of
// it when `radius` is 0, for a draw in no rounded clip.
fn round_clip_coverage(p: vec2<f32>, area: vec4<f32>, radius: f32) -> f32 {
    if radius <= 0.0 {
        return 1.0;
    }
    let half = area.zw * 0.5;
    let rounding = min(radius, min(half.x, half.y));
    return coverage(rounded_box_distance(p - (area.xy + half), half, rounding), true);
}
