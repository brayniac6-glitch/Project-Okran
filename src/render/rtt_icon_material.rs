//! Kenshi's item icon materials (data/materials/forward/rtticons.material, rtticons.hlsl): the
//! RTTIcons_Base / RTTIcons_Coloured / RTTIcons_DXT5N materials that rttIcons (F046423) puts on an
//! item drawn to its icon. One light, `lightDirection` (0, 0, 1) (the material's default: no code
//! sets it), white, through CalcPunctualLight with a specular colour of 0.4 and the gloss
//! `glossMult` x the diffuse map's alpha; no ambient. See kenshi_rtt_icon.wgsl.
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

#[derive(Debug, Clone, Copy, ShaderType)]
pub struct RttIconParams {
    /// colour1 / colour2 (the item's colour, setAsARGB of its "color 1" / "color 2"); the
    /// material's defaults are float3 1 1 1 (alpha 0)
    pub colour1: Vec4,
    pub colour2: Vec4,
    /// x glossMult (the material record's "specular mult"), y threshold ("alpha threshold" /
    /// 255), z 1 for RTTIcons_DXT5N (DXT5NORMAL, no TRANSPARENCY), w unused
    pub gloss: Vec4,
    /// xyz: the icon scene's origin (the shader's world positions are its own scene's; each
    /// icon here is drawn in a place of its own)
    pub origin: Vec4,
}

impl Default for RttIconParams {
    fn default() -> Self {
        Self { colour1: Vec4::new(1.0, 1.0, 1.0, 0.0), colour2: Vec4::new(1.0, 1.0, 1.0, 0.0), gloss: Vec4::new(1.0, 0.5, 0.0, 0.0), origin: Vec4::ZERO }
    }
}

/// An item icon's material: diffuseMap (the material record's "texture map"), normalMap ("normal
/// map", else flat.dds), colourMap ("color map" with an item colour, else blask.dds).
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct RttIconMaterial {
    #[uniform(0)]
    pub params: RttIconParams,
    #[texture(1)]
    #[sampler(2)]
    pub diffuse: Option<Handle<Image>>,
    #[texture(3)]
    #[sampler(4)]
    pub normal: Handle<Image>,
    #[texture(5)]
    #[sampler(6)]
    pub colour: Handle<Image>,
    /// cubeMap: (assumption) mp_irradiance.dds in place of the missing cloudy_noon.jpg (see
    /// kenshi_rtt_icon.wgsl)
    #[texture(7, dimension = "cube")]
    #[sampler(8)]
    pub cube: Handle<Image>,
}

impl Material for RttIconMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://kenshi_render/render/kenshi_rtt_icon.wgsl".into()
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }
}

/// flat.dds's texel (a tangent-space normal straight out, alpha 1): the normal map's default.
pub fn flat_normal() -> Image {
    texel([128, 128, 255, 255])
}

/// The colour map's default, "blask.dds", is not in the install: Ogre's D3D11 render system
/// leaves its slot with what earlier draws bound. (assumption) 0, no colouring: the clothes drawn
/// so match the icons Kenshi drew itself (data/icons).
pub fn no_colour() -> Image {
    texel([0, 0, 0, 0])
}

fn texel(v: [u8; 4]) -> Image {
    Image::new_fill(
        bevy::render::render_resource::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        bevy::render::render_resource::TextureDimension::D2,
        &v,
        bevy::render::render_resource::TextureFormat::Rgba8Unorm,
        bevy::asset::RenderAssetUsages::default(),
    )
}
