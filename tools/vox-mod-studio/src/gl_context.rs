use std::ffi::CString;
use std::ptr::{null, null_mut};
use std::sync::Once;

use glow::HasContext;
use windows_sys::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetDC, HDC, ReleaseDC};
use windows_sys::Win32::Graphics::OpenGL::{
    ChoosePixelFormat, HGLRC, PFD_DRAW_TO_WINDOW, PFD_MAIN_PLANE, PFD_SUPPORT_OPENGL,
    PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR, SetPixelFormat, wglCreateContext, wglDeleteContext,
    wglGetProcAddress, wglMakeCurrent,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryA};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_OWNDC, CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW, WS_POPUP,
};

const WGL_CONTEXT_MAJOR_VERSION_ARB: i32 = 0x2091;
const WGL_CONTEXT_MINOR_VERSION_ARB: i32 = 0x2092;
const WGL_CONTEXT_PROFILE_MASK_ARB: i32 = 0x9126;
const WGL_CONTEXT_CORE_PROFILE_BIT_ARB: i32 = 0x0000_0001;

type WglCreateContextAttribsArb =
    unsafe extern "system" fn(HDC, HGLRC, *const i32) -> HGLRC;

static REGISTER_CLASS_ONCE: Once = Once::new();

pub struct OffscreenGlContext {
    hwnd: HWND,
    hdc: HDC,
    hglrc: HGLRC,
    opengl32_module: HMODULE,
    pub gl: glow::Context,
    fbo: glow::Framebuffer,
    color_texture: glow::Texture,
    depth_renderbuffer: glow::Renderbuffer,
    width: u32,
    height: u32,
}

impl OffscreenGlContext {
    pub fn create(initial_width: u32, initial_height: u32) -> Result<Self, String> {
        let width = initial_width.max(16);
        let height = initial_height.max(16);

        let class_name: Vec<u16> = "VoxModStudioGlDummy\0".encode_utf16().collect();
        let hinstance = unsafe { GetModuleHandleW(null()) };

        REGISTER_CLASS_ONCE.call_once(|| unsafe {
            let wc = WNDCLASSW {
                style: CS_OWNDC,
                lpfnWndProc: Some(dummy_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);
        });

        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err("falha em CreateWindowExW para contexto OpenGL offscreen".to_string());
        }

        let hdc = unsafe { GetDC(hwnd) };
        if hdc.is_null() {
            unsafe { DestroyWindow(hwnd) };
            return Err("falha em GetDC para contexto OpenGL offscreen".to_string());
        }

        let pfd = PIXELFORMATDESCRIPTOR {
            nSize: core::mem::size_of::<PIXELFORMATDESCRIPTOR>() as u16,
            nVersion: 1,
            dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL,
            iPixelType: PFD_TYPE_RGBA,
            cColorBits: 32,
            cRedBits: 0,
            cRedShift: 0,
            cGreenBits: 0,
            cGreenShift: 0,
            cBlueBits: 0,
            cBlueShift: 0,
            cAlphaBits: 8,
            cAlphaShift: 0,
            cAccumBits: 0,
            cAccumRedBits: 0,
            cAccumGreenBits: 0,
            cAccumBlueBits: 0,
            cAccumAlphaBits: 0,
            cDepthBits: 24,
            cStencilBits: 8,
            cAuxBuffers: 0,
            iLayerType: PFD_MAIN_PLANE as u8,
            bReserved: 0,
            dwLayerMask: 0,
            dwVisibleMask: 0,
            dwDamageMask: 0,
        };

        let pixel_format = unsafe { ChoosePixelFormat(hdc, &pfd) };
        if pixel_format == 0 || unsafe { SetPixelFormat(hdc, pixel_format, &pfd) } == 0 {
            unsafe {
                ReleaseDC(hwnd, hdc);
                DestroyWindow(hwnd);
            }
            return Err("falha em ChoosePixelFormat/SetPixelFormat WGL".to_string());
        }

        let base_hglrc = unsafe { wglCreateContext(hdc) };
        if base_hglrc.is_null() {
            unsafe {
                ReleaseDC(hwnd, hdc);
                DestroyWindow(hwnd);
            }
            return Err("falha em wglCreateContext".to_string());
        }

        if unsafe { wglMakeCurrent(hdc, base_hglrc) } == 0 {
            unsafe {
                wglDeleteContext(base_hglrc);
                ReleaseDC(hwnd, hdc);
                DestroyWindow(hwnd);
            }
            return Err("falha em wglMakeCurrent (contexto base)".to_string());
        }

        let mut active_hglrc = base_hglrc;
        if let Ok(proc_name) = CString::new("wglCreateContextAttribsARB") {
            let proc_ptr = unsafe { wglGetProcAddress(proc_name.as_ptr().cast()) };
            if let Some(func) = proc_ptr {
                let create_attribs: WglCreateContextAttribsArb =
                    unsafe { core::mem::transmute(func) };
                let attribs = [
                    WGL_CONTEXT_MAJOR_VERSION_ARB,
                    3,
                    WGL_CONTEXT_MINOR_VERSION_ARB,
                    3,
                    WGL_CONTEXT_PROFILE_MASK_ARB,
                    WGL_CONTEXT_CORE_PROFILE_BIT_ARB,
                    0,
                ];
                let core_hglrc = unsafe { create_attribs(hdc, null_mut(), attribs.as_ptr()) };
                if !core_hglrc.is_null() && unsafe { wglMakeCurrent(hdc, core_hglrc) } != 0 {
                    unsafe { wglDeleteContext(base_hglrc) };
                    active_hglrc = core_hglrc;
                }
            }
        }

        let opengl32_name = CString::new("opengl32.dll").unwrap();
        let opengl32_module = unsafe { LoadLibraryA(opengl32_name.as_ptr().cast()) };

        let gl = unsafe {
            glow::Context::from_loader_function(|symbol_name| {
                let Ok(cname) = CString::new(symbol_name) else {
                    return null();
                };
                if let Some(addr) = wglGetProcAddress(cname.as_ptr().cast()) {
                    let raw = addr as usize;
                    if raw > 3 && raw != usize::MAX {
                        return addr as *const _;
                    }
                }
                if !opengl32_module.is_null() {
                    if let Some(addr) = GetProcAddress(opengl32_module, cname.as_ptr().cast()) {
                        return addr as *const _;
                    }
                }
                null()
            })
        };

        let (fbo, color_texture, depth_renderbuffer) =
            create_fbo_attachments(&gl, width, height)?;

        Ok(Self {
            hwnd,
            hdc,
            hglrc: active_hglrc,
            opengl32_module,
            gl,
            fbo,
            color_texture,
            depth_renderbuffer,
            width,
            height,
        })
    }

    pub fn make_current(&self) {
        unsafe {
            wglMakeCurrent(self.hdc, self.hglrc);
        }
    }

    pub fn ensure_size(&mut self, width: u32, height: u32) -> Result<(), String> {
        let clamped_w = width.max(16);
        let clamped_h = height.max(16);
        if clamped_w == self.width && clamped_h == self.height {
            return Ok(());
        }
        self.make_current();
        unsafe {
            self.gl.delete_framebuffer(self.fbo);
            self.gl.delete_texture(self.color_texture);
            self.gl.delete_renderbuffer(self.depth_renderbuffer);
        }
        let (fbo, color_texture, depth_renderbuffer) =
            create_fbo_attachments(&self.gl, clamped_w, clamped_h)?;
        self.fbo = fbo;
        self.color_texture = color_texture;
        self.depth_renderbuffer = depth_renderbuffer;
        self.width = clamped_w;
        self.height = clamped_h;
        Ok(())
    }

    pub fn bind_framebuffer(&self) {
        self.make_current();
        unsafe {
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.viewport(0, 0, self.width as i32, self.height as i32);
        }
    }

    pub fn read_bgra_top_down(&self) -> Vec<u8> {
        let row_bytes = (self.width as usize) * 4;
        let mut raw = vec![0u8; row_bytes * (self.height as usize)];
        unsafe {
            self.gl
                .bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            self.gl.read_pixels(
                0,
                0,
                self.width as i32,
                self.height as i32,
                glow::BGRA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut raw)),
            );
        }
        let mut flipped = vec![0u8; raw.len()];
        for y in 0..self.height as usize {
            let src_row = (self.height as usize - 1 - y) * row_bytes;
            let dst_row = y * row_bytes;
            flipped[dst_row..dst_row + row_bytes]
                .copy_from_slice(&raw[src_row..src_row + row_bytes]);
        }
        flipped
    }
}

impl Drop for OffscreenGlContext {
    fn drop(&mut self) {
        self.make_current();
        unsafe {
            self.gl.delete_framebuffer(self.fbo);
            self.gl.delete_texture(self.color_texture);
            self.gl.delete_renderbuffer(self.depth_renderbuffer);
            wglMakeCurrent(null_mut(), null_mut());
            wglDeleteContext(self.hglrc);
            ReleaseDC(self.hwnd, self.hdc);
            DestroyWindow(self.hwnd);
        }
        let _ = self.opengl32_module;
    }
}

fn create_fbo_attachments(
    gl: &glow::Context,
    width: u32,
    height: u32,
) -> Result<(glow::Framebuffer, glow::Texture, glow::Renderbuffer), String> {
    unsafe {
        let fbo = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));

        let color_texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(color_texture));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width as i32,
            height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::NEAREST as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::NEAREST as i32,
        );
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(color_texture),
            0,
        );

        let depth_renderbuffer = gl.create_renderbuffer()?;
        gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth_renderbuffer));
        gl.renderbuffer_storage(
            glow::RENDERBUFFER,
            glow::DEPTH24_STENCIL8,
            width as i32,
            height as i32,
        );
        gl.framebuffer_renderbuffer(
            glow::FRAMEBUFFER,
            glow::DEPTH_STENCIL_ATTACHMENT,
            glow::RENDERBUFFER,
            Some(depth_renderbuffer),
        );

        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        if status != glow::FRAMEBUFFER_COMPLETE {
            return Err(format!("FBO OpenGL incompleto: 0x{:X}", status));
        }

        Ok((fbo, color_texture, depth_renderbuffer))
    }
}

unsafe extern "system" fn dummy_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offscreen_gl_context_clears_and_reads_bgra() {
        let ctx = OffscreenGlContext::create(64, 64).expect("criar contexto OpenGL offscreen");
        ctx.bind_framebuffer();
        unsafe {
            ctx.gl.clear_color(0.25, 0.5, 0.75, 1.0);
            ctx.gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        }
        let pixels = ctx.read_bgra_top_down();
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert!(pixels[0] > 170);
        assert!(pixels[1] > 110 && pixels[1] < 145);
        assert!(pixels[2] > 50 && pixels[2] < 80);
        assert_eq!(pixels[3], 255);
    }
}
