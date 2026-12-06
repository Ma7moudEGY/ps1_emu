//! Minimal immediate-mode overlay renderer: solid rectangles plus 8x8 bitmap
//! text, drawn in physical pixels over the emulator output.
//!
//! The whole overlay is one triangle list with a per-vertex colour and UV, so a
//! menu costs a single draw call. Solid rectangles use a negative U coordinate,
//! which the fragment shader treats as "full alpha"; text samples the font
//! atlas in the red channel.

use glow::HasContext;

use super::font;

const ATLAS_COLS: u32 = 16;
const ATLAS_ROWS: u32 = 6;
const CELL: u32 = 8;
const ATLAS_W: u32 = ATLAS_COLS * CELL;
const ATLAS_H: u32 = ATLAS_ROWS * CELL;
const FLOATS_PER_VERTEX: usize = 8;

#[derive(Clone, Copy)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
        Color {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }
}

struct RectQuad {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    color: Color,
}

struct TextRun {
    x: f32,
    y: f32,
    scale: f32,
    color: Color,
    text: String,
}

/// Draw commands collected by the menu for one frame.
#[derive(Default)]
pub struct DrawList {
    rects: Vec<RectQuad>,
    texts: Vec<TextRun>,
}

impl DrawList {
    pub fn new() -> DrawList {
        DrawList::default()
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Color) {
        if w > 0.0 && h > 0.0 {
            self.rects.push(RectQuad { x, y, w, h, color });
        }
    }

    pub fn text(&mut self, x: f32, y: f32, scale: f32, color: Color, text: impl Into<String>) {
        let text = text.into();
        if !text.is_empty() {
            self.texts.push(TextRun {
                x,
                y,
                scale,
                color,
                text,
            });
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rects.is_empty() && self.texts.is_empty()
    }
}

pub fn text_width(text: &str, scale: f32) -> f32 {
    text.chars().count() as f32 * CELL as f32 * scale
}

pub struct Ui {
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    font: glow::Texture,
    viewport_location: Option<glow::UniformLocation>,
    font_location: Option<glow::UniformLocation>,
    vertices: Vec<f32>,
}

impl Ui {
    pub fn new(gl: &glow::Context) -> Ui {
        let vertex = compile_shader(gl, include_str!("ui.vert"), glow::VERTEX_SHADER);
        let fragment = compile_shader(gl, include_str!("ui.frag"), glow::FRAGMENT_SHADER);
        let program = link_program(gl, &[vertex, fragment]);

        let atlas = build_atlas();

        unsafe {
            gl.detach_shader(program, vertex);
            gl.delete_shader(vertex);
            gl.detach_shader(program, fragment);
            gl.delete_shader(fragment);

            gl.use_program(Some(program));
            let viewport_location = gl.get_uniform_location(program, "u_viewport");
            let font_location = gl.get_uniform_location(program, "u_font");
            gl.uniform_1_i32(font_location.as_ref(), 0);

            let vao = gl.create_vertex_array().expect("failed_to_create_ui_vao");
            gl.bind_vertex_array(Some(vao));

            let vbo = gl.create_buffer().expect("failed_to_create_ui_buffer");
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));

            let stride = (FLOATS_PER_VERTEX * std::mem::size_of::<f32>()) as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(1, 2, glow::FLOAT, false, stride, 8);
            gl.enable_vertex_attrib_array(2);
            gl.vertex_attrib_pointer_f32(2, 4, glow::FLOAT, false, stride, 16);

            let font = gl.create_texture().expect("failed_to_create_font_texture");
            gl.bind_texture(glow::TEXTURE_2D, Some(font));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R8 as i32,
                ATLAS_W as i32,
                ATLAS_H as i32,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&atlas)),
            );
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);

            gl.bind_vertex_array(None);

            Ui {
                program,
                vao,
                vbo,
                font,
                viewport_location,
                font_location,
                vertices: Vec::new(),
            }
        }
    }

    pub fn draw(&mut self, gl: &glow::Context, width: f32, height: f32, list: &DrawList) {
        if width <= 0.0 || height <= 0.0 || list.is_empty() {
            return;
        }

        self.vertices.clear();

        for rect in &list.rects {
            push_quad(
                &mut self.vertices,
                rect.x,
                rect.y,
                rect.x + rect.w,
                rect.y + rect.h,
                -1.0,
                -1.0,
                -1.0,
                -1.0,
                rect.color,
            );
        }

        for run in &list.texts {
            push_text(&mut self.vertices, run);
        }

        if self.vertices.is_empty() {
            return;
        }

        unsafe {
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);

            gl.viewport(0, 0, width as i32, height as i32);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                as_bytes(&self.vertices),
                glow::STREAM_DRAW,
            );

            gl.uniform_2_f32(self.viewport_location.as_ref(), width, height);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.font));
            gl.uniform_1_i32(self.font_location.as_ref(), 0);

            gl.draw_arrays(
                glow::TRIANGLES,
                0,
                (self.vertices.len() / FLOATS_PER_VERTEX) as i32,
            );

            gl.bind_vertex_array(None);
            gl.disable(glow::BLEND);
        }
    }
}

fn build_atlas() -> Vec<u8> {
    let mut atlas = vec![0u8; (ATLAS_W * ATLAS_H) as usize];

    for index in 0..(font::LAST - font::FIRST + 1) as usize {
        let cell_x = index as u32 % ATLAS_COLS;
        let cell_y = index as u32 / ATLAS_COLS;

        for row in 0..8usize {
            let bits = font::GLYPHS[index * 8 + row];
            for column in 0..8usize {
                if bits & (1 << column) != 0 {
                    let x = cell_x * CELL + column as u32;
                    let y = cell_y * CELL + row as u32;
                    atlas[(y * ATLAS_W + x) as usize] = 255;
                }
            }
        }
    }

    atlas
}

fn push_text(vertices: &mut Vec<f32>, run: &TextRun) {
    let glyph_size = CELL as f32 * run.scale;
    let mut pen = run.x.round();
    let top = run.y.round();

    for ch in run.text.chars() {
        let code = ch as u32;
        if code < font::FIRST || code > font::LAST {
            pen += glyph_size;
            continue;
        }

        if ch != ' ' {
            let index = (code - font::FIRST) as u32;
            let column = index % ATLAS_COLS;
            let row = index / ATLAS_COLS;

            let u0 = (column * CELL) as f32 / ATLAS_W as f32;
            let u1 = ((column + 1) * CELL) as f32 / ATLAS_W as f32;
            // The atlas is uploaded top row first, so v=0 holds the glyph's
            // top; invert the mapping to keep the glyph upright on screen.
            let v0 = (row * CELL) as f32 / ATLAS_H as f32;
            let v1 = ((row + 1) * CELL) as f32 / ATLAS_H as f32;

            push_quad(
                vertices,
                pen,
                top,
                pen + glyph_size,
                top + glyph_size,
                u0,
                v0,
                u1,
                v1,
                run.color,
            );
        }

        pen += glyph_size;
    }
}

#[allow(clippy::too_many_arguments)]
fn push_quad(
    vertices: &mut Vec<f32>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    color: Color,
) {
    let mut vertex = |x: f32, y: f32, u: f32, v: f32| {
        vertices.extend_from_slice(&[x, y, u, v, color.r, color.g, color.b, color.a]);
    };

    vertex(x0, y0, u0, v0);
    vertex(x1, y0, u1, v0);
    vertex(x1, y1, u1, v1);

    vertex(x0, y0, u0, v0);
    vertex(x1, y1, u1, v1);
    vertex(x0, y1, u0, v1);
}

fn compile_shader(gl: &glow::Context, src: &str, kind: u32) -> glow::Shader {
    unsafe {
        let shader = gl.create_shader(kind).expect("failed_to_create_shader");
        gl.shader_source(shader, src);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            panic!("ui_shader_compilation_failed:\n{}", gl.get_shader_info_log(shader));
        }
        shader
    }
}

fn link_program(gl: &glow::Context, shaders: &[glow::Shader]) -> glow::Program {
    unsafe {
        let program = gl.create_program().expect("failed_to_create_program");
        for &shader in shaders {
            gl.attach_shader(program, shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            panic!("ui_program_linking_failed:\n{}", gl.get_program_info_log(program));
        }
        program
    }
}

fn as_bytes<T>(data: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, std::mem::size_of_val(data)) }
}
