//! Glass panels. Added by Argentum, not part of the upstream crate.
//!
//! A quad whose gradient angle has been turned by at least [`KIND`] degrees is glass.
//! What was drawn under it is copied, blurred and bent before the quad is filled. Any
//! other renderer reduces the angle and draws the same quad as a translucent gradient.

use std::slice;

use anyhow::{Context, Result};
use gpui::Quad;
use windows::Win32::Graphics::{
    Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
    Direct3D11::{
        D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC,
        D3D11_BLEND_INV_SRC1_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BOX,
        D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT,
        ID3D11BlendState, ID3D11Buffer, ID3D11DepthStencilState, ID3D11DepthStencilView,
        ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader, ID3D11RenderTargetView,
        ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    },
    Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC},
};

use crate::directx_renderer::{
    RENDER_TARGET_FORMAT, create_constant_buffer, create_depth_stencil_state,
    create_fragment_shader, create_vertex_shader, set_pipeline_state,
    shader_resources::{ShaderModule, ShaderStage, shader_bytes},
    update_buffer,
};

/// One kind of glass for each of these many degrees.
const KIND: f32 = 7200.;
/// How often a copy is made half as large. Every step doubles the blur.
const STEPS: usize = 4;

/// Which kind of glass a quad is, or 0.
pub(crate) fn kind(quad: &Quad) -> u32 {
    // The angle is private to GPUI. It is the first number of its type after the
    // solid color, as the shader reads it.
    let angle = angle(quad);
    if angle.is_finite() && angle >= KIND {
        (angle / KIND) as u32
    } else {
        0
    }
}

fn angle(quad: &Quad) -> f32 {
    const _: () = assert!(std::mem::size_of::<gpui::Background>() == BACKGROUND * 4);
    // SAFETY: `Background` is `repr(C)`, has the size that is asserted above, and all of
    // it is plain numbers that the shader reads in the same layout.
    let words: &[u32; BACKGROUND] =
        unsafe { &*(&raw const quad.background).cast::<[u32; BACKGROUND]>() };
    // Only gradients carry an angle.
    if words[0] == 1 { f32::from_bits(words[6]) } else { 0. }
}

/// tag, color space, solid (4), angle, two stops (5 each), padding.
const BACKGROUND: usize = 18;

struct Level {
    target: Option<ID3D11RenderTargetView>,
    view: Option<ID3D11ShaderResourceView>,
    width: u32,
    height: u32,
}

/// Copies of the window at full size and smaller, made at the first glass.
struct Copies {
    full: ID3D11Texture2D,
    full_view: Option<ID3D11ShaderResourceView>,
    levels: Vec<Level>,
    width: u32,
    height: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Params {
    /// Left, top, right and bottom of what is drawn, from 0 to 1.
    area: [f32; 4],
    /// The size of one pixel of what is read.
    texel: [f32; 2],
    kind: u32,
    _pad: u32,
}

pub(crate) struct Glass {
    vertex: ID3D11VertexShader,
    fragment: ID3D11PixelShader,
    step_vertex: ID3D11VertexShader,
    down: ID3D11PixelShader,
    up: ID3D11PixelShader,
    params: Option<ID3D11Buffer>,
    blend: ID3D11BlendState,
    replace: ID3D11BlendState,
    depth: ID3D11DepthStencilState,
    copies: Option<Copies>,
}

/// Where the window is drawn to.
pub(crate) struct Window<'a> {
    pub target: &'a ID3D11Texture2D,
    pub target_view: &'a Option<ID3D11RenderTargetView>,
    pub depth_view: Option<&'a ID3D11DepthStencilView>,
    pub viewport: D3D11_VIEWPORT,
    pub sampler: &'a Option<ID3D11SamplerState>,
}

impl Glass {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let vertex = |module| create_vertex_shader(device, shader_bytes(module, ShaderStage::Vertex)?);
        let fragment =
            |module| create_fragment_shader(device, shader_bytes(module, ShaderStage::Fragment)?);
        Ok(Self {
            vertex: vertex(ShaderModule::Glass)?,
            fragment: fragment(ShaderModule::Glass)?,
            step_vertex: vertex(ShaderModule::GlassDown)?,
            down: fragment(ShaderModule::GlassDown)?,
            up: fragment(ShaderModule::GlassUp)?,
            params: create_constant_buffer::<Params>(device)?,
            blend: blend(device, true)?,
            replace: blend(device, false)?,
            depth: create_depth_stencil_state(
                device,
                windows::Win32::Graphics::Direct3D11::D3D11_DEPTH_WRITE_MASK_ZERO,
            )?,
            copies: None,
        })
    }

    /// Makes the blurred copy of what is under `quad`, then binds the window again.
    pub fn prepare(
        &mut self,
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        window: &Window,
        quad: &Quad,
    ) -> Result<()> {
        let (width, height) = (window.viewport.Width as u32, window.viewport.Height as u32);
        if self
            .copies
            .as_ref()
            .is_none_or(|copies| copies.width != width || copies.height != height)
        {
            self.copies = Some(Copies::new(device, width, height)?);
        }
        let copies = self.copies.as_ref().context("glass copies missing")?;

        // What lies further away does not reach the panel through the blur.
        let reach = (8 << STEPS) as f32;
        let bounds = quad.bounds.intersect(&quad.content_mask.bounds);
        let left = (bounds.origin.x.as_f32() - reach).max(0.);
        let top = (bounds.origin.y.as_f32() - reach).max(0.);
        let right = ((bounds.origin.x + bounds.size.width).as_f32() + reach).min(width as f32);
        let bottom = ((bounds.origin.y + bounds.size.height).as_f32() + reach).min(height as f32);
        if right <= left || bottom <= top {
            return Ok(());
        }
        let from = D3D11_BOX {
            left: left as u32,
            top: top as u32,
            front: 0,
            right: right.ceil() as u32,
            bottom: bottom.ceil() as u32,
            back: 1,
        };
        let area = [
            left / width as f32,
            top / height as f32,
            right / width as f32,
            bottom / height as f32,
        ];
        unsafe {
            context.CopySubresourceRegion(
                &copies.full,
                0,
                from.left,
                from.top,
                0,
                window.target,
                0,
                Some(&from),
            );
            context.VSSetConstantBuffers(2, Some(slice::from_ref(&self.params)));
            context.PSSetConstantBuffers(2, Some(slice::from_ref(&self.params)));
            context.PSSetSamplers(0, Some(slice::from_ref(window.sampler)));
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.VSSetShader(&self.step_vertex, None);
            context.OMSetBlendState(&self.replace, None, 0xFFFF_FFFF);
            context.PSSetShader(&self.down, None);
        }
        let step = |read: &Option<ID3D11ShaderResourceView>, size: (u32, u32), to: &Level| {
            let params = Params {
                area,
                texel: [1. / size.0 as f32, 1. / size.1 as f32],
                ..Params::default()
            };
            update_buffer(
                context,
                self.params.as_ref().context("glass params missing")?,
                &[params],
            )?;
            let viewport = D3D11_VIEWPORT {
                Width: to.width as f32,
                Height: to.height as f32,
                MaxDepth: 1.,
                ..Default::default()
            };
            unsafe {
                context.PSSetShaderResources(4, Some(&[None]));
                context.OMSetRenderTargets(Some(slice::from_ref(&to.target)), None);
                context.RSSetViewports(Some(slice::from_ref(&viewport)));
                context.PSSetShaderResources(4, Some(slice::from_ref(read)));
                context.Draw(4, 0);
            }
            anyhow::Ok(())
        };
        let mut read = (&copies.full_view, (width, height));
        for level in &copies.levels {
            step(read.0, read.1, level)?;
            read = (&level.view, (level.width, level.height));
        }
        unsafe { context.PSSetShader(&self.up, None) };
        for ix in (1..copies.levels.len()).rev() {
            let from = &copies.levels[ix];
            step(&from.view, (from.width, from.height), &copies.levels[ix - 1])?;
        }
        unsafe {
            context.PSSetShaderResources(4, Some(&[None]));
            context.OMSetRenderTargets(
                Some(slice::from_ref(window.target_view)),
                window.depth_view,
            );
            context.RSSetViewports(Some(slice::from_ref(&window.viewport)));
        }
        Ok(())
    }

    /// Fills one quad. `quads` are the quads of the scene, and the first instance is set.
    pub fn draw(
        &self,
        context: &ID3D11DeviceContext,
        window: &Window,
        quads: &Option<ID3D11ShaderResourceView>,
        kind: u32,
    ) -> Result<()> {
        let copies = self.copies.as_ref().context("glass copies missing")?;
        let level = copies.levels.first().context("glass copies missing")?;
        let params = Params {
            texel: [1. / copies.width as f32, 1. / copies.height as f32],
            kind,
            ..Params::default()
        };
        update_buffer(
            context,
            self.params.as_ref().context("glass params missing")?,
            &[params],
        )?;
        set_pipeline_state(
            context,
            slice::from_ref(quads),
            D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            &self.vertex,
            &self.fragment,
            &self.blend,
            &self.depth,
        );
        unsafe {
            context.PSSetSamplers(0, Some(slice::from_ref(window.sampler)));
            context.PSSetConstantBuffers(2, Some(slice::from_ref(&self.params)));
            context
                .PSSetShaderResources(4, Some(&[level.view.clone(), copies.full_view.clone()]));
            context.DrawInstanced(4, 1, 0, 0);
            context.PSSetShaderResources(4, Some(&[None, None]));
        }
        Ok(())
    }
}

impl Copies {
    fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self> {
        let full = texture(device, width, height, RENDER_TARGET_FORMAT, false)?;
        let mut full_view = None;
        unsafe { device.CreateShaderResourceView(&full, None, Some(&mut full_view))? };
        let mut levels = Vec::with_capacity(STEPS);
        for step in 1..=STEPS as u32 {
            let (width, height) = ((width >> step).max(1), (height >> step).max(1));
            // More than eight bits, or a soft blur shows as stripes.
            let made = texture(device, width, height, DXGI_FORMAT_R16G16B16A16_FLOAT, true)?;
            let (mut target, mut view) = (None, None);
            unsafe {
                device.CreateRenderTargetView(&made, None, Some(&mut target))?;
                device.CreateShaderResourceView(&made, None, Some(&mut view))?;
            }
            levels.push(Level {
                target,
                view,
                width,
                height,
            });
        }
        Ok(Self {
            full,
            full_view,
            levels,
            width,
            height,
        })
    }
}

fn texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    drawn_to: bool,
) -> Result<ID3D11Texture2D> {
    let mut bind = D3D11_BIND_SHADER_RESOURCE.0;
    if drawn_to {
        bind |= D3D11_BIND_RENDER_TARGET.0;
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width.max(1),
        Height: height.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut made = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut made))? };
    made.context("creating a glass texture")
}

/// The second color says how much of what is there is replaced, so glass also works in a
/// window that lets the desktop through.
fn blend(device: &ID3D11Device, covers: bool) -> Result<ID3D11BlendState> {
    let mut desc = D3D11_BLEND_DESC::default();
    let target = &mut desc.RenderTarget[0];
    target.BlendEnable = covers.into();
    target.BlendOp = D3D11_BLEND_OP_ADD;
    target.BlendOpAlpha = D3D11_BLEND_OP_ADD;
    target.SrcBlend = D3D11_BLEND_ONE;
    target.SrcBlendAlpha = D3D11_BLEND_ONE;
    target.DestBlend = D3D11_BLEND_INV_SRC1_ALPHA;
    target.DestBlendAlpha = D3D11_BLEND_INV_SRC1_ALPHA;
    target.RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8;
    let mut state = None;
    unsafe { device.CreateBlendState(&desc, Some(&mut state))? };
    state.context("creating a blend state for glass")
}
