//! Small CPU painter for egui's premultiplied sRGBA meshes. The Windows DIB is
//! top-down with B,G,R,A bytes. No graphics adapter or swap chain is opened.
use egui::{
    Color32, TextureId,
    epaint::{ClippedPrimitive, ImageData, ImageDelta, Primitive, Vertex},
};
use std::collections::HashMap;
use windows_sys::Win32::Graphics::Gdi::*;
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

fn pack(color: Color32) -> u32 {
    u32::from_le_bytes([color.b(), color.g(), color.r(), color.a()])
}

// Parallel pairs of channels. The weight is in [0, 256].
#[inline]
fn mix(a: u32, b: u32, weight: u32) -> u32 {
    const M: u32 = 0x00ff00ff;
    let k = 256 - weight;
    let rb = ((a & M) * k + (b & M) * weight + 0x800080) >> 8;
    let ga = ((a >> 8) & M) * k + ((b >> 8) & M) * weight + 0x800080;
    (rb & M) | (ga & !M)
}
#[inline]
fn blend(dst: &mut u32, src: u32) {
    if src >= 0xff000000 {
        *dst = src;
    } else if src != 0 {
        let bg = mix(*dst, 0, (src >> 24) + 1);
        // Additive colors may exceed 255 in a channel.
        let [b, g, r, _] = bg.to_le_bytes();
        let [sb, sg, sr, _] = src.to_le_bytes();
        *dst = u32::from_le_bytes([
            b.saturating_add(sb),
            g.saturating_add(sg),
            r.saturating_add(sr),
            255,
        ]);
    }
}
#[inline]
fn tint(pixel: u32, color: u32) -> u32 {
    if color == u32::MAX {
        return pixel;
    }
    let p = pixel.to_le_bytes();
    let c = color.to_le_bytes();
    u32::from_le_bytes(std::array::from_fn(|i| {
        ((p[i] as u16 * c[i] as u16 + 127) / 255) as u8
    }))
}
struct Texture {
    data: Vec<u32>,
    w: usize,
    h: usize,
}
impl Texture {
    #[inline]
    fn sample(&self, u: f32, v: f32) -> u32 {
        let x = (u - 0.5).clamp(0., (self.w - 1) as f32);
        let y = (v - 0.5).clamp(0., (self.h - 1) as f32);
        let (ix, iy) = (x as usize, y as usize);
        let i = iy * self.w + ix;
        let (fx, fy) = (
            ((x - ix as f32) * 256. + 0.5) as u32,
            ((y - iy as f32) * 256. + 0.5) as u32,
        );
        if fx == 0 && fy == 0 {
            return self.data[i];
        }
        let right = usize::from(ix + 1 < self.w);
        let bottom = if iy + 1 < self.h { i + self.w } else { i };
        mix(
            mix(self.data[i], self.data[i + right], fx),
            mix(self.data[bottom], self.data[bottom + right], fx),
            fy,
        )
    }
}

#[derive(Default)]
pub struct Painter {
    textures: HashMap<TextureId, Texture>,
    pub pixels: Vec<u32>,
    pub size: [usize; 2],
}
impl Painter {
    fn upload(&mut self, id: TextureId, delta: ImageDelta) {
        let [w, h] = delta.image.size();
        if w == 0 || h == 0 {
            return;
        }
        if delta.pos.is_none() && self.textures.get(&id).is_none_or(|t| t.w != w || t.h != h) {
            self.textures.insert(
                id,
                Texture {
                    data: vec![0; w * h],
                    w,
                    h,
                },
            );
        }
        let Some(t) = self.textures.get_mut(&id) else {
            return;
        };
        let [x, y] = delta.pos.unwrap_or_default();
        if x + w > t.w || y + h > t.h {
            return;
        }
        let out = t
            .data
            .chunks_exact_mut(t.w)
            .skip(y)
            .take(h)
            .flat_map(|line| &mut line[x..x + w]);
        match delta.image {
            ImageData::Color(image) => {
                for (dst, &src) in out.zip(&image.pixels) {
                    *dst = pack(src);
                }
            }
            ImageData::Font(font) => {
                for (dst, src) in out.zip(font.srgba_pixels(None)) {
                    *dst = pack(src);
                }
            }
        }
    }
    pub fn draw(
        &mut self,
        size: [usize; 2],
        scale: f32,
        textures: egui::TexturesDelta,
        shapes: Vec<ClippedPrimitive>,
    ) {
        for (id, delta) in textures.set {
            self.upload(id, delta);
        }
        let [w, h] = size;
        self.size = size;
        self.pixels.resize(w * h, 0);
        self.pixels.fill(pack(super::BG));
        for item in shapes {
            let Primitive::Mesh(mesh) = item.primitive else {
                continue;
            };
            let Some(texture) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let r = item.clip_rect;
            let clip = [
                (r.min.x * scale).round() as usize,
                (r.min.y * scale).round() as usize,
                ((r.max.x * scale).round() as usize).min(w),
                ((r.max.y * scale).round() as usize).min(h),
            ];
            if clip[0] >= clip[2] || clip[1] >= clip[3] {
                continue;
            }
            if mesh.indices == [0, 1, 2, 2, 1, 3]
                && let [a, b, c, d] = mesh.vertices.as_slice()
                && a.pos.x == c.pos.x
                && b.pos.x == d.pos.x
                && a.pos.y == b.pos.y
                && c.pos.y == d.pos.y
                && a.pos.x < d.pos.x
                && a.pos.y < d.pos.y
                && a.uv == egui::Pos2::ZERO
                && b.uv == egui::pos2(1., 0.)
                && c.uv == egui::pos2(0., 1.)
                && d.uv == egui::pos2(1., 1.)
                && mesh.vertices.iter().all(|v| v.color == Color32::WHITE)
            {
                blit(
                    &mut self.pixels,
                    w,
                    clip,
                    texture,
                    egui::Rect::from_min_max(a.pos * scale, d.pos * scale),
                );
                continue;
            }
            for indices in mesh.indices.as_chunks::<3>().0 {
                let tri = indices.map(|i| mesh.vertices[i as usize]);
                triangle(&mut self.pixels, w, clip, texture, tri, scale);
            }
        }
        for id in textures.free {
            self.textures.remove(&id);
        }
    }
    pub fn present(&self, window: &Window) -> anyhow::Result<()> {
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            anyhow::bail!("需要 Win32 窗口")
        };
        let hwnd = handle.hwnd.get() as *mut _;
        let [w, h] = self.size.map(|i| i as i32);
        // SAFETY: the window lives for this call, and a 32-bit DIB has exactly w*h
        // DWORDs, no row padding. GDI reads the buffer synchronously.
        unsafe {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let dc = GetDC(hwnd);
            if dc.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let rows = SetDIBitsToDevice(
                dc,
                0,
                0,
                w as u32,
                h as u32,
                0,
                0,
                0,
                h as u32,
                self.pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
            );
            ReleaseDC(hwnd, dc);
            anyhow::ensure!(
                rows != 0 || !window.is_visible().unwrap_or(true),
                "无法显示窗口画面"
            );
        }
        Ok(())
    }
}

/// Separable bilinear filtering for full image meshes. Each source row is
/// resampled horizontally once, even when zoomed in the theme editor.
fn blit(pixels: &mut [u32], stride: usize, clip: [usize; 4], tex: &Texture, rect: egui::Rect) {
    let edge = |v: f32| (v - 0.5).ceil() as usize;
    let left = edge(rect.left()).max(clip[0]);
    let right = edge(rect.right()).min(clip[2]);
    let top = edge(rect.top()).max(clip[1]);
    let bottom = edge(rect.bottom()).min(clip[3]);
    if left >= right || top >= bottom {
        return;
    }
    let map = |i: usize, offset: f32, extent: f32, count: usize| {
        let source =
            ((i as f32 + 0.5 - offset) * (count as f32 / extent) - 0.5).clamp(0., (count - 1) as f32);
        let lo = source as usize;
        (
            lo,
            (lo + 1).min(count - 1),
            ((source - lo as f32) * 256. + 0.5) as u32,
        )
    };
    let columns: Vec<_> = (left..right)
        .map(|x| map(x, rect.left(), rect.width(), tex.w))
        .collect();
    let mut rows = [vec![0; columns.len()], vec![0; columns.len()]];
    let mut keys = [usize::MAX; 2];
    for y in top..bottom {
        let (a, b, t) = map(y, rect.top(), rect.height(), tex.h);
        for k in [a, b] {
            if keys[k % 2] != k {
                let src = &tex.data[k * tex.w..(k + 1) * tex.w];
                for (dst, &(x0, x1, fx)) in rows[k % 2].iter_mut().zip(&columns) {
                    *dst = mix(src[x0], src[x1], fx);
                }
                keys[k % 2] = k;
            }
        }
        let row = &mut pixels[y * stride + left..y * stride + right];
        for ((dst, &p), &q) in row.iter_mut().zip(&rows[a % 2]).zip(&rows[b % 2]) {
            blend(dst, mix(p, q, t));
        }
    }
}

// Walk half-open spans through pixel centres, so two triangles sharing an edge
// never double-blend that edge. Most panel interiors become a single slice fill.
fn triangle(
    pixels: &mut [u32],
    stride: usize,
    clip: [usize; 4],
    tex: &Texture,
    mut tri: [Vertex; 3],
    scale: f32,
) {
    for vertex in &mut tri {
        vertex.pos.x = vertex.pos.x * scale - 0.5;
        vertex.pos.y = vertex.pos.y * scale - 0.5;
        vertex.uv.x *= tex.w as f32;
        vertex.uv.y *= tex.h as f32;
    }
    tri.sort_unstable_by(|a, b| a.pos.y.total_cmp(&b.pos.y));
    let [a, b, c] = tri;
    let ab = b.pos - a.pos;
    let ac = c.pos - a.pos;
    let area = ab.x * ac.y - ac.x * ab.y;
    if area.abs() < 0.00001 {
        return;
    }
    let same = a.color == b.color && b.color == c.color;
    let plain = a.uv == egui::Pos2::ZERO && b.uv == a.uv && c.uv == a.uv;
    let color = pack(a.color);
    let colors = tri.map(|v| pack(v.color).to_le_bytes().map(f32::from));
    let x_at = |a: Vertex, b: Vertex, y: f32| {
        let t = (y - a.pos.y) / (b.pos.y - a.pos.y);
        (a.pos.x + t * (b.pos.x - a.pos.x)).ceil() as usize
    };
    let du = b.uv - a.uv;
    let dv = c.uv - a.uv;
    let step = (du * ac.y - dv * ab.y) / area;
    for y in (a.pos.y.ceil() as usize).max(clip[1])..(c.pos.y.ceil() as usize).min(clip[3]) {
        let py = y as f32;
        let x0 = x_at(a, c, py);
        let x1 = if py < b.pos.y {
            x_at(a, b, py)
        } else {
            x_at(b, c, py)
        };
        let left = x0.min(x1).max(clip[0]);
        let right = x0.max(x1).min(clip[2]);
        if left >= right {
            continue;
        }
        let row = &mut pixels[y * stride + left..y * stride + right];
        if same && plain {
            if color >= 0xff000000 {
                row.fill(color);
            } else {
                for dst in row {
                    blend(dst, color);
                }
            }
            continue;
        }
        let dx = left as f32 - a.pos.x;
        let dy = py - a.pos.y;
        let wb = (dx * ac.y - dy * ac.x) / area;
        let wc = (ab.x * dy - ab.y * dx) / area;
        let mut uv = a.uv + du * wb + dv * wc;
        if same {
            for dst in row {
                blend(dst, tint(tex.sample(uv.x, uv.y), color));
                uv += step;
            }
        } else {
            for (i, dst) in row.iter_mut().enumerate() {
                let wb = wb + i as f32 * ac.y / area;
                let wc = wc - i as f32 * ab.y / area;
                let col = u32::from_le_bytes(std::array::from_fn(|k| {
                    (colors[0][k] * (1. - wb - wc) + colors[1][k] * wb + colors[2][k] * wc + 0.5) as u8
                }));
                blend(
                    dst,
                    if plain {
                        col
                    } else {
                        tint(tex.sample(uv.x, uv.y), col)
                    },
                );
                uv += step;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipped_translucent_quad_covers_diagonal_once() {
        let tex = Texture {
            data: vec![u32::MAX],
            w: 1,
            h: 1,
        };
        let mut dst = vec![0xff000000; 16];
        let v = |x, y| Vertex {
            pos: egui::pos2(x, y),
            uv: egui::Pos2::ZERO,
            color: Color32::from_rgba_premultiplied(128, 0, 0, 128),
        };
        let (a, b, c, d) = (v(0., 0.), v(2., 0.), v(2., 2.), v(0., 2.));
        for tri in [[a, b, c], [c, d, a]] {
            triangle(&mut dst, 4, [1, 0, 3, 4], &tex, tri, 2.);
        }
        for row in dst.as_chunks::<4>().0 {
            assert_eq!(*row, [0xff000000, 0xff800000, 0xff800000, 0xff000000]);
        }
    }
    #[test]
    fn scaled_and_clipped_blit_matches_sampling() {
        let t = Texture {
            data: vec![0xff000000, 0xffffffff, 0xff0000ff, 0xff00ff00],
            w: 2,
            h: 2,
        };
        let mut out = vec![0; 16];
        blit(
            &mut out,
            4,
            [1, 1, 4, 4],
            &t,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(4., 4.)),
        );
        for (i, v) in out.iter().enumerate() {
            assert_eq!(
                *v,
                if i < 4 || i % 4 == 0 {
                    0
                } else {
                    t.sample((i % 4) as f32 * 0.5 + 0.25, (i / 4) as f32 * 0.5 + 0.25)
                }
            );
        }
    }
    #[test]
    fn texture_is_bilinear_and_clamped() {
        let tex = Texture {
            data: vec![0xff000000, 0xffffffff],
            w: 2,
            h: 1,
        };
        assert_eq!(tex.sample(0., 0.), 0xff000000);
        assert_eq!(tex.sample(1., 0.5), 0xff808080);
        assert_eq!(tex.sample(2., 1.), 0xffffffff);
    }
}
