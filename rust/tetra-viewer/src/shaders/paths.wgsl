// The drawing paths of Faz 3 with perfect labels (T3.2a; docs/mimari/hiz-payi.md). Only the camera's projection is
// done here (K6): the positions come in display coordinates and the colour of a triangle is its facet's id, written as
// it is. The count of the layers drawn on a pixel is added up by blending.

struct Camera {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;

struct Id {
    @builtin(position) clip: vec4<f32>,
    @location(0) id: vec4<f32>,
};

@vertex
fn vs_id(@location(0) position: vec3<f32>, @location(1) id: vec4<f32>) -> Id {
    var out: Id;
    out.clip = camera.view_proj * vec4<f32>(position, 1.0);
    out.id = id;
    return out;
}

@fragment
fn fs_id(in: Id) -> @location(0) vec4<f32> {
    return in.id;
}

// One layer on a pixel: added to what the pixel holds (one step of an 8-bit channel).
@fragment
fn fs_count(in: Id) -> @location(0) vec4<f32> {
    return vec4<f32>(1.0 / 255.0, 0.0, 0.0, 0.0);
}
