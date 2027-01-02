use std::collections::{BTreeMap, HashMap};

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use glow::HasContext;
use vox_vpack::texture_animation::TextureReference;
use vox_vpack::vmesh::{
    PreviewVertex, builtin_cross_preview_vertices, builtin_cube_preview_vertices,
    builtin_inset_cube_preview_vertices, parse_vmesh, vmesh_lod0_preview_vertices,
};

use crate::gl_context::OffscreenGlContext;
use crate::model::{BlockAsset, BlockMeshSpec, ModProject, StaticStructureAsset, TextureAsset};
use crate::noise_preview::{BiomeColumnSampler, NoisePreviewParams, build_vpack_biomes};
use crate::texture_frames::texture_frame_at;
use vox_vpack::{
    GraphEvalContext, NOISE_GRAPH_INVALID_ID, NoiseGraphDocument, STRUCTURE_CELL_SIZE,
    compile_noise_graphs, eval_graph_value_cpu, structure_cell_candidate,
    worldgen_column_topographic_cpu,
};

const BIOME_CHUNK_SIDE: usize = 128;
const BIOME_CHUNK_MIN_BOX_HEIGHT: i32 = 64;
const BIOME_CHUNK_BOX_STEP: i32 = 16;
const BIOME_CHUNK_VISIBLE_DEPTH: i32 = 12;
const BIOME_CHUNK_PICK_STEP: f32 = 0.25;
const BIOME_CHUNK_ZOOM_RANGE: std::ops::RangeInclusive<f32> = 8.0..=480.0;
const DEFAULT_ZOOM_RANGE: std::ops::RangeInclusive<f32> = 1.1..=140.0;
const VOXEL_FACES: [([i32; 3], [[f32; 3]; 4]); 6] = [
    ([0, 1, 0], [[0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]]),
    ([0, -1, 0], [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]]),
    ([0, 0, 1], [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]]),
    ([0, 0, -1], [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]),
    ([1, 0, 0], [[1.0, 0.0, 1.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0]]),
    ([-1, 0, 0], [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0]]),
];

const MESH_VERTEX_SHADER: &str = r#"#version 330 core
layout (location = 0) in vec3 a_pos;
layout (location = 1) in vec3 a_normal;
layout (location = 2) in vec2 a_uv;
layout (location = 3) in vec4 a_color;

uniform mat4 u_mvp;

out vec3 v_normal;
out vec2 v_uv;
out vec4 v_color;

void main() {
    gl_Position = u_mvp * vec4(a_pos, 1.0);
    v_normal = a_normal;
    v_uv = a_uv;
    v_color = a_color;
}
"#;

const MESH_FRAGMENT_SHADER: &str = r#"#version 330 core
in vec3 v_normal;
in vec2 v_uv;
in vec4 v_color;

uniform sampler2D u_texture;
uniform int u_use_texture;
uniform vec3 u_emission;

out vec4 o_color;

void main() {
    vec4 albedo = v_color;
    if (u_use_texture != 0) {
        vec4 texel = texture(u_texture, v_uv);
        if (texel.a < 0.1) {
            discard;
        }
        albedo *= texel;
    }
    vec3 n = normalize(v_normal);
    vec3 sun_dir = normalize(vec3(0.55, 0.82, 0.42));
    float ndl = max(dot(n, sun_dir), 0.0);
    float hemi = 0.5 + 0.5 * n.y;
    vec3 lighting = mix(vec3(0.28, 0.30, 0.36), vec3(0.55, 0.58, 0.62), hemi) + vec3(0.68) * ndl;
    vec3 final_rgb = albedo.rgb * lighting + u_emission * 0.45;
    o_color = vec4(clamp(final_rgb, 0.0, 1.0), albedo.a);
}
"#;

const LINE_VERTEX_SHADER: &str = r#"#version 330 core
layout (location = 0) in vec3 a_pos;
layout (location = 1) in vec4 a_color;

uniform mat4 u_mvp;
out vec4 v_color;

void main() {
    gl_Position = u_mvp * vec4(a_pos, 1.0);
    v_color = a_color;
}
"#;

const LINE_FRAGMENT_SHADER: &str = r#"#version 330 core
in vec4 v_color;
out vec4 o_color;

void main() {
    o_color = v_color;
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GlMeshVertex {
    position: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct GlLineVertex {
    position: [f32; 3],
    color: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
pub struct OrbitCamera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y_radians: f32,
}

impl OrbitCamera {
    pub fn for_block() -> Self {
        Self {
            target: Vec3::new(0.5, 0.5, 0.5),
            yaw: 0.72,
            pitch: 0.48,
            distance: 2.35,
            fov_y_radians: 42.0_f32.to_radians(),
        }
    }

    pub fn for_structure(size: [u32; 3]) -> Self {
        let sx = size[0] as f32;
        let sy = size[1] as f32;
        let sz = size[2] as f32;
        let radius = (sx * sx + sy * sy + sz * sz).sqrt().max(3.0);
        Self {
            target: Vec3::new(sx * 0.5, sy * 0.5, sz * 0.5),
            yaw: 0.75,
            pitch: 0.52,
            distance: radius * 1.45,
            fov_y_radians: 45.0_f32.to_radians(),
        }
    }

    pub fn for_biome_chunk_128() -> Self {
        Self {
            target: Vec3::new(64.0, 32.0, 64.0),
            yaw: 0.78,
            pitch: 0.52,
            distance: 135.0,
            fov_y_radians: 45.0_f32.to_radians(),
        }
    }

    pub(crate) fn for_biome_chunk(frame: BiomeChunkFrame, aspect: f32) -> Self {
        let side = BIOME_CHUNK_SIDE as f32;
        let height = frame.height as f32;
        let radius = Vec3::new(side, height, side).length() * 0.5;
        let base = Self::for_biome_chunk_128();
        let half_view_y = base.fov_y_radians * 0.5;
        let half_view_x = (half_view_y.tan() * aspect.max(0.1)).atan();
        Self {
            target: Vec3::new(side, height, side) * 0.5,
            distance: (radius / half_view_x.min(half_view_y).sin())
                .clamp(*BIOME_CHUNK_ZOOM_RANGE.start(), *BIOME_CHUNK_ZOOM_RANGE.end()),
            ..base
        }
    }

    pub fn for_mob() -> Self {
        Self {
            target: Vec3::new(0.0, 0.65, 0.0),
            yaw: 0.72,
            pitch: 0.40,
            distance: 3.2,
            fov_y_radians: 42.0_f32.to_radians(),
        }
    }

    pub fn eye_position(&self) -> Vec3 {
        let cos_p = self.pitch.cos();
        let offset = Vec3::new(
            self.distance * cos_p * self.yaw.cos(),
            self.distance * self.pitch.sin(),
            self.distance * cos_p * self.yaw.sin(),
        );
        self.target + offset
    }

    pub fn orbit(&mut self, delta_x: f32, delta_y: f32) {
        self.yaw += delta_x * 0.008;
        self.pitch = (self.pitch + delta_y * 0.008).clamp(-1.45, 1.45);
    }

    pub fn pan(&mut self, delta_x: f32, delta_y: f32) {
        let eye = self.eye_position();
        let forward = (self.target - eye).normalize_or_zero();
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward).normalize_or_zero();
        let scale = self.distance * 0.0022;
        self.target += (-right * delta_x + up * delta_y) * scale;
    }

    pub fn zoom(&mut self, delta: f32) {
        self.zoom_within(delta, DEFAULT_ZOOM_RANGE);
    }

    pub(crate) fn zoom_biome_chunk(&mut self, delta: f32) {
        self.zoom_within(delta, BIOME_CHUNK_ZOOM_RANGE);
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let view = Mat4::look_at_rh(self.eye_position(), self.target, Vec3::Y);
        let proj = Mat4::perspective_rh_gl(self.fov_y_radians, aspect.max(0.1), 0.05, 640.0);
        proj * view
    }

    pub fn screen_ray(&self, ndc_x: f32, ndc_y: f32, aspect: f32) -> (Vec3, Vec3) {
        let inv_vp = self.view_projection(aspect).inverse();
        let near_clip = inv_vp * Vec4::new(ndc_x, ndc_y, -1.0, 1.0);
        let far_clip = inv_vp * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
        let near_world = near_clip.truncate() / near_clip.w.max(1e-6);
        let far_world = far_clip.truncate() / far_clip.w.max(1e-6);
        let direction = (far_world - near_world).normalize_or_zero();
        (near_world, direction)
    }

    fn zoom_within(&mut self, delta: f32, range: std::ops::RangeInclusive<f32>) {
        let factor = (1.0 - delta * 0.12).max(0.1);
        self.distance = (self.distance * factor).clamp(*range.start(), *range.end());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BiomeChunkFrame {
    pub(crate) floor_y: i32,
    pub(crate) height: i32,
}

impl Default for BiomeChunkFrame {
    fn default() -> Self {
        Self {
            floor_y: 0,
            height: BIOME_CHUNK_MIN_BOX_HEIGHT,
        }
    }
}

impl BiomeChunkFrame {
    fn enclosing(lowest_terrain_y: i32, highest_y: i32) -> Self {
        let floor_y = (lowest_terrain_y - BIOME_CHUNK_VISIBLE_DEPTH)
            .max(0)
            .div_euclid(BIOME_CHUNK_BOX_STEP)
            * BIOME_CHUNK_BOX_STEP;
        let steps = (highest_y - floor_y).max(0) as u32;
        let height = steps.next_multiple_of(BIOME_CHUNK_BOX_STEP as u32) as i32;
        Self {
            floor_y,
            height: height.max(BIOME_CHUNK_MIN_BOX_HEIGHT),
        }
    }
}

#[derive(Default)]
struct BiomeChunkMeshCache {
    vertices: Vec<GlMeshVertex>,
    lines: Vec<GlLineVertex>,
    frame: BiomeChunkFrame,
    local_heights: Vec<i32>,
}

#[derive(Clone, Copy)]
struct TerrainStrata {
    surface: [f32; 4],
    subsurface: [f32; 4],
    deep: [f32; 4],
    subsurface_depth: i32,
}

impl Default for TerrainStrata {
    fn default() -> Self {
        Self {
            surface: [0.35, 0.65, 0.3, 1.0],
            subsurface: [0.5, 0.38, 0.25, 1.0],
            deep: [0.48, 0.5, 0.54, 1.0],
            subsurface_depth: 6,
        }
    }
}

impl TerrainStrata {
    fn wall_segments(
        self,
        bottom: i32,
        top: i32,
    ) -> impl Iterator<Item = (i32, i32, [f32; 4])> {
        let surface_floor = top - 1;
        let subsurface_floor = surface_floor - self.subsurface_depth;
        [
            (surface_floor, top, self.surface),
            (subsurface_floor, surface_floor, self.subsurface),
            (i32::MIN, subsurface_floor, self.deep),
        ]
        .into_iter()
        .map(move |(low, high, color)| (low.max(bottom), high, color))
        .filter(|(low, high, _)| low < high)
    }
}

#[derive(Default)]
struct StructureMeshCache {
    key: Option<(u64, Option<u32>)>,
    batches: BTreeMap<Option<TextureReference>, Vec<GlMeshVertex>>,
}

pub struct GlSceneRenderer {
    context: OffscreenGlContext,
    mesh_program: glow::Program,
    line_program: glow::Program,
    mesh_vao: glow::VertexArray,
    mesh_vbo: glow::Buffer,
    line_vao: glow::VertexArray,
    line_vbo: glow::Buffer,
    texture_handle: glow::Texture,
    biome_chunk_cache: BiomeChunkMeshCache,
    graph_chunk_cache: BiomeChunkMeshCache,
    structure_mesh_cache: StructureMeshCache,
}

impl GlSceneRenderer {
    pub fn create(width: u32, height: u32) -> Result<Self, String> {
        let context = OffscreenGlContext::create(width, height)?;
        context.make_current();
        let mesh_program = compile_program(&context.gl, MESH_VERTEX_SHADER, MESH_FRAGMENT_SHADER)?;
        let line_program = compile_program(&context.gl, LINE_VERTEX_SHADER, LINE_FRAGMENT_SHADER)?;

        let (mesh_vao, mesh_vbo, line_vao, line_vbo, texture_handle) = unsafe {
            let gl = &context.gl;
            let mesh_vao = gl.create_vertex_array()?;
            let mesh_vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(mesh_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(mesh_vbo));
            let stride = core::mem::size_of::<GlMeshVertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 12);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 2, glow::FLOAT, false, stride, 24);
            gl.enable_vertex_attrib_array(3);
            gl.vertex_attrib_pointer_f32(3, 4, glow::FLOAT, false, stride, 32);

            let line_vao = gl.create_vertex_array()?;
            let line_vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(line_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(line_vbo));
            let lstride = core::mem::size_of::<GlLineVertex>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, lstride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 4, glow::FLOAT, false, lstride, 12);

            let texture_handle = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture_handle));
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
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );

            (mesh_vao, mesh_vbo, line_vao, line_vbo, texture_handle)
        };

        Ok(Self {
            context,
            mesh_program,
            line_program,
            mesh_vao,
            mesh_vbo,
            line_vao,
            line_vbo,
            texture_handle,
            biome_chunk_cache: BiomeChunkMeshCache::default(),
            graph_chunk_cache: BiomeChunkMeshCache::default(),
            structure_mesh_cache: StructureMeshCache::default(),
        })
    }

    pub fn render_block_preview(
        &mut self,
        block: &BlockAsset,
        project: &ModProject,
        camera: &OrbitCamera,
        time_seconds: f64,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        self.context.ensure_size(width, height)?;
        self.context.bind_framebuffer();

        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let mvp = camera.view_projection(aspect);

        unsafe {
            let gl = &self.context.gl;
            gl.enable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.clear_color(0.11, 0.12, 0.15, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        }

        let mut grid_lines = Vec::new();
        push_floor_grid(&mut grid_lines, -1, 2, -1, 2, 0.0);
        push_axes(&mut grid_lines, Vec3::ZERO, 1.25);
        self.draw_lines(&grid_lines, mvp);

        match &block.mesh {
            BlockMeshSpec::Vmesh(path) => {
                if let Some(asset) = project.find_mesh(path)
                    && let Ok(parsed) = parse_vmesh(&asset.raw_bytes)
                {
                    let preview = vmesh_lod0_preview_vertices(&parsed);
                    let verts = to_gl_vertices(&preview);
                    self.draw_mesh(&verts, mvp, None, block.emission);
                }
            }
            BlockMeshSpec::BuiltinCube => {
                let preview = builtin_cube_preview_vertices();
                self.draw_textured_faces(&preview, block, project, mvp, time_seconds);
            }
            BlockMeshSpec::BuiltinInsetCube { inset } => {
                let preview = builtin_inset_cube_preview_vertices(*inset);
                self.draw_textured_faces(&preview, block, project, mvp, time_seconds);
            }
            BlockMeshSpec::BuiltinCross => {
                let preview = builtin_cross_preview_vertices();
                let texture = texture_frame_at(project, block.texture.primary(), time_seconds);
                let verts = to_gl_vertices(&preview);
                self.draw_mesh(&verts, mvp, texture.as_deref(), block.emission);
            }
        }

        Ok(self.context.read_bgra_top_down())
    }

    pub fn render_mob_rig_preview(
        &mut self,
        doc: Option<&vox_vpack::bbmodel::ParsedRigDocument>,
        animated_pose: Option<(
            &[vox_vpack::bbmodel::EvaluatedBonePose],
            &[u8; vox_vpack::bbmodel::MAX_STOPMOTION_SLOTS],
        )>,
        half_extents: [f32; 3],
        view_mode: usize,
        camera: &OrbitCamera,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        self.context.ensure_size(width, height)?;
        self.context.bind_framebuffer();

        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let mvp = camera.view_projection(aspect);

        unsafe {
            let gl = &self.context.gl;
            gl.enable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.clear_color(0.09, 0.10, 0.11, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        }

        let mut lines = Vec::new();
        push_floor_grid(&mut lines, -2, 3, -2, 3, 0.0);
        push_axes(&mut lines, Vec3::ZERO, 1.0);

        if let Some(rig) = doc {
            let preview = if let Some((poses, slot_frames)) = animated_pose {
                vox_vpack::bbmodel::rig_animated_preview_vertices(rig, poses, slot_frames)
            } else {
                vox_vpack::bbmodel::rig_preview_vertices(rig)
            };
            let decoded_textures: Vec<Option<TextureAsset>> = rig
                .textures
                .iter()
                .map(|tex| {
                    if tex.png_bytes.is_empty() {
                        return None;
                    }
                    let img = image::load_from_memory(&tex.png_bytes).ok()?.to_rgba8();
                    let (w, h) = img.dimensions();
                    let rgba_pixels = img.into_raw();
                    Some(TextureAsset {
                        logical_name: tex.name.clone(),
                        width: w,
                        height: h,
                        png_bytes: Vec::new(),
                        rgba_pixels,
                        average_rgba: [1.0, 1.0, 1.0, 1.0],
                    })
                })
                .collect();
            let mut untextured = Vec::new();
            let mut by_texture: Vec<Vec<GlMeshVertex>> = vec![Vec::new(); decoded_textures.len()];
            for tri in preview.chunks_exact(3) {
                let tag = tri[0].face_index;
                if tag != u32::MAX
                    && let Some(bucket) = by_texture.get_mut(tag as usize)
                    && decoded_textures
                        .get(tag as usize)
                        .is_some_and(Option::is_some)
                {
                    for v in tri {
                        bucket.push(GlMeshVertex {
                            position: v.position,
                            normal: v.normal,
                            uv: v.uv,
                            color: v.color,
                        });
                    }
                } else {
                    for v in tri {
                        untextured.push(GlMeshVertex {
                            position: v.position,
                            normal: v.normal,
                            uv: v.uv,
                            color: v.color,
                        });
                    }
                }
            }
            for (tex_idx, batch) in by_texture.iter().enumerate() {
                if !batch.is_empty()
                    && let Some(Some(tex_asset)) = decoded_textures.get(tex_idx)
                {
                    self.draw_mesh(batch, mvp, Some(tex_asset), [0.0, 0.0, 0.0]);
                }
            }
            if !untextured.is_empty() {
                self.draw_mesh(&untextured, mvp, None, [0.0, 0.0, 0.0]);
            }
            if view_mode == 1 {
                let skel = if let Some((poses, _)) = animated_pose {
                    vox_vpack::bbmodel::rig_animated_skeleton_lines(rig, poses)
                } else {
                    vox_vpack::bbmodel::rig_skeleton_lines(rig)
                };
                for (a, b) in skel {
                    lines.push(GlLineVertex {
                        position: a,
                        color: [0.95, 0.71, 0.27, 1.0],
                    });
                    lines.push(GlLineVertex {
                        position: b,
                        color: [0.95, 0.71, 0.27, 1.0],
                    });
                }
            }
        }
        if view_mode == 2 {
            let hx = half_extents[0].max(0.05);
            let hy = (half_extents[1] * 2.0).max(0.1);
            let hz = half_extents[2].max(0.05);
            let c = [0.42, 0.66, 1.0, 1.0];
            let corners = [
                [-hx, 0.0, -hz],
                [hx, 0.0, -hz],
                [hx, 0.0, hz],
                [-hx, 0.0, hz],
                [-hx, hy, -hz],
                [hx, hy, -hz],
                [hx, hy, hz],
                [-hx, hy, hz],
            ];
            let edges = [
                (0, 1),
                (1, 2),
                (2, 3),
                (3, 0),
                (4, 5),
                (5, 6),
                (6, 7),
                (7, 4),
                (0, 4),
                (1, 5),
                (2, 6),
                (3, 7),
            ];
            for (a, b) in edges {
                lines.push(GlLineVertex {
                    position: corners[a],
                    color: c,
                });
                lines.push(GlLineVertex {
                    position: corners[b],
                    color: c,
                });
            }
        }
        self.draw_lines(&lines, mvp);

        Ok(self.context.read_bgra_top_down())
    }

    pub fn render_structure_preview(
        &mut self,
        structure: &StaticStructureAsset,
        project: &ModProject,
        camera: &OrbitCamera,
        active_slice_y: Option<u32>,
        hover_voxel: Option<[i32; 3]>,
        hover_place: Option<[i32; 3]>,
        box_preview: Option<([i32; 3], [i32; 3])>,
        mesh_revision: Option<u64>,
        trigger_boxes: &[([i32; 3], [i32; 3], bool)],
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        self.context.ensure_size(width, height)?;
        self.context.bind_framebuffer();

        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let mvp = camera.view_projection(aspect);

        unsafe {
            let gl = &self.context.gl;
            gl.enable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.clear_color(0.10, 0.11, 0.14, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        }

        let sx = structure.size[0] as i32;
        let sy = structure.size[1] as i32;
        let sz = structure.size[2] as i32;

        let mut lines = Vec::new();
        push_floor_grid(&mut lines, 0, sx, 0, sz, 0.0);
        push_wire_box(
            &mut lines,
            Vec3::ZERO,
            Vec3::new(sx as f32, sy as f32, sz as f32),
            [0.35, 0.42, 0.55, 1.0],
        );
        push_axes(&mut lines, Vec3::ZERO, 1.5);

        let anchor = Vec3::new(
            -structure.anchor_offset[0] as f32 + 0.5,
            -structure.anchor_offset[1] as f32 + 0.05,
            -structure.anchor_offset[2] as f32 + 0.5,
        );
        push_wire_box(
            &mut lines,
            anchor - Vec3::splat(0.2),
            anchor + Vec3::splat(0.2),
            [1.0, 0.78, 0.2, 1.0],
        );

        if let Some(slice_y) = active_slice_y {
            let y_val = slice_y as f32;
            push_wire_box(
                &mut lines,
                Vec3::new(0.0, y_val, 0.0),
                Vec3::new(sx as f32, y_val + 0.02, sz as f32),
                [0.25, 0.85, 0.95, 1.0],
            );
        }

        let mesh_key = mesh_revision.map(|revision| (revision, active_slice_y));
        if mesh_key.is_none() || self.structure_mesh_cache.key != mesh_key {
            self.structure_mesh_cache = StructureMeshCache {
                key: mesh_key,
                batches: build_structure_textured_batches(structure, project, active_slice_y),
            };
        }
        for (reference, verts) in &self.structure_mesh_cache.batches {
            let texture = reference
                .as_ref()
                .and_then(|reference| texture_frame_at(project, reference, 0.0));
            self.draw_mesh(verts, mvp, texture.as_deref(), [0.0, 0.0, 0.0]);
        }

        if let Some(v) = hover_voxel {
            let min_p = Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32) - Vec3::splat(0.015);
            let max_p = min_p + Vec3::splat(1.03);
            push_wire_box(&mut lines, min_p, max_p, [1.0, 0.42, 0.32, 1.0]);
        }
        if let Some(p) = hover_place {
            let min_p = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32) - Vec3::splat(0.01);
            let max_p = min_p + Vec3::splat(1.02);
            push_wire_box(&mut lines, min_p, max_p, [0.35, 0.95, 0.55, 1.0]);
        }
        if let Some((a, b)) = box_preview {
            let min_p = Vec3::new(
                a[0].min(b[0]) as f32,
                a[1].min(b[1]) as f32,
                a[2].min(b[2]) as f32,
            );
            let max_p = Vec3::new(
                (a[0].max(b[0]) + 1) as f32,
                (a[1].max(b[1]) + 1) as f32,
                (a[2].max(b[2]) + 1) as f32,
            );
            push_wire_box(&mut lines, min_p, max_p, [0.95, 0.85, 0.25, 1.0]);
        }

        for &(first, last, is_selected) in trigger_boxes {
            let [min_p, max_p] = trigger_box_corners(first, last);
            let color = if is_selected {
                [0.95, 0.71, 0.27, 1.0]
            } else {
                [0.42, 0.66, 1.0, 1.0]
            };
            push_wire_box(&mut lines, min_p, max_p, color);
        }

        self.draw_lines(&lines, mvp);
        Ok(self.context.read_bgra_top_down())
    }

    pub(crate) fn biome_chunk_frame(&self) -> BiomeChunkFrame {
        self.biome_chunk_cache.frame
    }

    pub(crate) fn pick_biome_chunk(&self, origin: Vec3, direction: Vec3) -> Option<Vec3> {
        pick_terrain(&self.biome_chunk_cache.local_heights, origin, direction)
    }

    pub fn rebuild_biome_chunk_128(
        &mut self,
        project: &ModProject,
        biome_index: usize,
        params: &NoisePreviewParams,
    ) {
        self.biome_chunk_cache = build_biome_chunk_mesh(project, biome_index, params);
    }

    pub fn rebuild_graph_chunk_128(
        &mut self,
        project: &ModProject,
        graph_index: usize,
        params: &NoisePreviewParams,
        world_mode: bool,
    ) {
        const DIM: usize = 128;
        let documents: Vec<NoiseGraphDocument> = project
            .worldgen_graphs
            .iter()
            .map(|graph| graph.document.clone())
            .collect();
        let compiled = compile_noise_graphs(&documents).ok();
        let (globals, biome_defs, noise_layers) = build_vpack_biomes(project, params.seed);

        let origin_x = params.center_x.round() as i32 - 64;
        let origin_z = params.center_z.round() as i32 - 64;
        let scale = params.scale_blocks_per_pixel.max(0.25);

        let mut heights = vec![16i32; DIM * DIM];
        let mut top_colors = vec![[0.35f32, 0.65, 0.35, 1.0]; DIM * DIM];
        let mut wall_colors = vec![[0.45f32, 0.42, 0.38, 1.0]; DIM * DIM];

        let use_world_mode = world_mode
            && compiled.is_some()
            && !biome_defs.is_empty()
            && globals.terrain_graph_id != NOISE_GRAPH_INVALID_ID;

        if use_world_mode {
            let compiled_ref = compiled.as_ref().unwrap();
            let biome_colors: Vec<([f32; 4], [f32; 4], [f32; 4])> = project
                .biomes
                .iter()
                .map(|b| {
                    (
                        project.block_preview_color(&b.surface_block),
                        project.block_preview_color(&b.subsurface_block),
                        project.block_preview_color(&b.deep_block),
                    )
                })
                .collect();

            let max_world_y = (globals.sea_level + globals.height_scale).max(64.0);
            let sea_y_scaled =
                ((globals.sea_level / max_world_y).clamp(0.0, 1.0) * 60.0 + 2.0).round() as i32;

            for z in 0..DIM {
                let wz = origin_z + ((z as f32) * scale).round() as i32;
                for x in 0..DIM {
                    let wx = origin_x + ((x as f32) * scale).round() as i32;
                    let (col_h, col_b, _raw_h) = worldgen_column_topographic_cpu(
                        globals,
                        &biome_defs,
                        &noise_layers,
                        compiled_ref,
                        wx,
                        wz,
                    );
                    let idx = z * DIM + x;
                    let scaled_h = (((col_h as f32) / max_world_y).clamp(0.0, 1.0) * 60.0 + 2.0)
                        .round() as i32;
                    if (col_h as f32) < globals.sea_level {
                        let depth_ratio = ((globals.sea_level - col_h as f32)
                            / globals.sea_level.max(1.0))
                        .clamp(0.0, 1.0);
                        let water_top = [
                            0.10 + (1.0 - depth_ratio) * 0.12,
                            0.32 + (1.0 - depth_ratio) * 0.24,
                            0.62 + (1.0 - depth_ratio) * 0.22,
                            1.0,
                        ];
                        let water_wall = [
                            water_top[0] * 0.72,
                            water_top[1] * 0.72,
                            water_top[2] * 0.72,
                            1.0,
                        ];
                        heights[idx] = sea_y_scaled.clamp(2, 62);
                        top_colors[idx] = water_top;
                        wall_colors[idx] = water_wall;
                    } else {
                        let b_idx = (col_b as usize).min(biome_colors.len().saturating_sub(1));
                        let (surf, sub, _deep) = biome_colors.get(b_idx).copied().unwrap_or((
                            [0.35, 0.65, 0.30, 1.0],
                            [0.50, 0.38, 0.25, 1.0],
                            [0.48, 0.50, 0.54, 1.0],
                        ));
                        heights[idx] = scaled_h.clamp(2, 62);
                        top_colors[idx] = surf;
                        wall_colors[idx] = sub;
                    }
                }
            }
        } else {
            let selected_graph_id = project
                .worldgen_graphs
                .get(graph_index)
                .map(|g| g.document.id.as_str());
            let selected_compiled_idx = compiled
                .as_ref()
                .zip(selected_graph_id)
                .map(|(c, id)| c.find_graph_id(id))
                .unwrap_or(NOISE_GRAPH_INVALID_ID);

            let mut raw_values = vec![0.0f32; DIM * DIM];
            let mut min_v = f32::INFINITY;
            let mut max_v = f32::NEG_INFINITY;

            for z in 0..DIM {
                let wz = params.center_z + (z as f32 - 64.0) * scale;
                for x in 0..DIM {
                    let wx = params.center_x + (x as f32 - 64.0) * scale;
                    let val = if let Some(compiled_ref) = compiled.as_ref()
                        && selected_compiled_idx != NOISE_GRAPH_INVALID_ID
                    {
                        let context = GraphEvalContext {
                            raw_x: wx,
                            raw_z: wz,
                            warped_x: wx,
                            warped_z: wz,
                            base_height: params.graph_context_base_height,
                            eroded_height: params.graph_context_eroded_height,
                            temperature: params.graph_context_temperature,
                            humidity: params.graph_context_humidity,
                            ..GraphEvalContext::default()
                        };
                        eval_graph_value_cpu(
                            compiled_ref,
                            selected_compiled_idx,
                            params.seed,
                            context,
                        )
                    } else {
                        0.0
                    };
                    let idx = z * DIM + x;
                    raw_values[idx] = val;
                    min_v = min_v.min(val);
                    max_v = max_v.max(val);
                }
            }

            let span = (max_v - min_v).max(1e-4);
            for idx in 0..(DIM * DIM) {
                let norm = ((raw_values[idx] - min_v) / span).clamp(0.0, 1.0);
                let h = (4.0 + norm * 54.0).round() as i32;
                let top_c = graph_topographic_color(norm);
                let wall_c = [
                    (top_c[0] * 0.72).clamp(0.0, 1.0),
                    (top_c[1] * 0.72).clamp(0.0, 1.0),
                    (top_c[2] * 0.72).clamp(0.0, 1.0),
                    1.0,
                ];
                heights[idx] = h;
                top_colors[idx] = top_c;
                wall_colors[idx] = wall_c;
            }
        }

        let mut vertices = Vec::with_capacity(DIM * DIM * 12);
        for z in 0..DIM {
            for x in 0..DIM {
                let idx = z * DIM + x;
                let h = heights[idx];
                let top_c = top_colors[idx];
                let wall_c = wall_colors[idx];
                let fx = x as f32;
                let fy = h as f32;
                let fz = z as f32;

                push_colored_quad(
                    &mut vertices,
                    [
                        [fx, fy, fz + 1.0],
                        [fx + 1.0, fy, fz + 1.0],
                        [fx + 1.0, fy, fz],
                        [fx, fy, fz],
                    ],
                    [0.0, 1.0, 0.0],
                    top_c,
                );

                let neighbors: [(isize, isize, [f32; 3], [[f32; 2]; 2]); 4] = [
                    (
                        1,
                        0,
                        [1.0, 0.0, 0.0],
                        [[fx + 1.0, fz + 1.0], [fx + 1.0, fz]],
                    ),
                    (-1, 0, [-1.0, 0.0, 0.0], [[fx, fz], [fx, fz + 1.0]]),
                    (
                        0,
                        1,
                        [0.0, 0.0, 1.0],
                        [[fx, fz + 1.0], [fx + 1.0, fz + 1.0]],
                    ),
                    (0, -1, [0.0, 0.0, -1.0], [[fx + 1.0, fz], [fx, fz]]),
                ];
                for (dx, dz, normal, edge) in neighbors {
                    let nx = x as isize + dx;
                    let nz = z as isize + dz;
                    let nh = if nx >= 0 && nx < DIM as isize && nz >= 0 && nz < DIM as isize {
                        heights[(nz as usize) * DIM + (nx as usize)]
                    } else {
                        0
                    };
                    if nh < h {
                        let y0 = nh as f32;
                        let y1 = fy;
                        push_colored_quad(
                            &mut vertices,
                            [
                                [edge[0][0], y0, edge[0][1]],
                                [edge[1][0], y0, edge[1][1]],
                                [edge[1][0], y1, edge[1][1]],
                                [edge[0][0], y1, edge[0][1]],
                            ],
                            normal,
                            wall_c,
                        );
                    }
                }
            }
        }

        let mut lines = Vec::new();
        push_wire_box(
            &mut lines,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(128.0, 64.0, 128.0),
            [0.32, 0.38, 0.50, 1.0],
        );
        push_axes(&mut lines, Vec3::ZERO, 12.0);

        self.graph_chunk_cache.vertices = vertices;
        self.graph_chunk_cache.lines = lines;
    }

    pub fn render_graph_chunk_128(
        &mut self,
        width: u32,
        height: u32,
        camera: &OrbitCamera,
    ) -> Result<Vec<u8>, String> {
        self.context.ensure_size(width, height)?;
        self.context.bind_framebuffer();

        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let mvp = camera.view_projection(aspect);

        unsafe {
            let gl = &self.context.gl;
            gl.enable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.clear_color(0.08, 0.10, 0.14, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        }

        let vertices = std::mem::take(&mut self.graph_chunk_cache.vertices);
        let lines = std::mem::take(&mut self.graph_chunk_cache.lines);
        self.draw_mesh(&vertices, mvp, None, [0.0, 0.0, 0.0]);
        self.draw_lines(&lines, mvp);
        self.graph_chunk_cache.vertices = vertices;
        self.graph_chunk_cache.lines = lines;

        Ok(self.context.read_bgra_top_down())
    }

    pub fn render_biome_chunk_128_preview(
        &mut self,
        camera: &OrbitCamera,
        show_anchor: bool,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        self.context.ensure_size(width, height)?;
        self.context.bind_framebuffer();

        let aspect = (width.max(1) as f32) / (height.max(1) as f32);
        let mvp = camera.view_projection(aspect);

        unsafe {
            let gl = &self.context.gl;
            gl.enable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.clear_color(0.09, 0.11, 0.15, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
        }

        self.draw_mesh(&self.biome_chunk_cache.vertices, mvp, None, [0.0, 0.0, 0.0]);
        self.draw_lines(&self.biome_chunk_cache.lines, mvp);
        if show_anchor {
            let mut anchor_lines = Vec::new();
            push_anchor_marker(&mut anchor_lines, camera.target, camera.distance * 0.03);
            unsafe {
                self.context.gl.disable(glow::DEPTH_TEST);
            }
            self.draw_lines(&anchor_lines, mvp);
            unsafe {
                self.context.gl.enable(glow::DEPTH_TEST);
            }
        }
        Ok(self.context.read_bgra_top_down())
    }

    fn draw_textured_faces(
        &self,
        preview: &[PreviewVertex],
        block: &BlockAsset,
        project: &ModProject,
        mvp: Mat4,
        time_seconds: f64,
    ) {
        let faces = block.texture.faces();
        for face in 0..6u32 {
            let face_verts: Vec<GlMeshVertex> = preview
                .iter()
                .filter(|v| v.face_index == face)
                .map(|v| GlMeshVertex {
                    position: v.position,
                    normal: v.normal,
                    uv: v.uv,
                    color: v.color,
                })
                .collect();
            if face_verts.is_empty() {
                continue;
            }
            let texture = texture_frame_at(project, faces[face as usize], time_seconds);
            self.draw_mesh(&face_verts, mvp, texture.as_deref(), block.emission);
        }
    }

    fn draw_mesh(
        &self,
        vertices: &[GlMeshVertex],
        mvp: Mat4,
        texture: Option<&TextureAsset>,
        emission: [f32; 3],
    ) {
        if vertices.is_empty() {
            return;
        }
        unsafe {
            let gl = &self.context.gl;
            gl.use_program(Some(self.mesh_program));
            if let Some(loc) = gl.get_uniform_location(self.mesh_program, "u_mvp") {
                gl.uniform_matrix_4_f32_slice(Some(&loc), false, &mvp.to_cols_array());
            }
            if let Some(loc) = gl.get_uniform_location(self.mesh_program, "u_emission") {
                gl.uniform_3_f32(Some(&loc), emission[0], emission[1], emission[2]);
            }
            let use_tex = if let Some(tex) = texture {
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.texture_handle));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    tex.width as i32,
                    tex.height as i32,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&tex.rgba_pixels)),
                );
                if let Some(loc) = gl.get_uniform_location(self.mesh_program, "u_texture") {
                    gl.uniform_1_i32(Some(&loc), 0);
                }
                1
            } else {
                0
            };
            if let Some(loc) = gl.get_uniform_location(self.mesh_program, "u_use_texture") {
                gl.uniform_1_i32(Some(&loc), use_tex);
            }

            gl.bind_vertex_array(Some(self.mesh_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.mesh_vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(vertices),
                glow::DYNAMIC_DRAW,
            );
            gl.draw_arrays(glow::TRIANGLES, 0, vertices.len() as i32);
        }
    }

    fn draw_lines(&self, vertices: &[GlLineVertex], mvp: Mat4) {
        if vertices.is_empty() {
            return;
        }
        unsafe {
            let gl = &self.context.gl;
            gl.use_program(Some(self.line_program));
            if let Some(loc) = gl.get_uniform_location(self.line_program, "u_mvp") {
                gl.uniform_matrix_4_f32_slice(Some(&loc), false, &mvp.to_cols_array());
            }
            gl.bind_vertex_array(Some(self.line_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.line_vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(vertices),
                glow::DYNAMIC_DRAW,
            );
            gl.draw_arrays(glow::LINES, 0, vertices.len() as i32);
        }
    }
}

impl Drop for GlSceneRenderer {
    fn drop(&mut self) {
        self.context.make_current();
        unsafe {
            let gl = &self.context.gl;
            gl.delete_program(self.mesh_program);
            gl.delete_program(self.line_program);
            gl.delete_vertex_array(self.mesh_vao);
            gl.delete_buffer(self.mesh_vbo);
            gl.delete_vertex_array(self.line_vao);
            gl.delete_buffer(self.line_vbo);
            gl.delete_texture(self.texture_handle);
        }
    }
}

fn to_gl_vertices(preview: &[PreviewVertex]) -> Vec<GlMeshVertex> {
    preview
        .iter()
        .map(|v| GlMeshVertex {
            position: v.position,
            normal: v.normal,
            uv: v.uv,
            color: v.color,
        })
        .collect()
}

fn build_structure_textured_batches(
    structure: &StaticStructureAsset,
    project: &ModProject,
    active_slice_y: Option<u32>,
) -> BTreeMap<Option<TextureReference>, Vec<GlMeshVertex>> {
    let mut batches: BTreeMap<Option<TextureReference>, Vec<GlMeshVertex>> = BTreeMap::new();
    let max_y = active_slice_y
        .map(|s| (s + 1).min(structure.size[1]))
        .unwrap_or(structure.size[1]);

    let face_defs: [([i32; 3], [f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [1, 0, 0],
            [1.0, 0.0, 0.0],
            [
                [1.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [1.0, 1.0, 1.0],
            ],
        ),
        (
            [-1, 0, 0],
            [-1.0, 0.0, 0.0],
            [
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 1.0],
                [0.0, 1.0, 0.0],
            ],
        ),
        (
            [0, 1, 0],
            [0.0, 1.0, 0.0],
            [
                [0.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
        ),
        (
            [0, -1, 0],
            [0.0, -1.0, 0.0],
            [
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
            ],
        ),
        (
            [0, 0, 1],
            [0.0, 0.0, 1.0],
            [
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ],
        ),
        (
            [0, 0, -1],
            [0.0, 0.0, -1.0],
            [
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
        ),
    ];
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut known_blocks: HashMap<&str, (Option<&BlockAsset>, [f32; 4])> = HashMap::new();

    for y in 0..max_y {
        for z in 0..structure.size[2] {
            for x in 0..structure.size[0] {
                let Some(block_name) = structure.get(x as i32, y as i32, z as i32) else {
                    continue;
                };
                let base = [x as f32, y as f32, z as f32];
                let (block_opt, fallback_color) =
                    *known_blocks.entry(block_name).or_insert_with(|| {
                        (
                            project.find_block(block_name),
                            project.block_preview_color(block_name),
                        )
                    });

                if let Some(block) = block_opt
                    && let BlockMeshSpec::Vmesh(path) = &block.mesh
                    && let Some(mesh_asset) = project.find_mesh(path)
                    && let Ok(parsed) = parse_vmesh(&mesh_asset.raw_bytes)
                {
                    let entry = batches.entry(None).or_default();
                    for v in vmesh_lod0_preview_vertices(&parsed) {
                        entry.push(GlMeshVertex {
                            position: [
                                base[0] + v.position[0],
                                base[1] + v.position[1],
                                base[2] + v.position[2],
                            ],
                            normal: v.normal,
                            uv: [0.0, 0.0],
                            color: v.color,
                        });
                    }
                    continue;
                }

                let face_textures = block_opt.map(|block| block.texture.faces());

                for (face_idx, &(neighbor, normal, corners)) in face_defs.iter().enumerate() {
                    let nx = x as i32 + neighbor[0];
                    let ny = y as i32 + neighbor[1];
                    let nz = z as i32 + neighbor[2];
                    let occluded = ny < max_y as i32 && structure.get(nx, ny, nz).is_some();
                    if occluded {
                        continue;
                    }
                    let tex_key = face_textures.and_then(|ft| {
                        let reference = ft[face_idx];
                        project
                            .find_texture(&reference.name)
                            .is_some()
                            .then(|| reference.clone())
                    });
                    let vert_color = if tex_key.is_some() {
                        [1.0, 1.0, 1.0, 1.0]
                    } else {
                        fallback_color
                    };
                    let entry = batches.entry(tex_key).or_default();
                    for &idx in &[0usize, 1, 2, 0, 2, 3] {
                        let c = corners[idx];
                        entry.push(GlMeshVertex {
                            position: [base[0] + c[0], base[1] + c[1], base[2] + c[2]],
                            normal,
                            uv: uvs[idx],
                            color: vert_color,
                        });
                    }
                }
            }
        }
    }
    batches
}

fn push_colored_quad(
    out: &mut Vec<GlMeshVertex>,
    corners: [[f32; 3]; 4],
    normal: [f32; 3],
    color: [f32; 4],
) {
    for &idx in &[0usize, 1, 2, 0, 2, 3] {
        out.push(GlMeshVertex {
            position: corners[idx],
            normal,
            uv: [0.0, 0.0],
            color,
        });
    }
}

fn build_biome_chunk_mesh(
    project: &ModProject,
    biome_index: usize,
    params: &NoisePreviewParams,
) -> BiomeChunkMeshCache {
    let sampler = BiomeColumnSampler::new(project, biome_index, params);
    let origin_x = params.center_x.round() as i32 - BIOME_CHUNK_SIDE as i32 / 2;
    let origin_z = params.center_z.round() as i32 - BIOME_CHUNK_SIDE as i32 / 2;
    let columns: Vec<(i32, usize)> = (0..BIOME_CHUNK_SIDE * BIOME_CHUNK_SIDE)
        .map(|index| {
            let world_x = origin_x + (index % BIOME_CHUNK_SIDE) as i32;
            let world_z = origin_z + (index / BIOME_CHUNK_SIDE) as i32;
            let (height, column_biome) = sampler.sample([world_x as f32, world_z as f32]);
            (height.round() as i32, column_biome)
        })
        .collect();
    let lowest_terrain_y = columns.iter().map(|column| column.0).min().unwrap_or(0);
    let highest_terrain_y = columns.iter().map(|column| column.0).max().unwrap_or(0);
    let floor_y = BiomeChunkFrame::enclosing(lowest_terrain_y, highest_terrain_y).floor_y;
    let local_heights: Vec<i32> = columns.iter().map(|column| column.0 - floor_y).collect();

    let strata: Vec<TerrainStrata> = project
        .biomes
        .iter()
        .map(|biome| TerrainStrata {
            surface: project.block_preview_color(&biome.surface_block),
            subsurface: project.block_preview_color(&biome.subsurface_block),
            deep: project.block_preview_color(&biome.deep_block),
            subsurface_depth: biome.subsurface_depth.max(1) as i32,
        })
        .collect();

    let mut vertices = Vec::with_capacity(columns.len() * 12);
    for z in 0..BIOME_CHUNK_SIDE {
        for x in 0..BIOME_CHUNK_SIDE {
            let index = z * BIOME_CHUNK_SIDE + x;
            let column_strata = strata.get(columns[index].1).copied().unwrap_or_default();
            push_terrain_column(&mut vertices, &local_heights, x, z, column_strata);
        }
    }
    let side = BIOME_CHUNK_SIDE as f32;
    push_colored_quad(
        &mut vertices,
        [[0.0, 0.0, 0.0], [side, 0.0, 0.0], [side, 0.0, side], [0.0, 0.0, side]],
        [0.0, -1.0, 0.0],
        strata
            .get(biome_index)
            .copied()
            .unwrap_or_default()
            .deep,
    );

    let last_column = BIOME_CHUNK_SIDE as i32 - 1;
    for cell_z in origin_z.div_euclid(STRUCTURE_CELL_SIZE)
        ..=(origin_z + last_column).div_euclid(STRUCTURE_CELL_SIZE)
    {
        for cell_x in origin_x.div_euclid(STRUCTURE_CELL_SIZE)
            ..=(origin_x + last_column).div_euclid(STRUCTURE_CELL_SIZE)
        {
            let candidate = structure_cell_candidate(params.seed, cell_x, cell_z);
            let local_x = cell_x * STRUCTURE_CELL_SIZE + candidate.local_x - origin_x;
            let local_z = cell_z * STRUCTURE_CELL_SIZE + candidate.local_z - origin_z;
            if !(0..=last_column).contains(&local_x) || !(0..=last_column).contains(&local_z) {
                continue;
            }
            let (terrain_y, column_biome) =
                columns[local_z as usize * BIOME_CHUNK_SIDE + local_x as usize];
            let Some(biome) = project.biomes.get(column_biome) else {
                continue;
            };
            let mut accumulated_chance = 0u32;
            let chosen_spawn = biome.structures.iter().find(|spawn| {
                accumulated_chance = accumulated_chance.saturating_add(spawn.chance_per_mille);
                candidate.roll_per_mille < accumulated_chance
                    && (spawn.min_terrain_y..=spawn.max_terrain_y).contains(&terrain_y)
            });
            if let Some(structure) = chosen_spawn.and_then(|spawn| {
                project
                    .static_structures
                    .iter()
                    .find(|structure| structure.name == spawn.structure)
            }) {
                append_static_structure_colored(
                    &mut vertices,
                    structure,
                    project,
                    [
                        local_x + structure.anchor_offset[0],
                        terrain_y - floor_y + structure.anchor_offset[1],
                        local_z + structure.anchor_offset[2],
                    ],
                );
            }
        }
    }

    let highest_vertex = vertices
        .iter()
        .map(|vertex| vertex.position[1])
        .fold(0.0f32, f32::max);
    let frame =
        BiomeChunkFrame::enclosing(lowest_terrain_y, floor_y + highest_vertex.ceil() as i32);
    let mut lines = Vec::new();
    push_wire_box(
        &mut lines,
        Vec3::ZERO,
        Vec3::new(side, frame.height as f32, side),
        [0.32, 0.38, 0.50, 1.0],
    );
    push_axes(&mut lines, Vec3::ZERO, 12.0);

    BiomeChunkMeshCache {
        vertices,
        lines,
        frame,
        local_heights,
    }
}

fn push_terrain_column(
    out: &mut Vec<GlMeshVertex>,
    local_heights: &[i32],
    x: usize,
    z: usize,
    strata: TerrainStrata,
) {
    let height = local_heights[z * BIOME_CHUNK_SIDE + x];
    let offset = [x as f32, z as f32];
    for (normal, corners) in VOXEL_FACES {
        let normal_vector = normal.map(|component| component as f32);
        if normal[1] < 0 {
            continue;
        }
        if normal[1] > 0 {
            push_colored_quad(
                out,
                corners.map(|corner| {
                    [offset[0] + corner[0], height as f32, offset[1] + corner[2]]
                }),
                normal_vector,
                strata.surface,
            );
            continue;
        }
        let neighbor_height =
            terrain_height_at(local_heights, x as i32 + normal[0], z as i32 + normal[2])
                .unwrap_or(0);
        for (bottom, top, color) in strata.wall_segments(neighbor_height, height) {
            push_colored_quad(
                out,
                corners.map(|corner| {
                    [
                        offset[0] + corner[0],
                        if corner[1] > 0.5 { top as f32 } else { bottom as f32 },
                        offset[1] + corner[2],
                    ]
                }),
                normal_vector,
                color,
            );
        }
    }
}

fn terrain_height_at(local_heights: &[i32], x: i32, z: i32) -> Option<i32> {
    let side = BIOME_CHUNK_SIDE as i32;
    if !(0..side).contains(&x) || !(0..side).contains(&z) {
        return None;
    }
    local_heights.get((z * side + x) as usize).copied()
}

fn pick_terrain(local_heights: &[i32], origin: Vec3, direction: Vec3) -> Option<Vec3> {
    let reach = origin.length() + BIOME_CHUNK_SIDE as f32 * 2.0;
    let step_count = (reach / BIOME_CHUNK_PICK_STEP) as u32;
    (0..step_count)
        .map(|step| origin + direction * (step as f32 * BIOME_CHUNK_PICK_STEP))
        .find(|position| {
            position.y >= 0.0
                && terrain_height_at(
                    local_heights,
                    position.x.floor() as i32,
                    position.z.floor() as i32,
                )
                .is_some_and(|height| position.y <= height as f32)
        })
}

fn append_static_structure_colored(
    out: &mut Vec<GlMeshVertex>,
    structure: &StaticStructureAsset,
    project: &ModProject,
    origin: [i32; 3],
) {
    let visible_block = |cell: [i32; 3]| {
        let inside_box = cell[1] + origin[1] >= 0
            && (0..BIOME_CHUNK_SIDE as i32).contains(&(cell[0] + origin[0]))
            && (0..BIOME_CHUNK_SIDE as i32).contains(&(cell[2] + origin[2]));
        inside_box
            .then(|| structure.get(cell[0], cell[1], cell[2]))
            .flatten()
    };
    for y in 0..structure.size[1] as i32 {
        for z in 0..structure.size[2] as i32 {
            for x in 0..structure.size[0] as i32 {
                let Some(block_name) = visible_block([x, y, z]) else {
                    continue;
                };
                let color = project.block_preview_color(block_name);
                let base = [origin[0] + x, origin[1] + y, origin[2] + z];
                for (normal, corners) in VOXEL_FACES {
                    if visible_block([x + normal[0], y + normal[1], z + normal[2]]).is_some() {
                        continue;
                    }
                    push_colored_quad(
                        out,
                        corners.map(|corner| {
                            [
                                base[0] as f32 + corner[0],
                                base[1] as f32 + corner[1],
                                base[2] as f32 + corner[2],
                            ]
                        }),
                        normal.map(|component| component as f32),
                        color,
                    );
                }
            }
        }
    }
}

fn push_anchor_marker(out: &mut Vec<GlLineVertex>, center: Vec3, half_length: f32) {
    let color = [0.95, 0.71, 0.27, 1.0];
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        for end in [-half_length, half_length] {
            out.push(GlLineVertex {
                position: (center + axis * end).to_array(),
                color,
            });
        }
    }
}

fn push_floor_grid(
    out: &mut Vec<GlLineVertex>,
    min_x: i32,
    max_x: i32,
    min_z: i32,
    max_z: i32,
    y: f32,
) {
    let color = [0.24, 0.27, 0.34, 1.0];
    for x in min_x..=max_x {
        out.push(GlLineVertex {
            position: [x as f32, y, min_z as f32],
            color,
        });
        out.push(GlLineVertex {
            position: [x as f32, y, max_z as f32],
            color,
        });
    }
    for z in min_z..=max_z {
        out.push(GlLineVertex {
            position: [min_x as f32, y, z as f32],
            color,
        });
        out.push(GlLineVertex {
            position: [max_x as f32, y, z as f32],
            color,
        });
    }
}

fn push_axes(out: &mut Vec<GlLineVertex>, origin: Vec3, length: f32) {
    let axes = [
        (Vec3::X * length, [0.92, 0.30, 0.30, 1.0]),
        (Vec3::Y * length, [0.30, 0.88, 0.42, 1.0]),
        (Vec3::Z * length, [0.32, 0.56, 0.96, 1.0]),
    ];
    for (dir, color) in axes {
        out.push(GlLineVertex {
            position: origin.to_array(),
            color,
        });
        out.push(GlLineVertex {
            position: (origin + dir).to_array(),
            color,
        });
    }
}

fn trigger_box_corners(first: [i32; 3], last: [i32; 3]) -> [Vec3; 2] {
    let min_p = Vec3::from_array(first.map(|axis| axis as f32)) - Vec3::splat(0.03);
    let max_p = Vec3::from_array(last.map(|axis| axis as f32 + 1.0)) + Vec3::splat(0.03);
    [min_p, max_p]
}

fn push_wire_box(out: &mut Vec<GlLineVertex>, min_p: Vec3, max_p: Vec3, color: [f32; 4]) {
    let corners = [
        [min_p.x, min_p.y, min_p.z],
        [max_p.x, min_p.y, min_p.z],
        [max_p.x, min_p.y, max_p.z],
        [min_p.x, min_p.y, max_p.z],
        [min_p.x, max_p.y, min_p.z],
        [max_p.x, max_p.y, min_p.z],
        [max_p.x, max_p.y, max_p.z],
        [min_p.x, max_p.y, max_p.z],
    ];
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    for (a, b) in edges {
        out.push(GlLineVertex {
            position: corners[a],
            color,
        });
        out.push(GlLineVertex {
            position: corners[b],
            color,
        });
    }
}

fn compile_program(
    gl: &glow::Context,
    vertex_src: &str,
    fragment_src: &str,
) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        let vs = gl.create_shader(glow::VERTEX_SHADER)?;
        gl.shader_source(vs, vertex_src);
        gl.compile_shader(vs);
        if !gl.get_shader_compile_status(vs) {
            let log = gl.get_shader_info_log(vs);
            gl.delete_shader(vs);
            return Err(format!("vertex shader: {log}"));
        }
        let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
        gl.shader_source(fs, fragment_src);
        gl.compile_shader(fs);
        if !gl.get_shader_compile_status(fs) {
            let log = gl.get_shader_info_log(fs);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            return Err(format!("fragment shader: {log}"));
        }
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !gl.get_program_link_status(program) {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(format!("link shader: {log}"));
        }
        Ok(program)
    }
}

fn graph_topographic_color(norm: f32) -> [f32; 4] {
    let stops: &[(f32, [f32; 3])] = &[
        (0.00, [0.14, 0.30, 0.58]),
        (0.22, [0.20, 0.52, 0.72]),
        (0.32, [0.30, 0.66, 0.36]),
        (0.62, [0.52, 0.70, 0.34]),
        (0.80, [0.54, 0.50, 0.46]),
        (1.00, [0.94, 0.96, 0.99]),
    ];
    for window in stops.windows(2) {
        let (t0, c0) = window[0];
        let (t1, c1) = window[1];
        if norm >= t0 && norm <= t1 {
            let local = (norm - t0) / (t1 - t0).max(1e-5);
            return [
                c0[0] + (c1[0] - c0[0]) * local,
                c0[1] + (c1[1] - c0[1]) * local,
                c0[2] + (c1[2] - c0[2]) * local,
                1.0,
            ];
        }
    }
    [0.94, 0.96, 0.99, 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gl_scene_renderer_renders_block_and_structure() {
        let project = ModProject::new_starter();
        let mut renderer = GlSceneRenderer::create(128, 128).expect("criar GlSceneRenderer");
        let block_cam = OrbitCamera::for_block();
        let block_pixels = renderer
            .render_block_preview(&project.blocks[0], &project, &block_cam, 0.0, 128, 128)
            .expect("render bloco");
        assert_eq!(block_pixels.len(), 128 * 128 * 4);

        let struct_cam = OrbitCamera::for_structure(project.static_structures[0].size);
        let struct_pixels = renderer
            .render_structure_preview(
                &project.static_structures[0],
                &project,
                &struct_cam,
                None,
                None,
                None,
                None,
                None,
                &[],
                128,
                128,
            )
            .expect("render estrutura");
        assert_eq!(struct_pixels.len(), 128 * 128 * 4);
        let outlined_pixels = renderer
            .render_structure_preview(
                &project.static_structures[0],
                &project,
                &struct_cam,
                None,
                None,
                None,
                None,
                None,
                &[([0, 0, 0], [2, 2, 2], true)],
                128,
                128,
            )
            .expect("render caixa de som");
        assert_ne!(struct_pixels, outlined_pixels);

        renderer.rebuild_biome_chunk_128(&project, 0, &NoisePreviewParams::default());
        let chunk_cam = OrbitCamera::for_biome_chunk_128();
        let chunk_pixels = renderer
            .render_biome_chunk_128_preview(&chunk_cam, true, 128, 128)
            .expect("render chunk 128x128");
        assert_eq!(chunk_pixels.len(), 128 * 128 * 4);
    }

    #[test]
    fn gl_scene_renderer_renders_graph_chunk_128() {
        let project = ModProject::new_starter();
        let mut renderer = GlSceneRenderer::create(128, 128).expect("criar GlSceneRenderer");
        let cam = OrbitCamera::for_biome_chunk_128();
        let params = NoisePreviewParams::default();

        renderer.rebuild_graph_chunk_128(&project, 0, &params, false);
        let isolated_pixels = renderer
            .render_graph_chunk_128(128, 128, &cam)
            .expect("render graph chunk isolado");
        assert_eq!(isolated_pixels.len(), 128 * 128 * 4);

        renderer.rebuild_graph_chunk_128(&project, 0, &params, true);
        let world_pixels = renderer
            .render_graph_chunk_128(128, 128, &cam)
            .expect("render graph chunk mundo");
        assert_eq!(world_pixels.len(), 128 * 128 * 4);
    }

    fn preview_project(base_height: f32, amplitude: f32) -> ModProject {
        let mut project = ModProject::new_starter();
        let biome = &mut project.biomes[0];
        biome.base_height = base_height;
        for layer in &mut biome.layers {
            layer.amplitude = amplitude;
        }
        project
    }

    fn assert_mesh_inside_frame(mesh: &BiomeChunkMeshCache) {
        let side = BIOME_CHUNK_SIDE as f32;
        assert!(!mesh.vertices.is_empty());
        for vertex in &mesh.vertices {
            let [x, y, z] = vertex.position;
            assert!((0.0..=side).contains(&x), "x fora da caixa: {x}");
            assert!((0.0..=side).contains(&z), "z fora da caixa: {z}");
            assert!(
                (0.0..=mesh.frame.height as f32).contains(&y),
                "y fora da caixa: {y} de {:?}",
                mesh.frame
            );
        }
    }

    #[test]
    fn biome_chunk_stays_inside_bounding_box_at_any_height() {
        for (base_height, amplitude) in [(1.0, 2.0), (60.0, 8.0), (237.0, 3.0), (400.0, 150.0)] {
            let project = preview_project(base_height, amplitude);
            let mesh = build_biome_chunk_mesh(&project, 0, &NoisePreviewParams::default());
            assert_mesh_inside_frame(&mesh);
        }
    }

    #[test]
    fn core_biomes_stay_inside_bounding_box() {
        let core_directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/core");
        let project = crate::io::load_mod_directory(&core_directory).expect("carregar mods/core");
        for mode in [
            crate::noise_preview::NoisePreviewMode::IsolatedBiome,
            crate::noise_preview::NoisePreviewMode::MultiBiomeWorld,
        ] {
            let params = NoisePreviewParams {
                mode,
                ..NoisePreviewParams::default()
            };
            for biome_index in 0..project.biomes.len() {
                assert_mesh_inside_frame(&build_biome_chunk_mesh(&project, biome_index, &params));
            }
        }
    }

    #[test]
    fn biome_chunk_changes_with_seed() {
        let project = preview_project(200.0, 20.0);
        let heights_for_seed = |seed| {
            let params = NoisePreviewParams {
                seed,
                ..NoisePreviewParams::default()
            };
            build_biome_chunk_mesh(&project, 0, &params).local_heights
        };
        assert_eq!(heights_for_seed(7), heights_for_seed(7));
        assert_ne!(heights_for_seed(7), heights_for_seed(8));
    }

    #[test]
    fn picking_terrain_returns_the_surface_under_the_ray() {
        let heights = vec![20; BIOME_CHUNK_SIDE * BIOME_CHUNK_SIDE];
        let hit = pick_terrain(&heights, Vec3::new(40.5, 100.0, 30.5), Vec3::NEG_Y)
            .expect("raio acerta o terreno");
        assert!((hit - Vec3::new(40.5, 20.0, 30.5)).length() <= BIOME_CHUNK_PICK_STEP);
        assert!(pick_terrain(&heights, Vec3::new(-40.0, 100.0, 30.0), Vec3::NEG_Y).is_none());
    }

    #[test]
    fn panning_moves_the_anchor_parallel_to_the_screen() {
        let mut camera = OrbitCamera::for_biome_chunk(BiomeChunkFrame::default(), 1.0);
        let before = camera;
        camera.pan(120.0, 45.0);
        let shift = camera.target - before.target;
        let view_direction = (before.target - before.eye_position()).normalize();
        assert!(shift.length() > 1.0);
        assert!(shift.dot(view_direction).abs() < 1e-3);
        assert!(shift.x.abs() > 1.0 && shift.z.abs() > 1.0);
    }
}
