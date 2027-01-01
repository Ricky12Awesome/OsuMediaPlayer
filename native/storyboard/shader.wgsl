struct Quad {
    @location(0) corner: vec2f,
    @location(1) across: vec2f,
    @location(2) down: vec2f,
    @location(3) color: vec4f,
}

struct Corner {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;

@vertex
fn vertex(@builtin(vertex_index) index: u32, quad: Quad) -> Corner {
    let uv = vec2f(f32(index & 1u), f32(index >> 1u));
    let position = quad.corner + uv.x * quad.across + uv.y * quad.down;
    return Corner(vec4f(position, 0.0, 1.0), uv, quad.color);
}

// Everything is premultiplied. Without alpha, a color adds to what is behind it.
@fragment
fn fragment(corner: Corner) -> @location(0) vec4f {
    return textureSample(image, smooth_sampler, corner.uv) * corner.color;
}
