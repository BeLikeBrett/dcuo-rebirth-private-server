//! Draws egui's output with the game's own Direct3D 9 device.
use egui::{epaint::Primitive, ClippedPrimitive, ImageData, TextureId, TexturesDelta};
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::Result;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D9::*;

#[repr(C)]
struct Vertex {
    at: [f32; 4],
    color: u32,
    uv: [f32; 2],
}
const FORMAT: u32 = D3DFVF_XYZRHW | D3DFVF_DIFFUSE | D3DFVF_TEX1;

#[derive(Default)]
pub struct Painter {
    textures: HashMap<TextureId, IDirect3DTexture9>,
}

fn argb(c: egui::Color32) -> u32 {
    u32::from_be_bytes([c.a(), c.r(), c.g(), c.b()])
}

impl Painter {
    pub unsafe fn textures(&mut self, device: &IDirect3DDevice9, delta: &TexturesDelta) -> Result<()> {
        for (id, part) in delta.set.iter().flat_map(|(id, parts)| parts.iter().map(move |p| (id, p))) {
            let ImageData::Color(image) = &part.image;
            let [w, h] = image.resolution();
            if part.pos.is_none() || !self.textures.contains_key(id) {
                let mut made = None;
                device.CreateTexture(w as u32, h as u32, 1, 0, D3DFMT_A8R8G8B8, D3DPOOL_MANAGED, &mut made, std::ptr::null_mut())?;
                self.textures.extend(made.map(|t| (*id, t)));
            }
            let Some(texture) = self.textures.get(id) else { continue };
            let [x, y] = part.pos.unwrap_or_default();
            let area = RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 };
            let mut locked = D3DLOCKED_RECT::default();
            texture.LockRect(0, &mut locked, &area, 0)?;
            for (row, pixels) in image.pixels().chunks_exact(w).enumerate() {
                let to = locked.pBits.cast::<u8>().offset(row as isize * locked.Pitch as isize).cast::<u32>();
                for (i, c) in pixels.iter().enumerate() {
                    to.add(i).write_unaligned(argb(*c));
                }
            }
            texture.UnlockRect(0)?;
        }
        Ok(())
    }

    pub fn free(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    pub unsafe fn paint(&self, device: &IDirect3DDevice9, shapes: &[ClippedPrimitive], scale: f32) -> Result<()> {
        let screen = device.GetBackBuffer(0, 0, D3DBACKBUFFER_TYPE_MONO)?;
        let before = device.CreateStateBlock(D3DSBT_ALL)?;
        let (target, depth) = (device.GetRenderTarget(0).ok(), device.GetDepthStencilSurface().ok());
        device.SetRenderTarget(0, &screen)?;
        device.SetDepthStencilSurface(None)?;
        device.BeginScene()?;
        let result = self.shapes(device, shapes, scale);
        device.EndScene()?;
        if let Some(target) = target {
            device.SetRenderTarget(0, &target)?;
        }
        device.SetDepthStencilSurface(depth.as_ref())?;
        before.Apply()?;
        result
    }

    unsafe fn shapes(&self, device: &IDirect3DDevice9, shapes: &[ClippedPrimitive], scale: f32) -> Result<()> {
        device.SetVertexShader(None)?;
        device.SetPixelShader(None)?;
        device.SetFVF(FORMAT)?;
        for (state, value) in [
            (D3DRS_ZENABLE, 0), (D3DRS_ZWRITEENABLE, 0), (D3DRS_LIGHTING, 0), (D3DRS_CULLMODE, D3DCULL_NONE.0), (D3DRS_FOGENABLE, 0),
            (D3DRS_FILLMODE, D3DFILL_SOLID.0), (D3DRS_STENCILENABLE, 0), (D3DRS_ALPHATESTENABLE, 0), (D3DRS_SRGBWRITEENABLE, 0), (D3DRS_COLORWRITEENABLE, 15),
            (D3DRS_ALPHABLENDENABLE, 1), (D3DRS_SEPARATEALPHABLENDENABLE, 0), (D3DRS_BLENDOP, D3DBLENDOP_ADD.0),
            (D3DRS_SRCBLEND, D3DBLEND_ONE.0), (D3DRS_DESTBLEND, D3DBLEND_INVSRCALPHA.0), (D3DRS_SCISSORTESTENABLE, 1),
        ] {
            device.SetRenderState(state, value as u32)?;
        }
        for (state, value) in [
            (D3DTSS_COLOROP, D3DTOP_MODULATE.0 as u32), (D3DTSS_COLORARG1, D3DTA_TEXTURE), (D3DTSS_COLORARG2, D3DTA_DIFFUSE),
            (D3DTSS_ALPHAOP, D3DTOP_MODULATE.0 as u32), (D3DTSS_ALPHAARG1, D3DTA_TEXTURE), (D3DTSS_ALPHAARG2, D3DTA_DIFFUSE),
            (D3DTSS_TEXCOORDINDEX, 0), (D3DTSS_TEXTURETRANSFORMFLAGS, 0),
        ] {
            device.SetTextureStageState(0, state, value)?;
        }
        device.SetTextureStageState(1, D3DTSS_COLOROP, D3DTOP_DISABLE.0 as u32)?;
        for (state, value) in [(D3DSAMP_MINFILTER, D3DTEXF_LINEAR.0), (D3DSAMP_MAGFILTER, D3DTEXF_LINEAR.0), (D3DSAMP_MIPFILTER, D3DTEXF_NONE.0),
                               (D3DSAMP_ADDRESSU, D3DTADDRESS_CLAMP.0), (D3DSAMP_ADDRESSV, D3DTADDRESS_CLAMP.0), (D3DSAMP_SRGBTEXTURE, 0)] {
            device.SetSamplerState(0, state, value as u32)?;
        }
        for shape in shapes {
            let Primitive::Mesh(mesh) = &shape.primitive else { continue };
            let Some(texture) = self.textures.get(&mesh.texture_id) else { continue };
            if mesh.indices.is_empty() {
                continue;
            }
            let clip = shape.clip_rect;
            device.SetScissorRect(&RECT {
                left: (clip.min.x * scale).round().max(0.0) as i32, top: (clip.min.y * scale).round().max(0.0) as i32,
                right: (clip.max.x * scale).round().max(0.0) as i32, bottom: (clip.max.y * scale).round().max(0.0) as i32,
            })?;
            device.SetTexture(0, texture)?;
            // Direct3D 9 puts the middle of a pixel on whole numbers.
            let vertices: Vec<Vertex> = mesh.vertices.iter()
                .map(|v| Vertex { at: [v.pos.x * scale - 0.5, v.pos.y * scale - 0.5, 0.0, 1.0], color: argb(v.color), uv: [v.uv.x, v.uv.y] }).collect();
            device.DrawIndexedPrimitiveUP(D3DPT_TRIANGLELIST, 0, vertices.len() as u32, mesh.indices.len() as u32 / 3, mesh.indices.as_ptr().cast::<c_void>(),
                                          D3DFMT_INDEX32, vertices.as_ptr().cast::<c_void>(), size_of::<Vertex>() as u32)?;
        }
        Ok(())
    }
}
