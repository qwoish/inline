//! The graphics card: a device, and drawing one picture onto another.

use std::cell::RefCell;

use std::mem::size_of;

use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::core::{Interface, s};

use crate::windows_on_screen::Area;
use crate::{Doing, Error, Result};

/// A picture on the graphics card that can be drawn from and onto.
#[derive(Clone)]
pub struct Texture {
    pub raw: ID3D11Texture2D,
    pub view: ID3D11ShaderResourceView,
    pub target: ID3D11RenderTargetView,
    pub width: u32,
    pub height: u32,
}

/// Two copies the processor can read, used in turn: the card is done with the older one, so
/// reading it never makes the recording wait.
struct Back {
    size: (u32, u32),
    raw: [ID3D11Texture2D; 2],
    turn: usize,
    /// The other one holds a picture.
    filled: bool,
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub winrt: IDirect3DDevice,
    turns: ID3D11Multithread,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    blend: ID3D11BlendState,
    edges: ID3D11RasterizerState,
    small: RefCell<Option<Texture>>,
    back: RefCell<Option<Back>>,
}

/// Four corners from the vertex's number, placed by two rectangles in 0 to 1: where on the
/// target, and which part of the source.
const SHADER: &str = "
cbuffer Numbers : register(b0) { float4 to; float4 part; };
Texture2D pic : register(t0);
SamplerState smooth : register(s0);
struct Corner { float4 at : SV_Position; float2 uv : TEXCOORD0; };
Corner vs(uint n : SV_VertexID) {
    float2 c = float2(n & 1, n >> 1);
    Corner o;
    float2 p = to.xy + c * to.zw;
    o.at = float4(p.x * 2 - 1, 1 - p.y * 2, 0, 1);
    o.uv = part.xy + c * part.zw;
    return o;
}
float4 ps(Corner i) : SV_Target { return pic.Sample(smooth, i.uv); }
";

fn compile(entry: windows::core::PCSTR, model: windows::core::PCSTR) -> Result<ID3DBlob> {
    let mut code = None;
    // SAFETY: the source outlives the call; the compiled code is handed back through `code`.
    unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            None,
            None,
            None,
            entry,
            model,
            0,
            0,
            &mut code,
            None,
        )
    }
    .doing("prepare the drawing")?;
    code.ok_or_else(|| Error("Windows couldn't prepare the drawing.".into()))
}

fn bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: the blob owns this memory for as long as it's borrowed.
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

/// Holds the graphics card for several calls that belong together. Windows only protects each
/// call by itself, so the encoder could get in between them and the drawing would be lost:
/// for one frame, a hidden app would show.
struct Turn<'a>(&'a ID3D11Multithread);

impl<'a> Turn<'a> {
    fn take(of: &'a ID3D11Multithread) -> Self {
        // SAFETY: left again when this is dropped, on the same thread.
        unsafe { of.Enter() };
        Self(of)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        // SAFETY: entered in `take`.
        unsafe { self.0.Leave() };
    }
}

fn missing() -> Error {
    Error("The graphics card didn't answer.".into())
}

impl Gpu {
    pub fn new() -> Result<Self> {
        // SAFETY: plain Direct3D creation; every object is reference counted by the crate.
        unsafe {
            let (mut device, mut context) = (None, None);
            // The software one, when the card's driver says no.
            let mut made = Err(windows::core::Error::empty());
            for kind in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                made = D3D11CreateDevice(
                    None,
                    kind,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                );
                if made.is_ok() {
                    break;
                }
            }
            made.doing("use the graphics card")?;
            let device: ID3D11Device = device.ok_or_else(missing)?;
            let context: ID3D11DeviceContext = context.ok_or_else(missing)?;
            // The encoder uses the same device from its own threads.
            let turns: ID3D11Multithread = device.cast().doing("use the graphics card")?;
            let _ = turns.SetMultithreadProtected(true);
            let dxgi: IDXGIDevice = device.cast().doing("use the graphics card")?;
            let winrt = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)
                .and_then(|d| d.cast())
                .doing("use the graphics card for capturing")?;

            let (vs, ps) = (
                compile(s!("vs"), s!("vs_4_0"))?,
                compile(s!("ps"), s!("ps_4_0"))?,
            );
            let (mut vertex, mut pixel) = (None, None);
            device
                .CreateVertexShader(bytes(&vs), None, Some(&mut vertex))
                .doing("prepare the drawing")?;
            device
                .CreatePixelShader(bytes(&ps), None, Some(&mut pixel))
                .doing("prepare the drawing")?;
            let mut numbers = None;
            device
                .CreateBuffer(
                    &D3D11_BUFFER_DESC {
                        ByteWidth: size_of::<[f32; 8]>() as u32,
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                        ..Default::default()
                    },
                    None,
                    Some(&mut numbers),
                )
                .doing("prepare the drawing")?;
            let mut sampler = None;
            device
                .CreateSamplerState(
                    &D3D11_SAMPLER_DESC {
                        Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                        ..Default::default()
                    },
                    Some(&mut sampler),
                )
                .doing("prepare the drawing")?;
            // Captured windows come with their rounded corners cut out, colours already
            // multiplied by how solid they are.
            let mut over = D3D11_BLEND_DESC::default();
            over.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            device
                .CreateBlendState(&over, Some(&mut blend))
                .doing("prepare the drawing")?;
            let mut edges = None;
            device
                .CreateRasterizerState(
                    &D3D11_RASTERIZER_DESC {
                        FillMode: D3D11_FILL_SOLID,
                        CullMode: D3D11_CULL_NONE,
                        ScissorEnable: true.into(),
                        ..Default::default()
                    },
                    Some(&mut edges),
                )
                .doing("prepare the drawing")?;
            Ok(Self {
                device,
                context,
                winrt,
                turns,
                vertex: vertex.ok_or_else(missing)?,
                pixel: pixel.ok_or_else(missing)?,
                numbers: numbers.ok_or_else(missing)?,
                sampler: sampler.ok_or_else(missing)?,
                blend: blend.ok_or_else(missing)?,
                edges: edges.ok_or_else(missing)?,
                small: RefCell::default(),
                back: RefCell::default(),
            })
        }
    }

    /// An empty picture.
    pub fn texture(&self, width: u32, height: u32) -> Result<Texture> {
        let mut raw = None;
        // SAFETY: a valid description; the texture comes back through `raw`.
        unsafe {
            self.device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: width.max(1),
                    Height: height.max(1),
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                    ..Default::default()
                },
                None,
                Some(&mut raw),
            )
        }
        .doing("make room for a picture")?;
        self.wrap(raw.ok_or_else(missing)?)
    }

    fn wrap(&self, raw: ID3D11Texture2D) -> Result<Texture> {
        let (mut view, mut target) = (None, None);
        let mut d = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: views over a live texture made with both bind flags.
        unsafe {
            raw.GetDesc(&mut d);
            self.device
                .CreateShaderResourceView(&raw, None, Some(&mut view))
                .doing("read a picture")?;
            self.device
                .CreateRenderTargetView(&raw, None, Some(&mut target))
                .doing("draw a picture")?;
        }
        Ok(Texture {
            raw,
            view: view.ok_or_else(missing)?,
            target: target.ok_or_else(missing)?,
            width: d.Width,
            height: d.Height,
        })
    }

    /// Copies the top left `width` × `height` of `from` into `to`.
    pub fn copy_part(&self, from: &ID3D11Texture2D, to: &Texture, width: u32, height: u32) {
        let part = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: width.min(to.width),
            bottom: height.min(to.height),
            back: 1,
        };
        // SAFETY: the caller keeps `part` inside `from`; both live on this device.
        unsafe {
            self.context
                .CopySubresourceRegion(&to.raw, 0, 0, 0, 0, from, 0, Some(&part));
        }
    }

    pub fn copy(&self, from: &Texture, to: &ID3D11Texture2D) {
        // SAFETY: same size and format, both on this device.
        unsafe { self.context.CopyResource(to, &from.raw) }
    }

    pub fn clear(&self, to: &Texture, rgb: [f32; 3]) {
        // SAFETY: a live view.
        unsafe {
            self.context
                .ClearRenderTargetView(&to.target, &[rgb[0], rgb[1], rgb[2], 1.0]);
        }
    }

    /// Fills the `only` part of `to` with one colour.
    pub fn fill(&self, to: &Texture, only: Area, rgb: [f32; 3]) {
        let Some(only) = only.meet(Area::sized(to.width as i32, to.height as i32)) else {
            return;
        };
        let Ok(context) = self.context.cast::<ID3D11DeviceContext1>() else {
            return self.clear(to, rgb);
        };
        // SAFETY: a live view; the rectangle is inside it.
        unsafe {
            context.ClearView(
                &to.target,
                &[rgb[0], rgb[1], rgb[2], 1.0],
                Some(&[only.rect()]),
            );
        }
    }

    /// Draws the `part` of `from` over the `at` of `to`, both in pixels, only inside `only`.
    pub fn draw(&self, from: &Texture, part: Area, to: &Texture, at: Area, only: Area) {
        let only = match only.meet(Area::sized(to.width as i32, to.height as i32)) {
            Some(o) => o,
            None => return,
        };
        let (fw, fh) = (from.width as f32, from.height as f32);
        let (tw, th) = (to.width as f32, to.height as f32);
        let numbers = [
            at.left as f32 / tw,
            at.top as f32 / th,
            at.width() as f32 / tw,
            at.height() as f32 / th,
            part.left as f32 / fw,
            part.top as f32 / fh,
            part.width() as f32 / fw,
            part.height() as f32 / fh,
        ];
        let c = &self.context;
        let _turn = Turn::take(&self.turns);
        // SAFETY: every object is live and on this device; the numbers are copied at once.
        unsafe {
            c.UpdateSubresource(&self.numbers, 0, None, numbers.as_ptr().cast(), 0, 0);
            c.OMSetRenderTargets(Some(&[Some(to.target.clone())]), None);
            c.OMSetBlendState(&self.blend, None, 0xffff_ffff);
            c.RSSetState(&self.edges);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: tw,
                Height: th,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            c.RSSetScissorRects(Some(&[only.rect()]));
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.VSSetShader(&self.vertex, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.numbers.clone())]));
            c.PSSetShader(&self.pixel, None);
            c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            c.PSSetShaderResources(0, Some(&[Some(from.view.clone())]));
            c.Draw(4, 0);
            // So the source can be drawn onto next.
            c.PSSetShaderResources(0, Some(&[None]));
            c.OMSetRenderTargets(None, None);
        }
    }

    /// A copy the processor can read.
    fn back_texture(&self, width: u32, height: u32) -> Result<ID3D11Texture2D> {
        let mut raw = None;
        // SAFETY: a valid description; the texture comes back through `raw`.
        unsafe {
            self.device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: width,
                    Height: height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut raw),
            )
        }
        .doing("read a picture back")?;
        raw.ok_or_else(missing)
    }

    /// The small picture that's read back, kept from one to the next like its copy.
    pub fn small(&self, width: u32, height: u32) -> Result<Texture> {
        if let Some(t) = &*self.small.borrow()
            && (t.width, t.height) == (width, height)
        {
            return Ok(t.clone());
        }
        let t = self.texture(width, height)?;
        *self.small.borrow_mut() = Some(t.clone());
        Ok(t)
    }

    /// Hands `from` over to be read and gives the one handed over before it, as blue, green,
    /// red, solid bytes in rows without gaps. The first time there's none.
    pub fn read_last(&self, from: &Texture) -> Result<Option<Vec<u8>>> {
        let size = (from.width, from.height);
        let mut back = self.back.borrow_mut();
        if back.as_ref().is_none_or(|b| b.size != size) {
            *back = Some(Back {
                size,
                raw: [
                    self.back_texture(size.0, size.1)?,
                    self.back_texture(size.0, size.1)?,
                ],
                turn: 0,
                filled: false,
            });
        }
        let Some(b) = back.as_mut() else {
            return Ok(None);
        };
        // SAFETY: a staging copy of the same size.
        unsafe { self.context.CopyResource(&b.raw[b.turn], &from.raw) };
        b.turn ^= 1;
        if !std::mem::replace(&mut b.filled, true) {
            return Ok(None);
        }
        self.bytes(&b.raw[b.turn], size).map(Some)
    }

    /// `from` as it is now, in the same bytes. It waits for the card, so it's for a thread of
    /// its own.
    pub fn read_now(&self, from: &Texture) -> Result<Vec<u8>> {
        let size = (from.width, from.height);
        let mut back = self.back.borrow_mut();
        if back.as_ref().is_none_or(|b| b.size != size) {
            *back = Some(Back {
                size,
                raw: [
                    self.back_texture(size.0, size.1)?,
                    self.back_texture(size.0, size.1)?,
                ],
                turn: 0,
                filled: false,
            });
        }
        let raw = &back.as_ref().ok_or_else(missing)?.raw[0];
        // SAFETY: a staging copy of the same size.
        unsafe { self.context.CopyResource(raw, &from.raw) };
        self.bytes(raw, size)
    }

    fn bytes(&self, raw: &ID3D11Texture2D, (width, height): (u32, u32)) -> Result<Vec<u8>> {
        // SAFETY: a staging texture of this size, mapped only while it's read.
        unsafe {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(raw, 0, D3D11_MAP_READ, 0, Some(&mut m))
                .doing("read a picture back")?;
            let row = width as usize * 4;
            let mut out = Vec::with_capacity(row * height as usize);
            for y in 0..height as usize {
                let at = (m.pData as *const u8).add(y * m.RowPitch as usize);
                out.extend_from_slice(std::slice::from_raw_parts(at, row));
            }
            self.context.Unmap(raw, 0);
            for px in out.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
            Ok(out)
        }
    }
}
