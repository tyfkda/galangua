extern crate js_sys;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    HtmlCanvasElement, HtmlImageElement, Request, RequestInit, RequestMode, Response,
    WebGl2RenderingContext as GL, WebGlBuffer, WebGlProgram, WebGlShader, WebGlTexture,
    WebGlVertexArrayObject,
};

use galangua_common::framework::sprite_sheet::SpriteSheet;
use galangua_common::framework::types::Vec2I;
use galangua_common::framework::RendererTrait;

const VERTEX_SHADER_SRC: &str = r#"#version 300 es
in vec2 a_pos;

uniform vec2 u_resolution;

layout(std140) uniform DrawParams {
    vec4 u_dst_rect;
    vec4 u_src_rect;
    vec4 u_center_rot;
    vec4 u_color;
};

out vec2 v_texcoord;
flat out vec4 v_color;

void main() {
    vec2 center = u_center_rot.xy;
    vec2 rot = u_center_rot.zw;
    vec2 local = a_pos * u_dst_rect.zw - center;
    vec2 rotated = vec2(
        local.x * rot.x - local.y * rot.y,
        local.x * rot.y + local.y * rot.x
    );
    vec2 pixel_pos = u_dst_rect.xy + center + rotated;
    vec2 ndc = (pixel_pos / u_resolution) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    v_texcoord = u_src_rect.xy + a_pos * u_src_rect.zw;
    v_color = u_color;
}
"#;

const FRAGMENT_SHADER_SRC: &str = r#"#version 300 es
precision mediump float;

uniform sampler2D u_texture;

in vec2 v_texcoord;
flat in vec4 v_color;
out vec4 out_color;

void main() {
    out_color = texture(u_texture, v_texcoord) * v_color;
}
"#;

struct TextureInfo {
    texture: WebGlTexture,
    width: f32,
    height: f32,
}

#[wasm_bindgen]
pub struct WasmRenderer {
    canvas: HtmlCanvasElement,
    gl: GL,
    _program: WebGlProgram,
    _vao: WebGlVertexArrayObject,
    ubo: WebGlBuffer,
    white_texture: WebGlTexture,
    textures: Rc<RefCell<HashMap<String, TextureInfo>>>,
    sprite_sheet: Rc<RefCell<SpriteSheet>>,
    tex_color_map: HashMap<String, (f32, f32, f32)>,
    draw_color: (f32, f32, f32),
}

#[wasm_bindgen]
impl WasmRenderer {
    pub fn new(canvas_id: &str) -> Self {
        let document = web_sys::window().unwrap().document().unwrap();
        let canvas = document.get_element_by_id(canvas_id).unwrap();
        let canvas: HtmlCanvasElement = canvas
            .dyn_into::<HtmlCanvasElement>()
            .map_err(|_| ())
            .unwrap();
        let gl = canvas
            .get_context("webgl2")
            .unwrap()
            .expect("WebGL2 is not supported")
            .dyn_into::<GL>()
            .unwrap();

        let vert_shader = compile_shader(&gl, GL::VERTEX_SHADER, VERTEX_SHADER_SRC)
            .expect("Failed to compile vertex shader");
        let frag_shader = compile_shader(&gl, GL::FRAGMENT_SHADER, FRAGMENT_SHADER_SRC)
            .expect("Failed to compile fragment shader");
        let program = link_program(&gl, &vert_shader, &frag_shader)
            .expect("Failed to link WebGL program");

        gl.use_program(Some(&program));

        // Create a unit quad VAO (0..1) rendered as a triangle strip.
        let vao = gl.create_vertex_array().expect("Failed to create VAO");
        gl.bind_vertex_array(Some(&vao));

        let vbo = gl.create_buffer().expect("Failed to create VBO");
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&vbo));
        let vertices: [f32; 8] = [
            0.0, 0.0,
            1.0, 0.0,
            0.0, 1.0,
            1.0, 1.0,
        ];
        unsafe {
            let vert_array = js_sys::Float32Array::view(&vertices);
            gl.buffer_data_with_array_buffer_view(GL::ARRAY_BUFFER, &vert_array, GL::STATIC_DRAW);
        }

        let pos_loc = gl.get_attrib_location(&program, "a_pos") as u32;
        gl.enable_vertex_attrib_array(pos_loc);
        gl.vertex_attrib_pointer_with_i32(pos_loc, 2, GL::FLOAT, false, 0, 0);

        // Set static uniforms.
        let u_resolution = gl.get_uniform_location(&program, "u_resolution")
            .expect("Missing uniform u_resolution");
        let u_texture = gl.get_uniform_location(&program, "u_texture")
            .expect("Missing uniform u_texture");

        let width = canvas.width();
        let height = canvas.height();
        gl.viewport(0, 0, width as i32, height as i32);
        gl.uniform2f(Some(&u_resolution), width as f32, height as f32);
        gl.uniform1i(Some(&u_texture), 0);
        gl.active_texture(GL::TEXTURE0);

        // Create Uniform Buffer Object for per-draw parameters.
        const UBO_BINDING_POINT: u32 = 0;
        let block_index = gl.get_uniform_block_index(&program, "DrawParams");
        gl.uniform_block_binding(&program, block_index, UBO_BINDING_POINT);

        let ubo = gl.create_buffer().expect("Failed to create UBO");
        gl.bind_buffer(GL::UNIFORM_BUFFER, Some(&ubo));
        gl.buffer_data_with_i32(
            GL::UNIFORM_BUFFER,
            (16 * std::mem::size_of::<f32>()) as i32,
            GL::DYNAMIC_DRAW,
        );
        gl.bind_buffer_base(GL::UNIFORM_BUFFER, UBO_BINDING_POINT, Some(&ubo));

        gl.enable(GL::BLEND);
        gl.blend_func(GL::SRC_ALPHA, GL::ONE_MINUS_SRC_ALPHA);

        // Create a 1x1 white texture for solid rectangle fills.
        let white_texture = create_white_texture(&gl);

        Self {
            canvas,
            gl,
            _program: program,
            _vao: vao,
            ubo,
            white_texture,
            textures: Rc::new(RefCell::new(HashMap::new())),
            sprite_sheet: Rc::new(RefCell::new(SpriteSheet::default())),
            tex_color_map: HashMap::new(),
            draw_color: (0.0, 0.0, 0.0),
        }
    }
}

impl WasmRenderer {
    fn get_texture_color(&self, tex_name: &str) -> (f32, f32, f32) {
        self.tex_color_map
            .get(tex_name)
            .copied()
            .unwrap_or((1.0, 1.0, 1.0))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_quad(
        &self,
        texture: &WebGlTexture,
        dst_x: f32, dst_y: f32, dst_w: f32, dst_h: f32,
        uv_x: f32, uv_y: f32, uv_w: f32, uv_h: f32,
        center_x: f32, center_y: f32,
        cos_a: f32, sin_a: f32,
        color: (f32, f32, f32),
    ) {
        let params: [f32; 16] = [
            dst_x, dst_y, dst_w, dst_h,
            uv_x, uv_y, uv_w, uv_h,
            center_x, center_y, cos_a, sin_a,
            color.0, color.1, color.2, 1.0,
        ];
        self.gl.bind_buffer(GL::UNIFORM_BUFFER, Some(&self.ubo));
        unsafe {
            let view = js_sys::Float32Array::view(&params);
            self.gl.buffer_sub_data_with_i32_and_array_buffer_view(GL::UNIFORM_BUFFER, 0, &view);
        }
        self.gl.bind_texture(GL::TEXTURE_2D, Some(texture));
        self.gl.draw_arrays(GL::TRIANGLE_STRIP, 0, 4);
    }
}

impl RendererTrait for WasmRenderer {
    fn load_textures(&mut self, base_path: &str, filenames: &[&str]) {
        for &filename in filenames.iter() {
            let image = Rc::new(RefCell::new(HtmlImageElement::new().unwrap()));

            let path: String = format!("{}/{}", base_path, filename);
            let basename = String::from(Path::new(filename).file_stem().unwrap().to_str().unwrap());
            {
                let basename = basename.clone();
                let textures = self.textures.clone();
                let gl = self.gl.clone();
                let image_dup = image.clone();
                let closure = Closure::once_into_js(move |_event: JsValue| {
                    image_dup.borrow_mut().set_onerror(None);
                    image_dup.borrow_mut().set_onload(None);

                    let image = Rc::try_unwrap(image_dup).unwrap().into_inner();
                    let tex_info = create_texture_from_image(&gl, &image);
                    textures.borrow_mut().insert(basename, tex_info);
                });
                let cb = closure.as_ref().unchecked_ref();
                image.borrow_mut().set_onload(Some(cb));
            }
            image.borrow_mut().set_src(&path);
        }
    }

    fn load_sprite_sheet(&mut self, filename: &str) {
        let filename = String::from(filename);
        let sprite_sheet = self.sprite_sheet.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match request(filename).await {
                Ok(text) => {
                    sprite_sheet.borrow_mut().load_sprite_sheet(&text);
                }
                Err(error) => {
                    web_sys::console::error_1(&format!("error: {}", &error).into());
                }
            }
        });
    }

    fn clear(&mut self) {
        let (r, g, b) = self.draw_color;
        self.gl.clear_color(r, g, b, 1.0);
        self.gl.clear(GL::COLOR_BUFFER_BIT);
    }

    fn set_texture_color_mod(&mut self, tex_name: &str, r: u8, g: u8, b: u8) {
        self.tex_color_map.insert(
            tex_name.to_string(),
            (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0),
        );
    }

    fn set_sprite_texture_color_mod(&mut self, sprite_name: &str, r: u8, g: u8, b: u8) {
        let tex_name_opt = self
            .sprite_sheet
            .borrow()
            .get(sprite_name)
            .map(|(_sheet, tex_name)| tex_name.to_string());
        if let Some(tex_name) = tex_name_opt {
            self.tex_color_map.insert(
                tex_name,
                (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0),
            );
        }
    }

    fn draw_str(&mut self, tex_name: &str, x: i32, y: i32, text: &str) {
        let textures = self.textures.borrow();
        if let Some(tex_info) = textures.get(tex_name) {
            let color = self.get_texture_color(tex_name);
            let mut x = x as f32;
            let y = y as f32;
            let w = 8.0;
            let h = 8.0;
            let inv_w = 1.0 / tex_info.width;
            let inv_h = 1.0 / tex_info.height;
            let uv_w = w * inv_w;
            let uv_h = h * inv_h;

            for c in text.chars() {
                let u: i32 = ((c as i32) - (' ' as i32)) % 16 * 8;
                let v: i32 = ((c as i32) - (' ' as i32)) / 16 * 8;
                self.draw_quad(
                    &tex_info.texture,
                    x, y, w, h,
                    u as f32 * inv_w, v as f32 * inv_h, uv_w, uv_h,
                    0.0, 0.0,
                    1.0, 0.0,
                    color,
                );
                x += w;
            }
        }
    }

    fn draw_sprite(&mut self, sprite_name: &str, pos: &Vec2I) {
        let sprite_sheet = self.sprite_sheet.borrow();
        if let Some((sheet, tex_name)) = sprite_sheet.get(sprite_name) {
            let textures = self.textures.borrow();
            if let Some(tex_info) = textures.get(tex_name) {
                let pos = sheet.trim_pos(pos);
                let color = self.get_texture_color(tex_name);
                let inv_w = 1.0 / tex_info.width;
                let inv_h = 1.0 / tex_info.height;

                self.draw_quad(
                    &tex_info.texture,
                    pos.x as f32, pos.y as f32, sheet.frame.w as f32, sheet.frame.h as f32,
                    sheet.frame.x as f32 * inv_w, sheet.frame.y as f32 * inv_h,
                    sheet.frame.w as f32 * inv_w, sheet.frame.h as f32 * inv_h,
                    0.0, 0.0,
                    1.0, 0.0,
                    color,
                );
            }
        }
    }

    fn draw_sprite_rot(&mut self, sprite_name: &str, pos: &Vec2I, angle: u8,
                       center: Option<&Vec2I>) {
        let sprite_sheet = self.sprite_sheet.borrow();
        if let Some((sheet, tex_name)) = sprite_sheet.get(sprite_name) {
            let textures = self.textures.borrow();
            if let Some(tex_info) = textures.get(tex_name) {
                let pos = sheet.trim_pos(pos);
                let color = self.get_texture_color(tex_name);
                let inv_w = 1.0 / tex_info.width;
                let inv_h = 1.0 / tex_info.height;
                let (cx, cy) = center.map_or_else(
                    || (sheet.frame.w as f32 * 0.5, sheet.frame.h as f32 * 0.5),
                    |v| (v.x as f32, v.y as f32),
                );
                let rad = (angle as f32) * (2.0 * std::f32::consts::PI / 256.0);

                self.draw_quad(
                    &tex_info.texture,
                    pos.x as f32, pos.y as f32, sheet.frame.w as f32, sheet.frame.h as f32,
                    sheet.frame.x as f32 * inv_w, sheet.frame.y as f32 * inv_h,
                    sheet.frame.w as f32 * inv_w, sheet.frame.h as f32 * inv_h,
                    cx, cy,
                    rad.cos(), rad.sin(),
                    color,
                );
            }
        }
    }

    fn set_draw_color(&mut self, r: u8, g: u8, b: u8) {
        self.draw_color = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    }

    fn fill_rect(&mut self, dst: Option<[&Vec2I; 2]>) {
        let (x, y, w, h) = if let Some(dst) = dst {
            (dst[0].x as f32, dst[0].y as f32, dst[1].x as f32, dst[1].y as f32)
        } else {
            (0.0, 0.0, self.canvas.width() as f32, self.canvas.height() as f32)
        };
        self.draw_quad(
            &self.white_texture,
            x, y, w, h,
            0.0, 0.0, 1.0, 1.0,
            0.0, 0.0,
            1.0, 0.0,
            self.draw_color,
        );
    }
}

fn compile_shader(gl: &GL, shader_type: u32, source: &str) -> Result<WebGlShader, String> {
    let shader = gl
        .create_shader(shader_type)
        .ok_or_else(|| String::from("Unable to create shader object"))?;
    gl.shader_source(&shader, source);
    gl.compile_shader(&shader);

    if gl
        .get_shader_parameter(&shader, GL::COMPILE_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(shader)
    } else {
        Err(gl
            .get_shader_info_log(&shader)
            .unwrap_or_else(|| String::from("Unknown error creating shader")))
    }
}

fn link_program(gl: &GL, vert_shader: &WebGlShader, frag_shader: &WebGlShader) -> Result<WebGlProgram, String> {
    let program = gl
        .create_program()
        .ok_or_else(|| String::from("Unable to create shader program"))?;
    gl.attach_shader(&program, vert_shader);
    gl.attach_shader(&program, frag_shader);
    gl.link_program(&program);

    if gl
        .get_program_parameter(&program, GL::LINK_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(program)
    } else {
        Err(gl
            .get_program_info_log(&program)
            .unwrap_or_else(|| String::from("Unknown error linking program")))
    }
}

fn create_white_texture(gl: &GL) -> WebGlTexture {
    let texture = gl.create_texture().expect("Failed to create white texture");
    gl.bind_texture(GL::TEXTURE_2D, Some(&texture));
    let pixel: [u8; 4] = [255, 255, 255, 255];
    gl.tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
        GL::TEXTURE_2D,
        0,
        GL::RGBA as i32,
        1,
        1,
        0,
        GL::RGBA,
        GL::UNSIGNED_BYTE,
        Some(&pixel),
    )
    .expect("Failed to upload white texture");
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_MIN_FILTER, GL::NEAREST as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_MAG_FILTER, GL::NEAREST as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_WRAP_S, GL::CLAMP_TO_EDGE as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_WRAP_T, GL::CLAMP_TO_EDGE as i32);
    texture
}

fn create_texture_from_image(gl: &GL, image: &HtmlImageElement) -> TextureInfo {
    let texture = gl.create_texture().expect("Failed to create texture");
    gl.bind_texture(GL::TEXTURE_2D, Some(&texture));
    gl.tex_image_2d_with_u32_and_u32_and_html_image_element(
        GL::TEXTURE_2D,
        0,
        GL::RGBA as i32,
        GL::RGBA,
        GL::UNSIGNED_BYTE,
        image,
    )
    .expect("Failed to upload image texture");
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_MIN_FILTER, GL::NEAREST as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_MAG_FILTER, GL::NEAREST as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_WRAP_S, GL::CLAMP_TO_EDGE as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_WRAP_T, GL::CLAMP_TO_EDGE as i32);

    TextureInfo {
        texture,
        width: image.natural_width() as f32,
        height: image.natural_height() as f32,
    }
}

async fn request(url: String) -> Result<String, String> {
    let opts = RequestInit::new();
    opts.set_method("GET");
    opts.set_mode(RequestMode::Cors);

    let request = Request::new_with_str_and_init(&url, &opts)
        .or_else(|_| Err(String::from("request init failed")))?;

    request
        .headers()
        .set("Accept", "text/plain")
        .or_else(|_| Err(String::from("request header error")))?;

    let window = web_sys::window().unwrap();
    let resp_value = JsFuture::from(window.fetch_with_request(&request)).await
        .expect("future failed");

    // `resp_value` is a `Response` object.
    assert!(resp_value.is_instance_of::<Response>());
    let resp: Response = resp_value.dyn_into().unwrap();

    // Convert this other `Promise` into a rust `Future`.
    let text = JsFuture::from(resp.text().expect("text"))
        .await.expect("await")
        .as_string().unwrap();

    Ok(text)
}
