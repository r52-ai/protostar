// SPDX-License-Identifier: MIT OR Apache-2.0
//! One colour transform: run on the CPU for references, tests and probes, or
//! given to the engine as WGSL with the resources it binds.

use ocio::gpu::wgsl::{WgslTextureBinding, WgslTextureFormat};
use ocio::gpu::{GpuShaderCreator, GpuShaderDesc};
use ocio::{CpuProcessor, GpuLanguage, Processor};

use crate::{ColourError, Result};

/// A transform made by [`crate::Colour`]. Alpha passes through.
pub struct Transform {
    processor: Processor,
    cpu: CpuProcessor,
}

impl std::fmt::Debug for Transform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transform").field("no_op", &self.is_no_op()).finish_non_exhaustive()
    }
}

impl Transform {
    pub(crate) fn new(processor: Processor) -> Self {
        let cpu = processor.default_cpu_processor();
        Self { processor, cpu }
    }

    /// True when the transform changes nothing, so a node can pass its input
    /// straight through.
    #[must_use]
    pub fn is_no_op(&self) -> bool {
        self.processor.is_no_op()
    }

    /// An identity of the transform's maths, the same for two transforms
    /// that compute the same thing, for caching.
    #[must_use]
    pub fn cache_id(&self) -> String {
        self.processor.cache_id()
    }

    /// One pixel, in place.
    pub fn apply_rgba(&self, pixel: &mut [f32; 4]) {
        self.cpu.apply_rgba(pixel);
    }

    /// Packed RGBA pixels, in place.
    ///
    /// # Panics
    /// When the length isn't a multiple of four.
    pub fn apply_rgba_slice(&self, pixels: &mut [f32]) {
        assert!(pixels.len().is_multiple_of(4), "RGBA pixels come in fours");
        self.cpu.apply_rgba_slice(pixels);
    }

    /// The transform as a WGSL function, `fn <function>(c: vec4<f32>) ->
    /// vec4<f32>`, with its resources in bind group `group`: the uniform
    /// buffer at binding 0 and the LUT textures from binding 1. Names are
    /// prefixed with `function` so several transforms can share a module.
    pub fn wgsl(&self, function: &str, group: u32) -> Result<Wgsl> {
        let gpu = self.processor.default_gpu_processor()?;
        let mut desc = GpuShaderDesc::new();
        desc.set_language(GpuLanguage::Wgsl);
        desc.set_function_name(function);
        desc.set_resource_prefix(function);
        desc.set_descriptor_set_index(group, 1)?;
        gpu.extract_gpu_shader_info(&mut desc)?;
        let bindings =
            desc.wgsl_bindings().ok_or_else(|| ColourError("the ocio crate gave no WGSL bindings".into()))?.clone();
        let uniforms = if bindings.uniform_buffer_size == 0 { Vec::new() } else { bindings.uniform_buffer(&desc)? };
        let mut luts = Vec::new();
        for i in 0..desc.num_textures() {
            let name = &desc.texture(i)?.texture_name;
            luts.push(lut(&bindings.textures, name, desc.texture_values(i)?)?);
        }
        for i in 0..desc.num_3d_textures() {
            let name = &desc.texture_3d(i)?.texture_name;
            luts.push(lut(&bindings.textures, name, desc.texture_3d_values(i)?)?);
        }
        Ok(Wgsl {
            text: desc.shader_text().to_owned(),
            function: function.to_owned(),
            group,
            uniform_binding: bindings.uniform_binding,
            uniforms,
            luts,
        })
    }
}

fn lut(bindings: &[WgslTextureBinding], name: &str, values: &[f32]) -> Result<Lut> {
    let b = bindings
        .iter()
        .find(|b| b.texture_name == name)
        .ok_or_else(|| ColourError(format!("no WGSL binding for the LUT {name}")))?;
    Ok(Lut {
        binding: b.binding,
        dimensions: b.dimensions,
        size: [b.width, b.height, b.depth],
        rgba: b.format == WgslTextureFormat::Rgba32Float,
        bytes: b.texel_data(values)?,
    })
}

/// A transform's WGSL and what it binds, ready for the engine to upload.
#[derive(Clone, Debug, PartialEq)]
pub struct Wgsl {
    /// Declarations and the function, to paste into a module.
    pub text: String,
    pub function: String,
    pub group: u32,
    /// `None` when there are no uniforms.
    pub uniform_binding: Option<u32>,
    /// The uniform buffer's starting contents.
    pub uniforms: Vec<u8>,
    pub luts: Vec<Lut>,
}

/// A LUT texture of a [`Wgsl`] transform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lut {
    pub binding: u32,
    /// 1, 2 or 3.
    pub dimensions: u32,
    /// Width, height and depth in texels.
    pub size: [u32; 3],
    /// `Rgba32Float` when true, `R32Float` otherwise.
    pub rgba: bool,
    /// Little-endian texels, rows of `size[0]`.
    pub bytes: Vec<u8>,
}
