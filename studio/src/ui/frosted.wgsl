// The camera is already rendered. Blur only the rounded surface region; UI text stays sharp.
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};
struct Backdrop { rect: vec4<f32>, style: vec4<f32> };
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;
@group(0) @binding(2) var<uniform> backdrop: Backdrop;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let dimensions = vec2<f32>(textureDimensions(source));
    let uv = in.position.xy / dimensions;
    let center = (backdrop.rect.xy + backdrop.rect.zw) * 0.5;
    let half_size = (backdrop.rect.zw - backdrop.rect.xy) * 0.5;
    let q = abs(in.position.xy - center) - half_size + backdrop.style.y;
    let edge = length(max(q, vec2<f32>(0.))) + min(max(q.x,q.y),0.) - backdrop.style.y;
    if edge >= 0. { return textureSampleLevel(source,source_sampler,uv,0.); }
    var result = vec4<f32>(0.);
    var total = 0.;
    for (var y = -3; y <= 3; y += 1) {
        for (var x = -3; x <= 3; x += 1) {
            let p = vec2<f32>(f32(x),f32(y));
            let weight = exp(-dot(p,p) / 5.);
            result += textureSampleLevel(source,source_sampler,uv + p * backdrop.style.x / dimensions,0.) * weight;
            total += weight;
        }
    }
    return result / total;
}
