//! Frosted glass under a vibrant header: what egui has already drawn beneath
//! a rectangle is blurred in place, as macOS blurs content scrolling under a
//! toolbar. egui has no blur of its own, so this is an OpenGL paint callback
//! that runs just before the header is drawn over it.
//!
//! The region is copied twice: sharp at full size, and at half of it,
//! where separable Gaussian passes blur it lightly, as macOS does: the
//! letters under a toolbar stay faintly legible. The last pass
//! writes it back, blurred at the top and easing to sharp over the bottom
//! `fade`, so the messages do not stop at a line. Callers keep it within
//! the header, as macOS does.

use std::sync::{Arc, Mutex};

use eframe::egui_glow;
use eframe::glow::{self, HasContext};

/// How much smaller the blurred copy is than the region.
const DOWNSCALE: i32 = 2;
/// Horizontal and vertical passes over the small copy. Each widens the blur.
/// Use 1 pass on Android for silky scrolling and 2 passes on desktop.
const PASSES: usize = if cfg!(target_os = "android") { 1 } else { 2 };
/// How much more saturated the blur is than what it covers, as glass that
/// gathers the colours behind it.
const SATURATION: f32 = 1.48;

/// Styling for a rounded liquid-glass surface.
#[derive(Clone, Copy, Debug)]
struct LiquidStyle {
    radius: f32,
    tint: egui::Color32,
    rim: f32,
    refract: f32,
    dark: bool,
}

/// A paint callback that frosts `rect`, the bottom `fade` points easing from
/// blurred to sharp.
pub fn shape(rect: egui::Rect, fade: f32) -> egui::Shape {
    egui::Shape::Callback(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let fade = (fade * info.pixels_per_point).round() as i32;
            run_glass(painter.gl(), &info, fade, None);
        })),
    })
}

/// A paint callback that draws a rounded liquid-glass surface over `rect`:
/// multi-pass backdrop blur, subtle rim refraction, Fresnel specular sheen,
/// and an antialiased rounded mask tinted with `tint`.
pub fn liquid_shape(rect: egui::Rect, radius: f32, tint: egui::Color32, dark: bool) -> egui::Shape {
    egui::Shape::Callback(egui::PaintCallback {
        rect,
        callback: Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
            let ppp = info.pixels_per_point;
            let style = LiquidStyle {
                radius: radius * ppp,
                tint,
                rim: if dark { 0.42 } else { 0.58 },
                refract: 10.0 * ppp,
                dark,
            };
            run_glass(painter.gl(), &info, 0, Some(style));
        })),
    })
}

fn run_glass(
    gl: &Arc<glow::Context>,
    info: &egui::PaintCallbackInfo,
    fade: i32,
    liquid: Option<LiquidStyle>,
) {
    let mut glass = GLASS.lock().unwrap_or_else(|p| p.into_inner());
    // A window made anew has a new context; the old one took its
    // objects with it. A context that cannot frost is asked once.
    if is_stale(glass.as_ref().map(|(made_for, _)| made_for), gl) {
        // SAFETY: called on the painting thread with its context current.
        *glass = Some((Arc::clone(gl), unsafe { Glass::new(gl) }));
    }
    if let Some((_, Some(glass))) = glass.as_mut() {
        // SAFETY: as above.
        unsafe { glass.frost(gl, info, fade, liquid) };
    }
}

/// Whether objects made for `made_for` cannot be used with `context`. The
/// `Arc` is compared, not its address: holding it keeps a closed window's
/// context from being replaced at the same address, which reused its dead
/// framebuffers on a window reopened from the tray (#638).
fn is_stale<T>(made_for: Option<&Arc<T>>, context: &Arc<T>) -> bool {
    made_for.is_none_or(|made_for| !Arc::ptr_eq(made_for, context))
}

/// The objects for the current context, kept with it, or nothing where it
/// cannot run them.
static GLASS: Mutex<Option<(Arc<glow::Context>, Option<Glass>)>> = Mutex::new(None);

/// One full-size and two small render targets, and the three programs.
struct Glass {
    blur: glow::Program,
    compose: glow::Program,
    liquid: glow::Program,
    vao: glow::VertexArray,
    sharp: Target,
    small: [Target; 2],
}

struct Target {
    texture: glow::Texture,
    framebuffer: glow::Framebuffer,
    size: (i32, i32),
}

const VERTEX: &str = r"
out vec2 v_uv;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
";

/// Nine taps folded into five linear samples.
const BLUR: &str = r"
uniform sampler2D u_texture;
uniform vec2 u_step;
in vec2 v_uv;
out vec4 o_color;
void main() {
    vec2 near = u_step * 1.3846153846;
    vec2 far = u_step * 3.2307692308;
    o_color = texture(u_texture, v_uv) * 0.2270270270
        + (texture(u_texture, v_uv + near) + texture(u_texture, v_uv - near)) * 0.3162162162
        + (texture(u_texture, v_uv + far) + texture(u_texture, v_uv - far)) * 0.0702702703;
}
";

const COMPOSE: &str = r"
uniform sampler2D u_sharp;
uniform sampler2D u_blur;
uniform float u_fade;
uniform float u_saturation;
in vec2 v_uv;
out vec4 o_color;
void main() {
    vec4 blur = texture(u_blur, v_uv);
    float luma = dot(blur.rgb, vec3(0.2126, 0.7152, 0.0722));
    // Colours are premultiplied, so they stay within their alpha.
    blur.rgb = clamp(mix(vec3(luma), blur.rgb, u_saturation), 0.0, blur.a);
    float frost = u_fade > 0.0 ? smoothstep(0.0, u_fade, v_uv.y) : 1.0;
    o_color = mix(texture(u_sharp, v_uv), blur, frost);
}
";

const LIQUID: &str = r"
uniform sampler2D u_sharp;
uniform sampler2D u_blur;
uniform vec2 u_size;
uniform float u_radius;
uniform float u_refract;
uniform float u_saturation;
uniform float u_rim;
uniform float u_dark;
uniform vec4 u_tint;
in vec2 v_uv;
out vec4 o_color;

float rounded_sdf(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

void main() {
    vec2 half_size = u_size * 0.5;
    vec2 p = v_uv * u_size - half_size;
    float r = clamp(u_radius, 0.0, min(half_size.x, half_size.y));
    float d = rounded_sdf(p, half_size, r);
    vec4 sharp = texture(u_sharp, v_uv);
    float mask = 1.0 - smoothstep(-0.75, 0.75, d);
    if (mask <= 0.001) {
        o_color = sharp;
        return;
    }
    // Analytic outward normal of the rounded box SDF for lens refraction.
    vec2 q = abs(p) - half_size + vec2(r);
    vec2 outer = max(q, 0.0);
    float ol = length(outer);
    vec2 n = ol > 0.0001
        ? normalize(outer) * sign(p)
        : (q.x > q.y ? vec2(sign(p.x), 0.0) : vec2(0.0, sign(p.y)));
    float rim_band = min(22.0, min(half_size.x, half_size.y) * 0.55);
    float edge = clamp(1.0 + d / max(rim_band, 1.0), 0.0, 1.0);
    float lens = edge * edge * edge;
    vec2 refracted_uv = clamp(v_uv - (n * lens * u_refract) / max(u_size, vec2(1.0)), 0.001, 0.999);
    // Subtle chromatic dispersion across the curved glass edge.
    vec2 chroma = (n * lens * u_refract * 0.14) / max(u_size, vec2(1.0));
    vec4 blur;
    blur.r = texture(u_blur, clamp(refracted_uv + chroma, 0.001, 0.999)).r;
    blur.g = texture(u_blur, refracted_uv).g;
    blur.b = texture(u_blur, clamp(refracted_uv - chroma, 0.001, 0.999)).b;
    blur.a = texture(u_blur, refracted_uv).a;
    float luma = dot(blur.rgb, vec3(0.2126, 0.7152, 0.0722));
    blur.rgb = clamp(mix(vec3(luma), blur.rgb, u_saturation), 0.0, max(blur.a, 0.0001));
    // Glass tint veil over the saturated blur.
    vec3 tinted = mix(blur.rgb, u_tint.rgb, u_tint.a);
    // Top-left Fresnel highlight and faint bottom-right bounce sheen.
    vec2 light = normalize(vec2(-0.65, 0.76));
    float facing = dot(n, light);
    float spec_line = smoothstep(-2.4, -0.35, d) * (1.0 - smoothstep(-0.35, 0.75, d));
    float fresnel = pow(max(edge, 0.0001), 2.2) * (0.35 + 0.65 * max(facing, 0.0));
    float bounce = pow(max(edge, 0.0001), 3.0) * max(-facing, 0.0) * 0.45;
    float sheen = (spec_line * (0.45 + 0.55 * max(facing, 0.0)) + fresnel * 0.35 + bounce) * u_rim;
    vec3 gloss = mix(vec3(1.0), vec3(0.92, 0.97, 1.0), u_dark);
    vec3 glass_rgb = clamp(tinted + gloss * sheen, 0.0, 1.0);
    o_color = mix(sharp, vec4(glass_rgb, 1.0), mask);
}
";

impl Glass {
    /// The programs and an empty vertex array, or nothing where the context
    /// cannot run them; the header then goes without the blur.
    unsafe fn new(gl: &glow::Context) -> Option<Self> {
        let version = egui_glow::ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            log::error!("liquid glass unavailable: {version:?} shaders");
            return None;
        }
        let header = version.version_declaration();
        unsafe {
            let blur = program(gl, header, BLUR)?;
            let compose = program(gl, header, COMPOSE)?;
            let liquid = program(gl, header, LIQUID)?;
            let vao = gl.create_vertex_array().ok()?;
            let glass = Some(Self {
                blur,
                compose,
                liquid,
                vao,
                sharp: Target::new(gl)?,
                small: [Target::new(gl)?, Target::new(gl)?],
            });
            log::info!("liquid glass shaders ready ({version:?})");
            glass
        }
    }

    /// Blurs the region of the bound framebuffer under `info`'s rectangle.
    unsafe fn frost(
        &mut self,
        gl: &glow::Context,
        info: &egui::PaintCallbackInfo,
        fade: i32,
        liquid: Option<LiquidStyle>,
    ) {
        let region = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        let (x, y, w, h) = (
            region.left_px,
            region.from_bottom_px,
            region.width_px,
            region.height_px,
        );
        if w <= 0 || h <= 0 {
            return;
        }
        let small = ((w / DOWNSCALE).max(1), (h / DOWNSCALE).max(1));
        unsafe {
            let screen = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            self.sharp.resize(gl, (w, h));
            for target in &mut self.small {
                target.resize(gl, small);
            }
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            // Copy from the bound screen framebuffer via copy_tex_sub_image_2d,
            // which avoids GL_INVALID_OPERATION from glBlitFramebuffer format
            // mismatches on Android Mali/Adreno default framebuffers.
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, screen);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.sharp.texture));
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, x, y, w, h);
            gl.bind_vertex_array(Some(self.vao));
            gl.use_program(Some(self.blur));
            gl.uniform_1_i32(gl.get_uniform_location(self.blur, "u_texture").as_ref(), 0);
            let step = gl.get_uniform_location(self.blur, "u_step");
            gl.viewport(0, 0, small.0, small.1);
            // Downsample sharp -> small[0] with an initial horizontal blur pass.
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.small[0].framebuffer));
            gl.bind_texture(glow::TEXTURE_2D, Some(self.sharp.texture));
            gl.uniform_2_f32(step.as_ref(), 1.5 / w as f32, 0.0);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            // Finish vertical pass into small[1], then copy back into small[0]
            // (and repeat for extra blur passes on desktop).
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.small[1].framebuffer));
            gl.bind_texture(glow::TEXTURE_2D, Some(self.small[0].texture));
            gl.uniform_2_f32(step.as_ref(), 0.0, 1.5 / h as f32);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            for _ in 0..PASSES {
                for (from, to, direction) in [(1, 0, (1.0, 0.0)), (0, 1, (0.0, 1.0))] {
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.small[to].framebuffer));
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.small[from].texture));
                    gl.uniform_2_f32(
                        step.as_ref(),
                        direction.0 / small.0 as f32,
                        direction.1 / small.1 as f32,
                    );
                    gl.draw_arrays(glow::TRIANGLES, 0, 3);
                }
            }
            // Final blurred result lives in small[1]; move reference cleanly:
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.small[0].framebuffer));
            gl.bind_texture(glow::TEXTURE_2D, Some(self.small[1].texture));
            gl.uniform_2_f32(step.as_ref(), 0.0, 0.0);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            // Back onto the screen, within the clip.
            gl.bind_framebuffer(glow::FRAMEBUFFER, screen);
            gl.viewport(x, y, w, h);
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(
                clip.left_px,
                clip.from_bottom_px,
                clip.width_px,
                clip.height_px,
            );
            if let Some(style) = liquid {
                let [tr, tg, tb, ta] = style.tint.to_srgba_unmultiplied();
                gl.use_program(Some(self.liquid));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.sharp.texture));
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.small[0].texture));
                let uniform = |name| gl.get_uniform_location(self.liquid, name);
                gl.uniform_1_i32(uniform("u_sharp").as_ref(), 0);
                gl.uniform_1_i32(uniform("u_blur").as_ref(), 1);
                gl.uniform_2_f32(uniform("u_size").as_ref(), w as f32, h as f32);
                gl.uniform_1_f32(uniform("u_radius").as_ref(), style.radius);
                gl.uniform_1_f32(uniform("u_refract").as_ref(), style.refract);
                gl.uniform_1_f32(uniform("u_saturation").as_ref(), SATURATION);
                gl.uniform_1_f32(uniform("u_rim").as_ref(), style.rim);
                gl.uniform_1_f32(
                    uniform("u_dark").as_ref(),
                    if style.dark { 1.0 } else { 0.0 },
                );
                gl.uniform_4_f32(
                    uniform("u_tint").as_ref(),
                    f32::from(tr) / 255.0,
                    f32::from(tg) / 255.0,
                    f32::from(tb) / 255.0,
                    f32::from(ta) / 255.0,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            } else {
                gl.use_program(Some(self.compose));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.sharp.texture));
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.small[0].texture));
                let uniform = |name| gl.get_uniform_location(self.compose, name);
                gl.uniform_1_i32(uniform("u_sharp").as_ref(), 0);
                gl.uniform_1_i32(uniform("u_blur").as_ref(), 1);
                gl.uniform_1_f32(uniform("u_fade").as_ref(), fade as f32 / h as f32);
                gl.uniform_1_f32(uniform("u_saturation").as_ref(), SATURATION);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, None);
            // egui restores the rest of its state after a callback.
        }
    }
}

impl Target {
    unsafe fn new(gl: &glow::Context) -> Option<Self> {
        unsafe {
            let texture = gl.create_texture().ok()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            for (parameter, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            let framebuffer = gl.create_framebuffer().ok()?;
            Some(Self {
                texture,
                framebuffer,
                size: (0, 0),
            })
        }
    }

    /// Gives the texture `size` pixels, when it has another size.
    unsafe fn resize(&mut self, gl: &glow::Context, size: (i32, i32)) {
        if self.size == size {
            return;
        }
        self.size = size;
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                size.0,
                size.1,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.framebuffer));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.texture),
                0,
            );
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
    }
}

/// Compiles and links the shared vertex shader with `fragment`.
unsafe fn program(gl: &glow::Context, header: &str, fragment: &str) -> Option<glow::Program> {
    unsafe {
        let program = gl.create_program().ok()?;
        let mut shaders = Vec::new();
        for (kind, source) in [
            (glow::VERTEX_SHADER, VERTEX),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.create_shader(kind).ok()?;
            // OpenGL ES 3.00 (Android Mali/Adreno) rejects fragment shaders
            // without a default float precision qualifier.
            let full = if kind == glow::FRAGMENT_SHADER {
                format!("{header}\n#ifdef GL_ES\nprecision highp float;\n#endif\n{source}")
            } else {
                format!("{header}\n{source}")
            };
            gl.shader_source(shader, &full);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                log::error!("liquid glass shader: {}", gl.get_shader_info_log(shader));
                return None;
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        gl.link_program(program);
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        if !gl.get_program_link_status(program) {
            log::error!("liquid glass program: {}", gl.get_program_info_log(program));
            return None;
        }
        Some(program)
    }
}

#[cfg(test)]
mod context_tests {
    use super::*;

    #[test]
    fn objects_stay_with_the_context_they_were_made_for() {
        let first = Arc::new(1);
        assert!(is_stale(None, &first));
        assert!(!is_stale(Some(&first), &first));
        assert!(!is_stale(Some(&first), &Arc::clone(&first)));
        // A new context, equal or not, is another one.
        assert!(is_stale(Some(&first), &Arc::new(1)));
    }
}
