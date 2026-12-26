@group(0) @binding(0) var scene_texture: texture_2d<f32>;
@group(0) @binding(1) var scene_sampler: sampler;
@group(0) @binding(2) var mask_texture: texture_2d<f32>;

struct VertexInput {
    @location(0) position: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) local_position: vec2<f32>,
    @location(3) shape_data: vec2<f32>,
    @location(4) uv: vec2<f32>,
    @location(5) mask_data: vec2<f32>,
    @location(6) clip_rect: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) local_position: vec2<f32>,
    @location(2) shape_data: vec2<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) mask_data: vec2<f32>,
    @location(5) clip_rect: vec4<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.position = vec4<f32>(input.position, 0.0, 1.0);
    output.color = input.color;
    output.local_position = input.local_position;
    output.shape_data = input.shape_data;
    output.uv = input.uv;
    output.mask_data = input.mask_data;
    output.clip_rect = input.clip_rect;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let p = abs(input.local_position);
    let shape_type = input.shape_data.x;
    if shape_type > 0.5 && shape_type < 1.5 {
        if dot(input.local_position, input.local_position) > 1.0 {
            discard;
        }
    } else if shape_type >= 1.5 {
        let radius = clamp(input.shape_data.y, 0.0, 1.0);
        let q = p - vec2<f32>(1.0 - radius, 1.0 - radius);
        let outside = max(q, vec2<f32>(0.0, 0.0));
        let signed_distance = length(outside) + min(max(q.x, q.y), 0.0) - radius;
        if signed_distance > 0.0 {
            discard;
        }
    }

    let local_uv = input.local_position * 0.5 + vec2<f32>(0.5, 0.5);
    if local_uv.x < input.clip_rect.x || local_uv.y < input.clip_rect.y ||
       local_uv.x > input.clip_rect.z || local_uv.y > input.clip_rect.w {
        discard;
    }

    let texel = textureSample(scene_texture, scene_sampler, input.uv);
    let mask_sample = textureSample(mask_texture, scene_sampler, local_uv);
    var mask_value = mask_sample.a;
    if input.mask_data.x > 0.5 && input.mask_data.x < 1.5 {
        mask_value = dot(mask_sample.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    } else if input.mask_data.x >= 1.5 {
        mask_value = mask_sample.r;
    }
    if input.mask_data.y > 0.5 {
        mask_value = 1.0 - mask_value;
    }

    let alpha = clamp(input.color.a * texel.a * mask_value, 0.0, 1.0);
    let straight_rgb = input.color.rgb * texel.rgb;
    // Premultiplied source is required for the GPU blend-state equations.
    return vec4<f32>(straight_rgb * alpha, alpha);
}
