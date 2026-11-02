// Kenshi's item icon shader (data/materials/forward/rtticons.hlsl main_ps, with
// deferred/objects.hlsl main_vs's outputs: the world normal, tangent and binormal, the world
// position and the camera's direction in the world). The defines: RTTIcons_Base TRANSPARENCY,
// REFLECTION; RTTIcons_Coloured those and COLOURING (the mesh's vertex colours); RTTIcons_DXT5N
// REFLECTION, DXT5NORMAL (params.gloss.z).
//
// REFLECTION samples the material's cube, cloudy_noon.jpg, which is not in the install (nor
// blask.dds, the colour map before it). Ogre's D3D11 render system (_setTexture: a unit with no
// texture is unused and the units in use end before it; the draw binds only those) leaves both
// slots with what earlier draws bound. (assumption) The cube here is mp_irradiance.dds: of the
// cubes and constants tried it is the closest to the icons Kenshi drew itself (data/icons): mean
// difference 8.8 against 16.5 for black (scratchpad rnd4_score.py).
//
// The colour is written as is (Ogre's icon texture has no sRGB): here into an sRGB target, so it
// is given decoded and stored as the shader made it.

#import bevy_pbr::forward_io::VertexOutput
#import kenshi::lighting::punctual

struct RttIconParams {
    colour1: vec4<f32>,
    colour2: vec4<f32>,
    gloss: vec4<f32>,
    origin: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> p: RttIconParams;
@group(#{MATERIAL_BIND_GROUP}) @binding(1) var base_map: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(2) var base_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(3) var base_normal: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(4) var normal_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(5) var base_colour: texture_2d<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(6) var colour_sampler: sampler;
@group(#{MATERIAL_BIND_GROUP}) @binding(7) var cube_map: texture_cube<f32>;
@group(#{MATERIAL_BIND_GROUP}) @binding(8) var cube_sampler: sampler;

// the texture units' mipmap_bias -.5
const MAP_BIAS: f32 = -0.5;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let dxt5n = p.gloss.z > 0.5;

    // Diffuse colour
    var diffuse = textureSampleBias(base_map, base_sampler, uv, MAP_BIAS);
#ifdef VERTEX_COLORS
    if (!dxt5n) {
        diffuse = vec4<f32>(diffuse.rgb * in.color.rgb, diffuse.a);
    }
#endif

    // Calculate world normal
    var normal = normalize(in.world_normal);
    let normal_tex = textureSampleBias(base_normal, normal_sampler, uv, MAP_BIAS);
    var nt: vec3<f32>;
    if (dxt5n) {
        let xy = normal_tex.wy * 2.0 - 1.0;
        nt = vec3<f32>(xy, sqrt(max(0.0, 1.0 - dot(xy, xy))));
    } else {
        nt = normal_tex.rgb * 2.0 - 1.0;
    }
#ifdef VERTEX_TANGENTS
    let t = normalize(in.world_tangent.xyz);
    let b = normalize(cross(in.world_tangent.xyz, in.world_normal) * in.world_tangent.w);
    normal = normalize(nt.x * t + nt.y * b + nt.z * normal);
#endif

    // Colourisation
    let colour_map = textureSampleBias(base_colour, colour_sampler, uv, MAP_BIAS);
    let intensity = (diffuse.r + diffuse.g + diffuse.b) / 3.0;
    let m1 = mix(intensity, 1.0, p.colour1.a);
    let m2 = mix(intensity, 1.0, p.colour2.a);
    var rgb = mix(diffuse.rgb, p.colour1.rgb * m1, colour_map.r);
    rgb = mix(rgb, p.colour2.rgb * m2, colour_map.g);

    // Alpha (TRANSPARENCY: not RTTIcons_DXT5N)
    if (!dxt5n && normal_tex.a - p.gloss.y < 0.0) {
        discard;
    }

    // Reflection: the cube at -reflect(-cameraDir, normal); cameraDir is the camera's direction
    // (Object_VP's view_direction, turned by the world matrix): (0, 0, -1)
    let gloss_mult = p.gloss.x;
    let reflect_dir = reflect(vec3<f32>(0.0, 0.0, 1.0), normal);
    let reflected = textureSample(cube_map, cube_sampler, -reflect_dir).rgb;
    rgb = mix(rgb, reflected, pow(gloss_mult * diffuse.a, 2.0));

    // Renames
    let albedo = rgb;
    let n = -normal;
    let light = -vec3<f32>(0.0, 0.0, 1.0);
    let view = -normalize(in.world_position.xyz - p.origin.xyz);
    let gloss = gloss_mult * diffuse.a;
    let ld = punctual(n, light, view, gloss, vec3<f32>(0.4), vec3<f32>(1.0), 0.0);
    let colour = ld.specular + ld.diffuse * albedo;
    return vec4<f32>(srgb_to_linear(clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0))), 1.0);
}
