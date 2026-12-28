use glow::HasContext;

pub struct OffscreenGlContext {
    platform: PlatformGlContext,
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
        let (platform, gl) = PlatformGlContext::create()?;
        let (fbo, color_texture, depth_renderbuffer) = create_fbo_attachments(&gl, width, height)?;

        Ok(Self {
            platform,
            gl,
            fbo,
            color_texture,
            depth_renderbuffer,
            width,
            height,
        })
    }

    pub fn make_current(&self) {
        self.platform.make_current();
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
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl
                .viewport(0, 0, self.width as i32, self.height as i32);
        }
    }

    pub fn read_bgra_top_down(&self) -> Vec<u8> {
        let row_bytes = (self.width as usize) * 4;
        let mut raw = vec![0u8; row_bytes * (self.height as usize)];
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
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
        }
        self.platform.destroy();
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

#[cfg(windows)]
mod platform {
    use std::ffi::CString;
    use std::ptr::{null, null_mut};
    use std::sync::Once;

    use windows_sys::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{GetDC, HDC, ReleaseDC};
    use windows_sys::Win32::Graphics::OpenGL::{
        ChoosePixelFormat, HGLRC, PFD_DRAW_TO_WINDOW, PFD_MAIN_PLANE, PFD_SUPPORT_OPENGL,
        PFD_TYPE_RGBA, PIXELFORMATDESCRIPTOR, SetPixelFormat, wglCreateContext, wglDeleteContext,
        wglGetProcAddress, wglMakeCurrent,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryA};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CS_OWNDC, CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW,
        WS_POPUP,
    };

    const WGL_CONTEXT_MAJOR_VERSION_ARB: i32 = 0x2091;
    const WGL_CONTEXT_MINOR_VERSION_ARB: i32 = 0x2092;
    const WGL_CONTEXT_PROFILE_MASK_ARB: i32 = 0x9126;
    const WGL_CONTEXT_CORE_PROFILE_BIT_ARB: i32 = 0x0000_0001;

    type WglCreateContextAttribsArb = unsafe extern "system" fn(HDC, HGLRC, *const i32) -> HGLRC;

    static REGISTER_CLASS_ONCE: Once = Once::new();

    pub(super) struct PlatformGlContext {
        hwnd: HWND,
        hdc: HDC,
        hglrc: HGLRC,
        opengl32_module: HMODULE,
    }

    impl PlatformGlContext {
        pub(super) fn create() -> Result<(Self, glow::Context), String> {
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
                    if !opengl32_module.is_null()
                        && let Some(addr) = GetProcAddress(opengl32_module, cname.as_ptr().cast())
                    {
                        return addr as *const _;
                    }
                    null()
                })
            };

            Ok((
                Self {
                    hwnd,
                    hdc,
                    hglrc: active_hglrc,
                    opengl32_module,
                },
                gl,
            ))
        }

        pub(super) fn make_current(&self) {
            unsafe {
                wglMakeCurrent(self.hdc, self.hglrc);
            }
        }

        pub(super) fn destroy(&mut self) {
            unsafe {
                wglMakeCurrent(null_mut(), null_mut());
                wglDeleteContext(self.hglrc);
                ReleaseDC(self.hwnd, self.hdc);
                DestroyWindow(self.hwnd);
            }
            let _ = self.opengl32_module;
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
}

#[cfg(target_os = "linux")]
mod platform {
    use std::ffi::{CString, c_char, c_int, c_uint, c_void};
    use std::ptr::{null, null_mut};

    use libloading::Library;

    const EGL_PLATFORM_SURFACELESS_MESA: c_uint = 0x31DD;
    const EGL_OPENGL_API: c_uint = 0x30A2;
    const EGL_OPENGL_BIT: c_int = 0x0008;
    const EGL_PBUFFER_BIT: c_int = 0x0001;
    const EGL_CONTEXT_MAJOR_VERSION: c_int = 0x3098;
    const EGL_CONTEXT_MINOR_VERSION: c_int = 0x30FB;
    const EGL_CONTEXT_OPENGL_PROFILE_MASK: c_int = 0x30FD;
    const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: c_int = 0x0000_0001;
    const EGL_NONE: c_int = 0x3038;
    const EGL_SURFACE_TYPE: c_int = 0x3033;
    const EGL_RENDERABLE_TYPE: c_int = 0x3040;
    const EGL_RED_SIZE: c_int = 0x3024;
    const EGL_GREEN_SIZE: c_int = 0x3023;
    const EGL_BLUE_SIZE: c_int = 0x3022;
    const EGL_ALPHA_SIZE: c_int = 0x3021;
    const EGL_WIDTH: c_int = 0x3057;
    const EGL_HEIGHT: c_int = 0x3056;
    const EGL_TRUE: c_uint = 1;

    type EglDisplay = *mut c_void;
    type EglConfig = *mut c_void;
    type EglContext = *mut c_void;
    type EglSurface = *mut c_void;

    type EglGetDisplayFn = unsafe extern "C" fn(*mut c_void) -> EglDisplay;
    type EglGetPlatformDisplayFn =
        unsafe extern "C" fn(c_uint, *mut c_void, *const isize) -> EglDisplay;
    type EglGetPlatformDisplayExtFn =
        unsafe extern "C" fn(c_uint, *mut c_void, *const c_int) -> EglDisplay;
    type EglInitializeFn = unsafe extern "C" fn(EglDisplay, *mut c_int, *mut c_int) -> c_uint;
    type EglBindApiFn = unsafe extern "C" fn(c_uint) -> c_uint;
    type EglChooseConfigFn =
        unsafe extern "C" fn(EglDisplay, *const c_int, *mut EglConfig, c_int, *mut c_int) -> c_uint;
    type EglCreateContextFn =
        unsafe extern "C" fn(EglDisplay, EglConfig, EglContext, *const c_int) -> EglContext;
    type EglCreatePbufferSurfaceFn =
        unsafe extern "C" fn(EglDisplay, EglConfig, *const c_int) -> EglSurface;
    type EglMakeCurrentFn =
        unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> c_uint;
    type EglDestroySurfaceFn = unsafe extern "C" fn(EglDisplay, EglSurface) -> c_uint;
    type EglDestroyContextFn = unsafe extern "C" fn(EglDisplay, EglContext) -> c_uint;
    type EglTerminateFn = unsafe extern "C" fn(EglDisplay) -> c_uint;
    type EglGetProcAddressFn = unsafe extern "C" fn(*const c_char) -> *const c_void;

    pub(super) struct PlatformGlContext {
        display: EglDisplay,
        surface: EglSurface,
        context: EglContext,
        make_current_fn: EglMakeCurrentFn,
        destroy_surface_fn: EglDestroySurfaceFn,
        destroy_context_fn: EglDestroyContextFn,
        terminate_fn: EglTerminateFn,
        _egl_library: Library,
        _gl_library: Option<Library>,
    }

    impl PlatformGlContext {
        pub(super) fn create() -> Result<(Self, glow::Context), String> {
            let egl_library = load_first_library(&["libEGL.so.1", "libEGL.so"])
                .ok_or_else(|| "falha ao carregar libEGL.so.1/libEGL.so".to_string())?;
            let gl_library = load_first_library(&["libOpenGL.so.0", "libGL.so.1"]);

            let get_display_fn: EglGetDisplayFn =
                load_symbol(&egl_library, b"eglGetDisplay\0")?;
            let initialize_fn: EglInitializeFn = load_symbol(&egl_library, b"eglInitialize\0")?;
            let bind_api_fn: EglBindApiFn = load_symbol(&egl_library, b"eglBindAPI\0")?;
            let choose_config_fn: EglChooseConfigFn =
                load_symbol(&egl_library, b"eglChooseConfig\0")?;
            let create_context_fn: EglCreateContextFn =
                load_symbol(&egl_library, b"eglCreateContext\0")?;
            let create_pbuffer_surface_fn: EglCreatePbufferSurfaceFn =
                load_symbol(&egl_library, b"eglCreatePbufferSurface\0")?;
            let make_current_fn: EglMakeCurrentFn =
                load_symbol(&egl_library, b"eglMakeCurrent\0")?;
            let destroy_surface_fn: EglDestroySurfaceFn =
                load_symbol(&egl_library, b"eglDestroySurface\0")?;
            let destroy_context_fn: EglDestroyContextFn =
                load_symbol(&egl_library, b"eglDestroyContext\0")?;
            let terminate_fn: EglTerminateFn = load_symbol(&egl_library, b"eglTerminate\0")?;
            let get_proc_address_fn: EglGetProcAddressFn =
                load_symbol(&egl_library, b"eglGetProcAddress\0")?;

            let display = create_egl_display(&egl_library, get_display_fn, get_proc_address_fn)?;

            let mut major = 0;
            let mut minor = 0;
            if unsafe { initialize_fn(display, &mut major, &mut minor) } != EGL_TRUE {
                return Err("falha em eglInitialize".to_string());
            }

            if unsafe { bind_api_fn(EGL_OPENGL_API) } != EGL_TRUE {
                unsafe { terminate_fn(display) };
                return Err("falha em eglBindAPI(EGL_OPENGL_API)".to_string());
            }

            let config = choose_egl_config(display, choose_config_fn).inspect_err(|_| unsafe {
                terminate_fn(display);
            })?;

            let context = create_egl_context(display, config, create_context_fn).inspect_err(
                |_| unsafe {
                    terminate_fn(display);
                },
            )?;

            let surface = if unsafe { make_current_fn(display, null_mut(), null_mut(), context) }
                == EGL_TRUE
            {
                null_mut()
            } else {
                let pbuffer_attributes = [EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE];
                let pbuffer = unsafe {
                    create_pbuffer_surface_fn(display, config, pbuffer_attributes.as_ptr())
                };
                if pbuffer.is_null()
                    || unsafe { make_current_fn(display, pbuffer, pbuffer, context) } != EGL_TRUE
                {
                    if !pbuffer.is_null() {
                        unsafe { destroy_surface_fn(display, pbuffer) };
                    }
                    unsafe {
                        destroy_context_fn(display, context);
                        terminate_fn(display);
                    }
                    return Err("falha em eglMakeCurrent/eglCreatePbufferSurface".to_string());
                }
                pbuffer
            };

            let gl = unsafe {
                glow::Context::from_loader_function(|symbol_name| {
                    let Ok(cname) = CString::new(symbol_name) else {
                        return null();
                    };
                    let proc_ptr = get_proc_address_fn(cname.as_ptr());
                    if !proc_ptr.is_null() {
                        return proc_ptr;
                    }
                    if let Some(ref library) = gl_library
                        && let Ok(symbol) =
                            library.get::<unsafe extern "C" fn()>(cname.to_bytes_with_nul())
                    {
                        return *symbol as *const c_void;
                    }
                    null()
                })
            };

            Ok((
                Self {
                    display,
                    surface,
                    context,
                    make_current_fn,
                    destroy_surface_fn,
                    destroy_context_fn,
                    terminate_fn,
                    _egl_library: egl_library,
                    _gl_library: gl_library,
                },
                gl,
            ))
        }

        pub(super) fn make_current(&self) {
            unsafe {
                (self.make_current_fn)(self.display, self.surface, self.surface, self.context);
            }
        }

        pub(super) fn destroy(&mut self) {
            unsafe {
                (self.make_current_fn)(self.display, null_mut(), null_mut(), null_mut());
                if !self.surface.is_null() {
                    (self.destroy_surface_fn)(self.display, self.surface);
                    self.surface = null_mut();
                }
                if !self.context.is_null() {
                    (self.destroy_context_fn)(self.display, self.context);
                    self.context = null_mut();
                }
                if !self.display.is_null() {
                    (self.terminate_fn)(self.display);
                    self.display = null_mut();
                }
            }
        }
    }

    fn load_first_library(names: &[&str]) -> Option<Library> {
        for name in names {
            if let Ok(library) = unsafe { Library::new(name) } {
                return Some(library);
            }
        }
        None
    }

    fn load_symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, String> {
        unsafe { library.get::<T>(name) }
            .map(|symbol| *symbol)
            .map_err(|error| {
                format!(
                    "simbolo EGL ausente '{}': {error}",
                    String::from_utf8_lossy(name).trim_end_matches('\0')
                )
            })
    }

    fn create_egl_display(
        egl_library: &Library,
        get_display_fn: EglGetDisplayFn,
        get_proc_address_fn: EglGetProcAddressFn,
    ) -> Result<EglDisplay, String> {
        if let Ok(get_platform_display) =
            unsafe { egl_library.get::<EglGetPlatformDisplayFn>(b"eglGetPlatformDisplay\0") }
        {
            let display = unsafe {
                get_platform_display(EGL_PLATFORM_SURFACELESS_MESA, null_mut(), null())
            };
            if !display.is_null() {
                return Ok(display);
            }
        }

        if let Ok(name) = CString::new("eglGetPlatformDisplayEXT") {
            let proc_ptr = unsafe { get_proc_address_fn(name.as_ptr()) };
            if !proc_ptr.is_null() {
                let get_platform_display_ext: EglGetPlatformDisplayExtFn =
                    unsafe { core::mem::transmute(proc_ptr) };
                let display = unsafe {
                    get_platform_display_ext(EGL_PLATFORM_SURFACELESS_MESA, null_mut(), null())
                };
                if !display.is_null() {
                    return Ok(display);
                }
            }
        }

        let display = unsafe { get_display_fn(null_mut()) };
        if display.is_null() {
            return Err("falha ao obter EGLDisplay".to_string());
        }
        Ok(display)
    }

    fn choose_egl_config(
        display: EglDisplay,
        choose_config_fn: EglChooseConfigFn,
    ) -> Result<EglConfig, String> {
        let surfaceless_attributes = [
            EGL_RENDERABLE_TYPE,
            EGL_OPENGL_BIT,
            EGL_RED_SIZE,
            8,
            EGL_GREEN_SIZE,
            8,
            EGL_BLUE_SIZE,
            8,
            EGL_ALPHA_SIZE,
            8,
            EGL_NONE,
        ];
        let pbuffer_attributes = [
            EGL_SURFACE_TYPE,
            EGL_PBUFFER_BIT,
            EGL_RENDERABLE_TYPE,
            EGL_OPENGL_BIT,
            EGL_RED_SIZE,
            8,
            EGL_GREEN_SIZE,
            8,
            EGL_BLUE_SIZE,
            8,
            EGL_ALPHA_SIZE,
            8,
            EGL_NONE,
        ];
        for attributes in [surfaceless_attributes.as_slice(), pbuffer_attributes.as_slice()] {
            let mut config: EglConfig = null_mut();
            let mut count = 0;
            if unsafe { choose_config_fn(display, attributes.as_ptr(), &mut config, 1, &mut count) }
                == EGL_TRUE
                && count > 0
                && !config.is_null()
            {
                return Ok(config);
            }
        }
        Err("falha em eglChooseConfig para OpenGL".to_string())
    }

    fn create_egl_context(
        display: EglDisplay,
        config: EglConfig,
        create_context_fn: EglCreateContextFn,
    ) -> Result<EglContext, String> {
        let core_attributes = [
            EGL_CONTEXT_MAJOR_VERSION,
            3,
            EGL_CONTEXT_MINOR_VERSION,
            3,
            EGL_CONTEXT_OPENGL_PROFILE_MASK,
            EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
            EGL_NONE,
        ];
        let core_context =
            unsafe { create_context_fn(display, config, null_mut(), core_attributes.as_ptr()) };
        if !core_context.is_null() {
            return Ok(core_context);
        }
        let fallback_attributes = [EGL_NONE];
        let fallback_context = unsafe {
            create_context_fn(display, config, null_mut(), fallback_attributes.as_ptr())
        };
        if !fallback_context.is_null() {
            return Ok(fallback_context);
        }
        Err("falha em eglCreateContext".to_string())
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    pub(super) struct PlatformGlContext;

    impl PlatformGlContext {
        pub(super) fn create() -> Result<(Self, glow::Context), String> {
            Err("contexto OpenGL offscreen suportado apenas em Windows e Linux".to_string())
        }

        pub(super) fn make_current(&self) {}

        pub(super) fn destroy(&mut self) {}
    }
}

use self::platform::PlatformGlContext;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offscreen_gl_context_clears_and_reads_bgra() {
        let ctx = OffscreenGlContext::create(64, 64).expect("criar contexto OpenGL offscreen");
        ctx.bind_framebuffer();
        unsafe {
            ctx.gl.clear_color(0.25, 0.5, 0.75, 1.0);
            ctx.gl.clear(glow::COLOR_BUFFER_BIT);
        }
        let pixels = ctx.read_bgra_top_down();
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert_eq!(pixels[3], 255);
    }
}
