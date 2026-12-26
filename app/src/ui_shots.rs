//! The interface rendered offscreen: one PNG per cell of the look matrix (U81).
//!
//! The eyes-only list in `.pi/skills/ui-design/references/checklist.md` — the light theme, a panel
//! at 55 % over the model, a 200 % scale — cannot be answered from rectangles, and until now the
//! only way to answer it was to start the window while the owner was working. A shot draws the real
//! frame into a texture instead of a window, copies the pixels back and writes them under
//! `target/ui-shots`, so a session reads a picture without touching the owner's screen.
//!
//! The one test is `#[ignore]`: `cargo test` never touches a GPU, and a machine with no adapter
//! prints one sentence and skips. The pictures are looked at, never compared pixel for pixel.
//!
//! Changes when: the matrix, a shot's file name or the offscreen paint path changes.

#![allow(clippy::expect_used)]

use std::path::Path;
use std::sync::mpsc;

use eframe::egui;
use eframe::egui_wgpu;
use eframe::wgpu;
use ui::settings::{
    DEFAULT_CURSOR_POINTS, DEFAULT_PANEL_OPACITY, MAX_HANDLE_POINTS, MAX_PANEL_OPACITY, MAX_RING_PERCENT,
    MIN_HANDLE_POINTS, MIN_PANEL_OPACITY, MIN_RING_PERCENT, PanelState, Settings, ThemeChoice,
};
use ui::theme;
use ui::theme::ThemePreset;
use ui::ui_scale;

use crate::App;
use crate::contour_gizmo;

/// The window a shot is drawn for, in points: the default launch size (M2).
const WINDOW: egui::Vec2 = egui::vec2(1280.0, 840.0);

/// How many frames a shot settles over before its image is taken.
///
/// `egui` runs a sizing pass for a new area, and the panels and the ribbon are measured on the frame
/// after they open (U78), so the picture is the third frame and never the first.
const SETTLE_FRAMES: usize = 3;

/// How far a shot moves the fitted view in, so the model runs under both floating panels.
///
/// The launch view fits the whole scene and leaves the middle of the window to it; the checklist
/// asks what a 55 % panel does *over the model*, so the picture is taken from a view the user could
/// have zoomed to, not from the fitted one (U81).
const MODEL_ZOOM: f64 = 2.5;

/// The panel opacities the matrix renders: the two ends of the slider and the default between them.
const OPACITIES: [u32; 3] = [MIN_PANEL_OPACITY, DEFAULT_PANEL_OPACITY, MAX_PANEL_OPACITY];

/// The two theme variants, in the order the matrix renders them.
const VARIANTS: [ThemeChoice; 2] = [ThemeChoice::Dark, ThemeChoice::Light];

/// The two fold states: both panels unfolded, then both folded to their strips.
const FOLDS: [bool; 2] = [false, true];

/// The two scales the matrix renders: the reference and the largest the control offers.
const SCALES: [u32; 2] = [100, ui_scale::MAX_PERCENT];

/// One cell of the matrix: what one picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shot {
    /// The look the whole window is painted with.
    preset: ThemePreset,
    /// The theme variant.
    variant: ThemeChoice,
    /// The opacity of the chrome drawn over the scene, in percent.
    opacity: u32,
    /// Whether both side panels are folded to their strips.
    folded: bool,
    /// The UI scale, in percent.
    scale: u32,
}

impl Shot {
    /// The file name of this shot, which says the cell it renders.
    ///
    /// The preset and the variant are the names the workspace file stores, so a picture and the
    /// workspace that would draw it carry the same words.
    fn name(&self) -> String {
        let variant = match self.variant {
            ThemeChoice::Light => "light",
            ThemeChoice::Dark | ThemeChoice::System => "dark",
        };
        let fold = if self.folded { "folded" } else { "expanded" };
        format!("{}-{variant}-opacity{}-{fold}-scale{}.png", self.preset.stored_name(), self.opacity, self.scale)
    }

    /// The workspace settings this cell draws with.
    fn settings(&self) -> Settings {
        let mut settings = Settings::default();
        settings.appearance.palette = self.preset;
        settings.appearance.theme = self.variant;
        settings.appearance.panel_opacity = self.opacity;
        settings.appearance.ui_scale = self.scale;
        let panel = PanelState { visible: true, expanded: !self.folded };
        settings.panels.scene = panel;
        settings.panels.inspector = panel;
        settings
    }
}

/// Every cell of the matrix: preset × variant × opacity × fold × scale.
fn shots() -> Vec<Shot> {
    let count = ThemePreset::ALL.len() * VARIANTS.len() * OPACITIES.len() * FOLDS.len() * SCALES.len();
    let mut shots = Vec::with_capacity(count);
    for preset in ThemePreset::ALL {
        for variant in VARIANTS {
            for opacity in OPACITIES {
                for folded in FOLDS {
                    for scale in SCALES {
                        shots.push(Shot { preset, variant, opacity, folded, scale });
                    }
                }
            }
        }
    }
    shots
}

/// The pixels one shot wrote, kept so the test can compare two cells without reading the files.
struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Picture {
    /// The number of pixels whose colour differs between two pictures.
    fn differing_pixels(&self, other: &Self) -> usize {
        if (self.width, self.height) != (other.width, other.height) {
            return self.width as usize * self.height as usize;
        }
        let (a, _) = self.rgba.as_chunks::<4>();
        let (b, _) = other.rgba.as_chunks::<4>();
        a.iter().zip(b).filter(|(a, b)| a != b).count()
    }

    /// The number of pixels within [`INK_TOLERANCE`] of `ink`.
    fn near(&self, ink: egui::Color32) -> usize {
        let (pixels, _) = self.rgba.as_chunks::<4>();
        pixels
            .iter()
            .filter(|pixel| {
                let gap = |channel: u8, ink: u8| i32::from(channel) - i32::from(ink);
                let (red, green, blue) = (gap(pixel[0], ink.r()), gap(pixel[1], ink.g()), gap(pixel[2], ink.b()));
                red * red + green * green + blue * blue <= INK_TOLERANCE * INK_TOLERANCE
            })
            .count()
    }

    /// The number of pixels in the picture.
    fn pixels(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Whether the picture is a single flat colour, which no interface is.
    fn is_flat(&self) -> bool {
        let (pixels, _) = self.rgba.as_chunks::<4>();
        let Some(first) = pixels.first() else {
            return true;
        };
        !pixels.iter().any(|pixel| pixel != first)
    }
}

/// A device and a queue with no surface behind them, or the sentence that says why there is none.
///
/// The upload probe in `scene_build` and the agent's preview borrow the same device, so the shell
/// creates one only once (`crate::preview::render_state`).
pub(crate) fn render_state() -> Result<egui_wgpu::RenderState, String> {
    crate::gpu_lock::gpu_lock()?;
    crate::preview::render_state()
}

/// Draws one cell offscreen, writes it to `path` and returns what it wrote.
fn capture(render_state: &egui_wgpu::RenderState, shot: &Shot, path: &Path) -> Result<Picture, String> {
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("workspace.json");
    let session = crate::scene_build::demo_session()?;
    let settings = shot.settings();
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)?;
    app.tabs.active_mut().zoom_active_view(1.0 / MODEL_ZOOM);

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let jobs = settle(&mut app, &ctx, render_state, screen);
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(render_state, &jobs, size, pixels_per_point)?;
    // The scene texture is registered on the window's renderer and does not go away with the
    // document, so the next shot would leave one target per picture behind (U81).
    app.tabs.active_mut().release_target();
    testkit::write_png(path, size[0], size[1], &rgba).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Picture { width: size[0], height: size[1], rgba })
}

/// Runs the interface for [`SETTLE_FRAMES`] frames and returns the last frame's paint jobs.
///
/// Every frame's texture deltas reach the renderer, because the font atlas grows between frames and
/// the last frame's glyphs were uploaded by the ones before it; only the last frame is painted.
fn settle(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
) -> Vec<egui::ClippedPrimitive> {
    let mut jobs = Vec::new();
    for _ in 0..SETTLE_FRAMES {
        jobs = run_frame(app, ctx, render_state, screen, Vec::new());
    }
    jobs
}

/// Draws one frame of `app` with `events`, uploads what it new-textured and returns the jobs.
fn run_frame(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    events: Vec<egui::Event>,
) -> Vec<egui::ClippedPrimitive> {
    let output = run_frame_output(app, ctx, render_state, screen, events);
    ctx.tessellate(output.shapes, output.pixels_per_point)
}

/// Drives a primary-pointer press-drag-release through real frames (U247), so a shot can resize
/// the assistant window to the size its picture records.
fn drag_pointer(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    from: egui::Pos2,
    to: egui::Pos2,
) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let _ = run_frame(app, ctx, render_state, screen, vec![egui::Event::PointerMoved(from)]);
    let _ = run_frame(app, ctx, render_state, screen, vec![button(from, true)]);
    let _ = run_frame(app, ctx, render_state, screen, vec![egui::Event::PointerMoved(to)]);
    let _ = run_frame(app, ctx, render_state, screen, vec![button(to, false)]);
}

/// One frame of `app` whose un-tessellated shapes stay readable, for a shot that opens a section.
fn run_frame_output(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
        app.frame(ui);
    });
    let mut delta = std::mem::take(&mut output.textures_delta);
    {
        let mut renderer = render_state.renderer.write();
        for (id, images) in &delta.set {
            for image in images {
                renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
            }
        }
        for id in &delta.free {
            renderer.free_texture(id);
        }
    }
    delta.clear();
    output
}

/// Draws one frame of `draw` with `events`, uploads what it new-textured and returns the jobs.
///
/// A shot of one overlay paints that overlay instead of the whole window, so the picture can be
/// taken against a surface the shell would not open on its own (X97's two boards).
fn paint_frame(
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    events: Vec<egui::Event>,
    draw: impl FnMut(&mut egui::Ui),
) -> Vec<egui::ClippedPrimitive> {
    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, draw);
    let mut delta = std::mem::take(&mut output.textures_delta);
    {
        let mut renderer = render_state.renderer.write();
        for (id, images) in &delta.set {
            for image in images {
                renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
            }
        }
        for id in &delta.free {
            renderer.free_texture(id);
        }
    }
    // `epaint` asserts on drop that a delta reached a renderer; the renderer above is that
    // renderer, and `clear` is how it stops asking.
    delta.clear();
    ctx.tessellate(output.shapes, output.pixels_per_point)
}

/// Paints the interface into a texture of `size` and copies its pixels back, top row first.
fn paint(
    render_state: &egui_wgpu::RenderState,
    jobs: &[egui::ClippedPrimitive],
    size: [u32; 2],
    pixels_per_point: f32,
) -> Result<Vec<u8>, String> {
    // No surface means the renderer picks `Rgba8Unorm`, which is the channel order the PNG gets;
    // a device that ever answers with another order would write a blue sky red, so it is refused.
    if render_state.target_format != wgpu::TextureFormat::Rgba8Unorm {
        return Err(format!("a shot needs an RGBA target, this device paints {:?}", render_state.target_format));
    }
    let device = &render_state.device;
    let queue = &render_state.queue;
    let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Z3L interface shot"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: render_state.target_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let descriptor = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point };
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L interface shot") });
    let buffers = {
        let mut renderer = render_state.renderer.write();
        renderer.update_buffers(device, queue, &mut encoder, jobs, &descriptor)
    };
    {
        let attachment = Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            // The frame paints its own background on every pixel, so the clear colour is only what
            // a gap would show: a hostile layout is easier to see against black than against white.
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        });
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Z3L interface shot"),
            color_attachments: &[attachment],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut pass = pass.forget_lifetime();
        render_state.renderer.read().render(&mut pass, jobs, &descriptor);
    }

    // A copy out of a texture pads every row to a 256-byte boundary, so the buffer is wider than
    // the picture and the padding is dropped on the way back to a tightly packed row.
    let row_bytes = size[0].checked_mul(4).ok_or_else(|| format!("a {} pixel row does not fit", size[0]))?;
    let padded = row_bytes.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Z3L interface shot pixels"),
        size: u64::from(padded) * u64::from(size[1]),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(size[1]),
            },
        },
        extent,
    );
    queue.submit(buffers.into_iter().chain(std::iter::once(encoder.finish())));

    let slice = buffer.slice(..);
    let (sender, receiver) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| format!("the shot did not reach the CPU: {error}"))?;
    receiver
        .recv()
        .map_err(|error| format!("the shot was never mapped: {error}"))?
        .map_err(|error| format!("the shot could not be mapped: {error}"))?;

    let (padded, row_bytes) = (padded as usize, row_bytes as usize);
    let mut rgba = Vec::with_capacity(row_bytes.saturating_mul(size[1] as usize));
    let mut short = None;
    {
        let mapped = slice.get_mapped_range().map_err(|error| format!("the shot could not be read: {error}"))?;
        for row in 0..size[1] as usize {
            match mapped.get(row * padded..row * padded + row_bytes) {
                Some(line) => rgba.extend_from_slice(line),
                None => {
                    short = Some(row);
                    break;
                }
            }
        }
    }
    buffer.unmap();
    match short {
        Some(row) => Err(format!("the copy of row {row} is shorter than the picture")),
        None => Ok(rgba),
    }
}

#[test]
#[ignore = "writes target/ui-shots/*.png; run `cargo test -p z3l --bin z3l -- --ignored`"]
fn the_interface_renders_offscreen_to_one_png_per_cell() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");

    // The one pair the test compares: the same cell at the two ends of the opacity slider. Every
    // other cell is written and dropped, because a picture of a 200 % window is seventeen megabytes
    // and the matrix would hold most of a gigabyte to compare two of them.
    let transparent = Shot {
        preset: ThemePreset::GraphiteCopper,
        variant: ThemeChoice::Dark,
        opacity: MIN_PANEL_OPACITY,
        folded: false,
        scale: 100,
    };
    let opaque = Shot { opacity: MAX_PANEL_OPACITY, ..transparent };
    let mut pair: [Option<Picture>; 2] = [None, None];

    let shots = shots();
    for shot in &shots {
        let path = directory.join(shot.name());
        let picture = capture(&render_state, shot, &path).expect("every cell renders");
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        if *shot == transparent {
            pair[0] = Some(picture);
        } else if *shot == opaque {
            pair[1] = Some(picture);
        }
    }
    println!("{} interface shots in {}", shots.len(), directory.display());

    // A 55 % panel and an opaque one reach different pixels: the scene under the chrome shows
    // through one and not the other. This is the only comparison the test makes; contrast, washout
    // and whether the model is legible through the fill are for the person looking.
    let transparent = pair[0].take().expect("the matrix drew the 55 % cell");
    let opaque = pair[1].take().expect("the matrix drew the 100 % cell");
    let differing = transparent.differing_pixels(&opaque);
    assert!(
        differing > 1_000,
        "the chrome reaches {differing} pixels at {MIN_PANEL_OPACITY} % but {MAX_PANEL_OPACITY} % draws the same picture"
    );
}

/// Clicks the first drawn text equal to `label` in an offscreen app frame (Y60 UI shots).
/// Clicks the top-most drawn text equal to `label`, for a header that repeats on two cards.
fn click_text_top(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    label: &str,
) {
    let output = app_frame(app, ctx, render_state, screen, Vec::new());
    let rects = crate::test_support::drawn_text_rects(&output.shapes);
    let at = rects
        .into_iter()
        .filter(|(_, text)| text == label)
        .min_by(|a, b| a.0.center().y.total_cmp(&b.0.center().y))
        .map(|(rect, _)| rect.center())
        .unwrap_or_else(|| panic!("the offscreen frame drew no `{label}`"));
    output.drop_without_applying_deltas();
    for events in [vec![egui::Event::PointerMoved(at)], vec![pointer(at, true)], vec![pointer(at, false)]] {
        app_frame(app, ctx, render_state, screen, events).drop_without_applying_deltas();
    }
    ctx.request_repaint();
}

fn click_text(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    label: &str,
) {
    let output = app_frame(app, ctx, render_state, screen, Vec::new());
    let rects = crate::test_support::drawn_text_rects(&output.shapes);
    let at = rects
        .into_iter()
        .find(|(_, text)| text == label)
        .map(|(rect, _)| rect.center())
        .unwrap_or_else(|| panic!("the offscreen frame drew no `{label}`"));
    output.drop_without_applying_deltas();
    for events in [vec![egui::Event::PointerMoved(at)], vec![pointer(at, true)], vec![pointer(at, false)]] {
        app_frame(app, ctx, render_state, screen, events).drop_without_applying_deltas();
    }
    ctx.request_repaint();
}

/// Clicks the accessible button with `label` in an offscreen app frame (Y73).
///
/// The quick-render camera badge and the icon-only strip controls draw no text, so a GPU shot
/// presses the control by the accessible name the shell publishes to assistkit.
fn click_control(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    label: &str,
) {
    let at = app_control(app, ctx, render_state, screen, egui::accesskit::Role::Button, label)
        .unwrap_or_else(|| panic!("the offscreen frame drew no accessible `{label}` button"));
    for events in [vec![egui::Event::PointerMoved(at)], vec![pointer(at, true)], vec![pointer(at, false)]] {
        app_frame(app, ctx, render_state, screen, events).drop_without_applying_deltas();
    }
    ctx.request_repaint();
}

/// Draws the Render place's Setup/Adjust tabs, collapsed and open Advanced, HDRI picker and the
/// Out of date badge in both themes and both languages (Y60).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/render-setup-*.png, render-volume-*.png, render-adjust-*.png, render-out-of-date-*.png and render-hdri-picker-*.png"]
fn the_render_setup_adjust_out_of_date_and_hdri_picker_are_painted() {
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for (variant, theme) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        for (language, lang_name) in [(ui::settings::Language::English, "en"), (ui::settings::Language::Russian, "ru")]
        {
            let render_state = match render_state() {
                Ok(render_state) => render_state,
                Err(reason) => {
                    println!("{reason}");
                    return;
                }
            };
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let workspace = testkit::scratch_dir("ui-shots").join(format!("render-setup-{theme}-{lang_name}.json"));
            let session = crate::scene_build::demo_session().expect("the demo session builds");
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            settings.appearance.language = language;
            settings.appearance.panel_opacity = 100;
            settings.panels.scene.visible = false;
            settings.panels.inspector.visible = false;
            let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
                .expect("the application builds");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 1800.0));
            let write = |app: &mut App, name: &str, directory: &Path, screen: egui::Rect| {
                let jobs = settle(app, &ctx, &render_state, screen);
                let ppp = ctx.pixels_per_point();
                let size =
                    [(screen.width() * ppp).round().max(1.0) as u32, (screen.height() * ppp).round().max(1.0) as u32];
                let rgba = paint(&render_state, &jobs, size, ppp).expect("the render place paints");
                let path = directory.join(name);
                testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
                let picture = Picture { width: size[0], height: size[1], rgba };
                assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
                println!("{} is in {}", name, path.display());
            };
            let lang = if matches!(language, ui::settings::Language::Russian) { ui::Lang::Ru } else { ui::Lang::En };
            app.tabs.active_mut().render_open = true;
            write(&mut app, &format!("render-setup-{theme}-{lang_name}.png"), &directory, screen);
            write(
                &mut app,
                &format!("render-setup-640x480-{theme}-{lang_name}.png"),
                &directory,
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0)),
            );
            click_text(&mut app, &ctx, &render_state, screen, ui::Message::RenderCardAdvanced.text(lang));
            write(&mut app, &format!("render-setup-advanced-{theme}-{lang_name}.png"), &directory, screen);
            {
                let (render, _, _, _) = app.tabs.active_mut().render_place.page_parts();
                render.volume_enabled = true;
                render.volume_density = ui::render_page::DEFAULT_VOLUME_DENSITY;
                render.volume_color = [1.0, 1.0, 1.0];
                render.volume_brightness = ui::render_page::DEFAULT_VOLUME_BRIGHTNESS_PERCENT;
                render.volume_anisotropy = ui::render_page::DEFAULT_VOLUME_ANISOTROPY_PERCENT;
                render.volume_noise_scale = ui::render_page::DEFAULT_VOLUME_NOISE_SCALE;
                render.volume_band_depth = ui::render_page::DEFAULT_VOLUME_BAND_DEPTH_PERCENT;
                render.volume_falloff = ui::render_page::DEFAULT_VOLUME_FALLOFF;
            }
            write(&mut app, &format!("render-volume-{theme}-{lang_name}.png"), &directory, screen);
            click_text_top(&mut app, &ctx, &render_state, screen, ui::Message::RenderCardAdvanced.text(lang));
            write(&mut app, &format!("render-volume-advanced-{theme}-{lang_name}.png"), &directory, screen);
            click_text_top(&mut app, &ctx, &render_state, screen, ui::Message::RenderCardAdvanced.text(lang));
            // An HDRI environment gives the picker its selected swatch and preview rows.
            let environment = model::Environment::builtin(model::BuiltinHdri::WarmSunrise, units::Degrees::ZERO, 1.0)
                .expect("a builtin environment");
            app.tabs
                .active_mut()
                .session
                .dispatch(engine::SCENE_ENVIRONMENT_SET_ID, &serde_json::json!({ "environment": environment }))
                .expect("the environment command lands");
            let _ = settle(&mut app, &ctx, &render_state, screen);
            let output = app_frame(&mut app, &ctx, &render_state, screen, Vec::new());
            let update = output.platform_output.accesskit_update.as_ref().expect("accesskit publishes the frame");
            let selected = ui::Message::RenderEnvironmentWarmSunrise.text(lang);
            let combo = update
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    if node.role() != egui::accesskit::Role::ComboBox || node.value() != Some(selected) {
                        return None;
                    }
                    let bounds = node.bounds()?;
                    Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
                })
                .expect("the environment picker field is published");
            output.drop_without_applying_deltas();
            for events in
                [vec![egui::Event::PointerMoved(combo)], vec![pointer(combo, true)], vec![pointer(combo, false)]]
            {
                app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
            }
            write(&mut app, &format!("render-hdri-picker-{theme}-{lang_name}.png"), &directory, screen);
            // A quick final render enables Adjust; a Setup change then shows the Out of date badge.
            {
                let (render, _, _, _) = app.tabs.active_mut().render_place.page_parts();
                render.width = 320;
                render.height = 200;
                render.samples = 4;
                render.auto_size = false;
                render.denoise = true;
                render.global_light = true;
                render.studio = 40.0;
            }
            app.start_render(&ctx);
            app.tabs.active_mut().render_place.wait(&ctx, Some(&render_state));
            {
                let (render, _, _, _) = app.tabs.active_mut().render_place.page_parts();
                render.tab = ui::render_page::RenderTab::Adjust;
            }
            write(&mut app, &format!("render-adjust-{theme}-{lang_name}.png"), &directory, screen);
            {
                let (render, _, _, _) = app.tabs.active_mut().render_place.page_parts();
                render.tab = ui::render_page::RenderTab::Setup;
                render.width = 360;
            }
            write(&mut app, &format!("render-out-of-date-{theme}-{lang_name}.png"), &directory, screen);
            app.tabs.active_mut().render_place.release(&render_state);
            app.tabs.active_mut().release_target();
        }
    }
}

/// Draws the live render pane with its compact Quality preset in both themes and languages (Y60).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/render-live-pane-quality-{dark,light}-{en,ru}.png"]
fn the_live_pane_quality_preset_is_painted_in_both_themes_and_languages() {
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for (variant, theme) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        for (language, lang_name) in [(ui::settings::Language::English, "en"), (ui::settings::Language::Russian, "ru")]
        {
            let render_state = match render_state() {
                Ok(render_state) => render_state,
                Err(reason) => {
                    println!("{reason}");
                    return;
                }
            };
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let workspace =
                testkit::scratch_dir("ui-shots").join(format!("render-live-quality-{theme}-{lang_name}.json"));
            let session = crate::scene_build::demo_session().expect("the demo session builds");
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            settings.appearance.language = language;
            settings.appearance.panel_opacity = 100;
            settings.panels.scene.visible = false;
            settings.panels.inspector.visible = false;
            let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
                .expect("the application builds");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
            let document = app.tabs.active_mut();
            document.set_layout(crate::view_layout::LayoutKind::TwoColumns);
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 600.0));
            let id = document.layout.regions(area).into_iter().map(|(leaf, _)| leaf).next().expect("a leaf");
            document.layout.set_active(id);
            document.set_active_content(crate::view_layout::LeafContent::Render);
            let slots = document.render_pane_slots();
            let slot = *slots.first().expect("a live render pane");
            document.start_draft_on(slot, &ctx, Some(&render_state)).expect("first draft starts");
            document.render_slot_mut(slot).wait(&ctx, Some(&render_state));
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            let ppp = ctx.pixels_per_point();
            let size = [(WINDOW.x * ppp).round().max(1.0) as u32, (WINDOW.y * ppp).round().max(1.0) as u32];
            let rgba = paint(&render_state, &jobs, size, ppp).expect("the live pane paints");
            let name = format!("render-live-pane-quality-{theme}-{lang_name}.png");
            let path = directory.join(&name);
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("{} is in {}", name, path.display());
            app.tabs.active_mut().render_slot_mut(slot).release(&render_state);
            app.tabs.active_mut().release_target();
        }
    }
}

/// Draws the render place into one picture: the numbers, the save row and a run's progress.
///
/// The place replaces the workspace, so the picture shows what a person sees after pressing the
/// `Render` tab — and it is the only way to judge the page's density and its progress row, which a
/// rectangle test cannot answer (ADR 0211).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/render-place.png"]
fn the_render_place_is_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots/render-place").join("workspace.json");
    let session = crate::scene_build::demo_session().expect("the sample session");
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the shell builds");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);
    // The place, with a run that reports progress: the shot is taken between two frames of a real
    // render, so the bar and the counter are what the page actually draws.
    app.tabs.active_mut().render_open = true;
    // A real run at a size that finishes in a second, so the picture shows the page's own report
    // line rather than a stage no person has reached yet.
    let image = directory.join("render-place-example.png");
    let _ = std::fs::remove_file(&image);
    {
        let (settings, _, _, _) = app.tabs.active_mut().render_place.page_parts();
        settings.width = 480;
        settings.height = 360;
        settings.samples = 4;
    }
    app.start_render(&ctx);
    app.tabs.active_mut().render_place.wait(&ctx, Some(&render_state));
    // The file is the save's act, and the shot shows the row that names it (Y12).
    assert!(app.tabs.active_mut().render_place.save(image.clone()), "the place saves the image it drew");
    assert!(image.is_file(), "the place wrote its image");
    let mut jobs = Vec::new();
    for _ in 0..SETTLE_FRAMES {
        jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
    }
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let path = directory.join("render-place.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the render place is in {}", path.display());
}

/// Draws the Render place's Advanced performance selector in both themes and both languages
/// (Y68), so the row's labels, default value and fit in the 320-point rail can be read.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/render-performance-{dark,light}-{en,ru}.png"]
fn the_render_performance_row_is_painted_in_both_themes_and_languages() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for (variant, theme_name) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        for (language, lang_name) in [(ui::settings::Language::English, "en"), (ui::settings::Language::Russian, "ru")]
        {
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let workspace =
                testkit::scratch_dir("ui-shots").join(format!("render-performance-{theme_name}-{lang_name}.json"));
            let session = crate::scene_build::demo_session().expect("the demo session builds");
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            settings.appearance.language = language;
            settings.appearance.panel_opacity = 100;
            let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
                .expect("the application builds");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 3600.0));
            app.tabs.active_mut().render_open = true;
            let _ = settle(&mut app, &ctx, &render_state, screen);
            let lang = if matches!(language, ui::settings::Language::Russian) { ui::Lang::Ru } else { ui::Lang::En };
            click_text(&mut app, &ctx, &render_state, screen, ui::Message::RenderCardAdvanced.text(lang));
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            let pixels_per_point = ctx.pixels_per_point();
            let size = [
                (screen.width() * pixels_per_point).round().max(1.0) as u32,
                (screen.height() * pixels_per_point).round().max(1.0) as u32,
            ];
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the render place paints");
            let name = format!("render-performance-{theme_name}-{lang_name}.png");
            let path = directory.join(&name);
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("{} is in {}", name, path.display());
            app.tabs.active_mut().render_place.release(&render_state);
        }
    }
}

/// Draws the Render place's empty, rendering and done states at 1280 x 840 and 640 x 480 in both
/// themes, then a viewport leaf as a live render pane (U219, Y59).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/render-place-{empty,rendering,done}-{dark,light}{,-640x480}.png and render-pane-{dark,light}.png"]
fn the_render_empty_rendering_and_live_pane_states_are_painted_offscreen() {
    for (variant, suffix) in [(ThemeChoice::Dark, ""), (ThemeChoice::Light, "-light")] {
        let render_state = match render_state() {
            Ok(render_state) => render_state,
            Err(reason) => {
                println!("{reason}");
                return;
            }
        };
        let directory = testkit::ui_shots_dir().expect("the shots directory is created");
        // 1-3. The full place: empty, rendering and done at the launch size and the minimum size.
        for (size_name, window) in [("", WINDOW), ("-640x480", egui::vec2(640.0, 480.0))] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let workspace = testkit::scratch_dir("ui-shots").join(format!("render-states{suffix}{size_name}.json"));
            let session = crate::scene_build::demo_session().expect("the demo session builds");
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            settings.appearance.panel_opacity = 100;
            settings.panels.scene.visible = false;
            settings.panels.inspector.visible = false;
            let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
                .expect("the application builds");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, window);
            let write = |app: &mut App, name: &str, directory: &Path| {
                let jobs = settle(app, &ctx, &render_state, screen);
                let pixels_per_point = ctx.pixels_per_point();
                let size = [
                    (window.x * pixels_per_point).round().max(1.0) as u32,
                    (window.y * pixels_per_point).round().max(1.0) as u32,
                ];
                let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
                let path = directory.join(name);
                testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
                let picture = Picture { width: size[0], height: size[1], rgba };
                assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
                println!("{} is in {}", name, path.display());
            };
            app.tabs.active_mut().render_open = true;
            write(&mut app, &format!("render-place-empty{suffix}{size_name}.png"), &directory);
            {
                let (render, _, _, _) = app.tabs.active_mut().render_place.page_parts();
                render.width = 640;
                render.height = 400;
                render.samples = 4096;
                render.auto_size = false;
                render.denoise = false;
                render.global_light = true;
                render.studio = 40.0;
            }
            app.start_render(&ctx);
            assert!(app.tabs.active().render_place.is_running(), "the render is in flight at {size_name}");
            write(&mut app, &format!("render-place-rendering{suffix}{size_name}.png"), &directory);
            app.tabs.active_mut().render_place.cancel();
            app.tabs.active_mut().render_place.wait(&ctx, Some(&render_state));
            {
                let (render, _, _, _) = app.tabs.active_mut().render_place.page_parts();
                render.width = 320;
                render.height = 200;
                render.samples = 4;
                render.auto_size = false;
                render.denoise = false;
                render.global_light = true;
                render.studio = 40.0;
            }
            app.start_render(&ctx);
            app.tabs.active_mut().render_place.wait(&ctx, Some(&render_state));
            assert!(
                matches!(app.tabs.active_mut().render_place.stage(), ui::render_page::Stage::Done(_)),
                "the done shot finished rendering at {size_name}"
            );
            write(&mut app, &format!("render-place-done{suffix}{size_name}.png"), &directory);
            app.tabs.active_mut().render_place.release(&render_state);
        }

        // 4. A split workspace with the left leaf switched to a live render pane.
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("renderpanes{suffix}.json"));
        let session = crate::scene_build::demo_session().expect("the demo session builds");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.panel_opacity = 100;
        settings.panels.scene.visible = false;
        settings.panels.inspector.visible = false;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let write = |app: &mut App, name: &str, directory: &Path| {
            let jobs = settle(app, &ctx, &render_state, screen);
            let pixels_per_point = ctx.pixels_per_point();
            let size = [
                (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
                (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
            ];
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
            let path = directory.join(name);
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("{} is in {}", name, path.display());
        };
        app.tabs.active_mut().render_open = false;
        let document = app.tabs.active_mut();
        document.set_layout(crate::view_layout::LayoutKind::TwoColumns);
        let region_area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 600.0));
        let id = document.layout.regions(region_area).into_iter().map(|(leaf, _)| leaf).next().expect("a leaf");
        document.layout.set_active(id);
        document.set_active_content(crate::view_layout::LeafContent::Render);
        let slots = document.render_pane_slots();
        let slot = *slots.first().expect("the left leaf is a render pane");
        {
            let place = document.render_slot_mut(slot);
            let (render, _, _, _) = place.page_parts();
            render.width = 320;
            render.height = 200;
            render.samples = 8;
            render.auto_size = false;
            render.denoise = false;
            render.global_light = true;
            render.studio = 40.0;
        }
        document.start_render_on(slot, &ctx, Some(&render_state)).expect("the pane render starts");
        document.render_slot_mut(slot).wait(&ctx, Some(&render_state));
        assert!(
            matches!(document.render_slot_mut(slot).stage(), ui::render_page::Stage::Done(_)),
            "the pane render finished"
        );
        write(&mut app, &format!("render-pane{suffix}.png"), &directory);
        // 5. The compact view switcher returns the render pane to the scene, then a render pane
        // changes the workspace layout from its own layout menu (U233).
        let find_text = |app: &mut App, needle: &str, left: bool, bottom: bool| -> egui::Pos2 {
            let output = app_frame(app, &ctx, &render_state, screen, Vec::new());
            let rects = crate::test_support::drawn_text_rects(&output.shapes);
            rects
                .into_iter()
                .find(|(rect, text)| {
                    text == needle
                        && (!left || rect.center().x < screen.center().x)
                        && (!bottom || rect.center().y > screen.center().y)
                })
                .map(|(rect, _)| rect.center())
                .unwrap_or_else(|| panic!("the frame drew no `{needle}` on the requested side"))
        };
        let find_control = |app: &mut App, label: &str| -> egui::Pos2 {
            let output = app_frame(app, &ctx, &render_state, screen, Vec::new());
            let update = output.platform_output.accesskit_update.as_ref().expect("the frame reported its tree");
            update
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    if node.role() != egui::accesskit::Role::Button || node.label() != Some(label) {
                        return None;
                    }
                    let bounds = node.bounds()?;
                    let at = egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32);
                    (at.x < screen.center().x && at.y > screen.center().y).then_some(at)
                })
                .unwrap_or_else(|| panic!("the frame drew no `{label}` control"))
        };
        let click = |app: &mut App, at: egui::Pos2| {
            for events in [vec![egui::Event::PointerMoved(at)], vec![pointer(at, true)], vec![pointer(at, false)]] {
                let output = app_frame(app, &ctx, &render_state, screen, events);
                output.drop_without_applying_deltas();
            }
        };
        let scene = find_text(&mut app, text::Message::ViewContentScene.text(text::Lang::En), true, true);
        click(&mut app, scene);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        assert_eq!(
            app.tabs.active().layout.active_content(),
            crate::view_layout::LeafContent::Scene,
            "the render pane switcher returns to the scene view"
        );
        write(&mut app, &format!("render-pane-scene-return{suffix}.png"), &directory);
        app.tabs.active_mut().set_active_content(crate::view_layout::LeafContent::Render);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let layout = find_control(&mut app, text::Message::Layout.text(text::Lang::En));
        click(&mut app, layout);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        write(&mut app, &format!("render-pane-layout-menu{suffix}.png"), &directory);
        let quad = find_text(&mut app, text::Message::LayoutFourViews.text(text::Lang::En), false, false);
        click(&mut app, quad);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        assert_eq!(
            app.tabs.active().layout.kind(),
            crate::view_layout::LayoutKind::Quad,
            "the render pane layout menu changes the workspace layout"
        );
        write(&mut app, &format!("render-pane-layout-changed{suffix}.png"), &directory);
        app.tabs.active_mut().render_slot_mut(slot).release(&render_state);
        app.tabs.active_mut().release_target();
    }
}

/// Draws the selected camera card in both themes with a photographic lens: focal length, f-stop,
/// sensor height and focus distance read from the stored lens and field of view (Y31, ADR 0350).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/camera-card-{dark,light}.png"]
fn the_camera_card_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("camera-card-workspace-{name}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let root = session.project().root().id();
        let params = serde_json::to_value(engine::CameraCreate {
            parent: root,
            name: "Camera".to_owned(),
            placement: model::Placement::IDENTITY,
            projection: model::CameraProjection::DEFAULT,
            look_at: None,
        })
        .expect("params");
        let camera = session
            .dispatch(engine::scene_cmds::CAMERA_CREATE_ID, &params)
            .expect("the camera is created")
            .created_id()
            .expect("an id");
        let lens = model::CameraLens::with_sensor_height(
            testkit::millimetres(9),
            testkit::millimetres(2_000),
            testkit::millimetres(36),
        )
        .expect("a lens");
        let lens_params = serde_json::to_value(engine::CameraLensSet { camera, lens }).expect("params");
        session.dispatch(engine::scene_cmds::CAMERA_LENS_SET_ID, &lens_params).expect("the lens is set");
        let projection = model::CameraProjection::Perspective { fov_y: units::Degrees::from_millidegrees(27_000) };
        let projection_params =
            serde_json::to_value(engine::CameraProjectionSet { camera, projection }).expect("params");
        session
            .dispatch(engine::scene_cmds::CAMERA_PROJECTION_SET_ID, &projection_params)
            .expect("the projection is set");
        let look = model::look_preset("warm-print").expect("a generic look profile").look().expect("a look");
        let look_params = serde_json::to_value(engine::CameraLookSet { camera, look }).expect("look params");
        session.dispatch(engine::scene_cmds::CAMERA_LOOK_SET_ID, &look_params).expect("the look is set");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.inspector = PanelState { visible: true, expanded: true };
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().editor.select_nodes(vec![camera]);
        let _ = settle(&mut app, &ctx, &render_state, screen);

        // Open the camera card's folded sections the way a person does: press each header once.
        // The accessibility tree arrives incrementally, so nodes are collected across the frames;
        // only the camera card's own headers are pressed, the other panels are left as they open.
        let mut seen: std::collections::HashMap<egui::accesskit::NodeId, egui::accesskit::Node> =
            std::collections::HashMap::new();
        let mut pressed: Vec<String> = Vec::new();
        for _ in 0..16 {
            let output = frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
            if let Some(update) = output.platform_output.accesskit_update.as_ref() {
                for (id, node) in &update.nodes {
                    seen.insert(*id, node.clone());
                }
            }
            let at = seen.values().find_map(|node| {
                if node.role() != egui::accesskit::Role::DisclosureTriangle || node.is_expanded() != Some(false) {
                    return None;
                }
                let label = node.label()?;
                if !matches!(label, "Projection" | "Lens" | "Look" | "Frame size" | "Aim" | "Render view")
                    || pressed.iter().any(|done| done == label)
                {
                    return None;
                }
                let bounds = node.bounds()?;
                Some((
                    label.to_owned(),
                    egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32),
                ))
            });
            let Some((label, at)) = at else { break };
            pressed.push(label);
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
                let _ = frame_output(&mut app, &ctx, &render_state, screen, events);
            }
        }
        assert!(pressed.iter().any(|label| label == "Lens"), "the lens section was opened: {pressed:?}");
        assert!(pressed.iter().any(|label| label == "Look"), "the look section was opened: {pressed:?}");
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the camera card paints");
        let path = directory.join(format!("camera-card-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the camera card is in {}", path.display());

        // U239: scrub the Focus distance field and paint the card while the button is still held, so
        // the both-theme shot shows the running live value during the gesture. The Lens rows sit
        // below the folded card's first screen, so scroll the inspector to bring them into view.
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -180.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        let _ = frame_output(
            &mut app,
            &ctx,
            &render_state,
            screen,
            vec![egui::Event::PointerMoved(egui::pos2(1_100.0, 500.0)), wheel.clone()],
        );
        for _ in 0..12 {
            let _ = frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        }
        let output = frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        seen.clear();
        if let Some(update) = output.platform_output.accesskit_update.as_ref() {
            for (id, node) in &update.nodes {
                seen.insert(*id, node.clone());
            }
        }
        let focus_at = seen
            .values()
            .find_map(|node| {
                if node.role() != egui::accesskit::Role::SpinButton {
                    return None;
                }
                if (node.numeric_value()? - 2_000.0).abs() > 0.5 {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            })
            .expect("the open Lens section draws the focus field at 2000 mm");
        let before_focus = app.tabs.active().session.project().camera(camera).expect("camera").lens().focus();
        let press = |pressed| egui::Event::PointerButton {
            pos: focus_at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame_output(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(focus_at)]);
        let _ = frame_output(&mut app, &ctx, &render_state, screen, vec![press(true)]);
        let _ = frame_output(
            &mut app,
            &ctx,
            &render_state,
            screen,
            vec![egui::Event::PointerMoved(focus_at + egui::vec2(-10.0, 0.0))],
        );
        let _ = frame_output(
            &mut app,
            &ctx,
            &render_state,
            screen,
            vec![egui::Event::PointerMoved(focus_at + egui::vec2(-20.0, 0.0))],
        );
        let during_focus = app.tabs.active().session.project().camera(camera).expect("camera").lens().focus();
        assert_ne!(during_focus, before_focus, "the live focus drag wrote the lens before release");
        let live_jobs = settle(&mut app, &ctx, &render_state, screen);
        let live_rgba = paint(&render_state, &live_jobs, size, pixels_per_point).expect("the live camera card paints");
        let live_path = directory.join(format!("camera-card-live-{name}.png"));
        testkit::write_png(&live_path, size[0], size[1], &live_rgba).expect("the live picture is written");
        let live_picture = Picture { width: size[0], height: size[1], rgba: live_rgba };
        assert!(!live_picture.is_flat(), "{} draws less than one colour", live_path.display());
        println!("the live camera card is in {}", live_path.display());
        let _ = frame_output(&mut app, &ctx, &render_state, screen, vec![press(false)]);
        // U250: look through the camera so the preview row is active, then scroll to it.
        let active = app.tabs.active_mut().layout.active();
        app.tabs
            .active_mut()
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        let _ = settle(&mut app, &ctx, &render_state, screen);
        // U250: scroll to the depth-of-field row and paint the open-aperture hint and button.
        let _ = frame_output(
            &mut app,
            &ctx,
            &render_state,
            screen,
            vec![egui::Event::PointerMoved(egui::pos2(1_100.0, 500.0)), wheel.clone()],
        );
        for _ in 0..12 {
            let _ = frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        }
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let output = frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        let words = crate::test_support::drawn_text(&output.shapes);
        assert!(
            words.iter().any(|text| text.contains(ui::Message::DepthOfFieldRenderHint.text(text::Lang::En))),
            "the open-aperture camera card explains the final render and viewport preview: {words:?}"
        );
        assert!(
            words.iter().any(|text| text == ui::Message::DepthOfFieldEnablePreview.text(text::Lang::En)),
            "the open-aperture camera card offers the one-click preview button: {words:?}"
        );
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the DoF hint card paints");
        let dof_path = directory.join(format!("camera-card-dof-{name}.png"));
        testkit::write_png(&dof_path, size[0], size[1], &rgba).expect("the DoF hint picture is written");
        let dof_picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!dof_picture.is_flat(), "{} draws less than one colour", dof_path.display());
        println!("the DoF hint camera card is in {}", dof_path.display());
        // U250: a pinhole lens explains itself in place in both themes.
        let pinhole = serde_json::to_value(engine::CameraLensSet { camera, lens: model::CameraLens::PINHOLE })
            .expect("pinhole params");
        app.tabs
            .active_mut()
            .session
            .dispatch(engine::scene_cmds::CAMERA_LENS_SET_ID, &pinhole)
            .expect("the pinhole lens is set");
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let output = frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        let words = crate::test_support::drawn_text(&output.shapes);
        assert!(
            words.iter().any(|text| text.contains(ui::Message::DepthOfFieldPinhole.text(text::Lang::En))),
            "the pinhole camera card explains f/0 with the preview off: {words:?}"
        );
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the pinhole camera card paints");
        let pinhole_path = directory.join(format!("camera-card-pinhole-{name}.png"));
        testkit::write_png(&pinhole_path, size[0], size[1], &rgba).expect("the pinhole picture is written");
        let pinhole_picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!pinhole_picture.is_flat(), "{} draws less than one colour", pinhole_path.display());
        println!("the pinhole camera card is in {}", pinhole_path.display());
        app.tabs.active_mut().release_target();
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/array-tool-{dark,light}.png"]
fn the_array_tool_is_painted_offscreen_in_both_themes() {
    // U222/N49: the standalone array tool draws its six fields, mode choice and Convert to objects
    // action on the tool card and the same rows in the inspector; the node card carries no Array
    // section.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("array-tool-workspace-{name}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let params = serde_json::to_value(engine::NodeArrayCreate {
            node: model::Id::new(2).expect("the sample shelf"),
            counts: [2, 3, 1],
            spacing: [testkit::millimetres(800), testkit::millimetres(600), units::Length::ZERO],
            mode: model::ArrayMode::Linked,
        })
        .expect("params");
        let controller = session
            .dispatch(engine::NODE_ARRAY_CREATE_ID, &params)
            .expect("the array is created")
            .created_id()
            .expect("an id");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.inspector = PanelState { visible: true, expanded: true };
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        if let Some(tab) = ui::toolbars::spec::tab("model") {
            app.tabs.active_mut().editor.set_ribbon_tab(tab);
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let controller_id = {
            let project = app.tabs.active().session.project();
            let Some(record) = project.array_record(controller) else {
                panic!("the controller record exists");
            };
            assert_eq!(record.counts(), [2, 3, 1]);
            controller
        };
        {
            let document = app.tabs.active_mut();
            document.editor.select_node(Some(controller_id));
            let project = document.session.project();
            document.editor.arm_array(project, controller_id).expect("the array tool arms on the controller");
            assert_eq!(
                document.editor.array_arm().map(ui::ArrayArm::hint),
                Some(ui::Message::ArrayStepEdit),
                "the card shows the editing action"
            );
        }
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the array tool paints");
        let path = directory.join(format!("array-tool-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the array tool is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/array-card-{dark,light}.png"]
fn the_array_card_is_painted_offscreen_in_both_themes() {
    // N49: the array object is selected without arming the tool; its own inspector card draws that
    // card's header word, source, six parameters, mode choice and Convert to objects action.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("array-card-workspace-{name}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let params = serde_json::to_value(engine::NodeArrayCreate {
            node: model::Id::new(2).expect("the sample shelf"),
            counts: [2, 3, 1],
            spacing: [testkit::millimetres(800), testkit::millimetres(600), units::Length::ZERO],
            mode: model::ArrayMode::Linked,
        })
        .expect("params");
        let controller = session
            .dispatch(engine::NODE_ARRAY_CREATE_ID, &params)
            .expect("the array is created")
            .created_id()
            .expect("an id");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.inspector = PanelState { visible: true, expanded: true };
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        if let Some(tab) = ui::toolbars::spec::tab("model") {
            app.tabs.active_mut().editor.set_ribbon_tab(tab);
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().editor.select_node(Some(controller));
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the array card paints");
        let path = directory.join(format!("array-card-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the array card is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/fitting-card-{dark,light}.png"]
fn the_fitting_card_is_painted_offscreen_in_both_themes() {
    // U251: the container's fitting action opens the same insertion card as the catalogue arm, but
    // the card lists only fitting records and its commit is `catalogue.fitting.create`.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("fitting-card-workspace-{name}.json"));
        let session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let item = session
            .catalogue()
            .items()
            .find(|record| record.class().and_then(|class| class.slug()) == Some("cup-hinge-overlay"))
            .expect("the starter catalogue carries a cup hinge")
            .id();
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.inspector = PanelState { visible: true, expanded: true };
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        app.tabs.active_mut().editor.arm_fitting();
        app.tabs.active_mut().editor.set_insert_item(item);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let view = app.tabs.active().card_view(ui::Lang::En).expect("the fitting card is drawn");
        assert_eq!(view.title, Some(ui::Message::CmdCreateFitting), "the card names the fitting action");
        let records = view.records.expect("the card offers the fitting records");
        assert!(
            records.options.iter().all(|(id, _)| {
                app.tabs
                    .active()
                    .session
                    .catalogue()
                    .item(*id)
                    .and_then(|record| record.class())
                    .and_then(|class| class.traits())
                    .is_some_and(|traits| traits.level() == model::Level::Fitting)
            }),
            "only fitting records are offered"
        );
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the fitting card paints");
        let path = directory.join(format!("fitting-card-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the fitting card is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/primitive-alias-card-{dark,light}.png"]
fn the_cylinder_alias_card_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("primitive-alias-card-workspace-{name}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let root = session.project().root().id();
        let params = serde_json::to_value(engine::ObjectCylinderCreate {
            parent: root,
            name: "White melamine cylinder 18 mm".to_owned(),
            radius: testkit::millimetres(125),
            height: testkit::millimetres(600),
            segments: 48,
            placement: model::Placement::IDENTITY,
        })
        .expect("params");
        let cylinder = session
            .dispatch(engine::OBJECT_CYLINDER_CREATE_ID, &params)
            .expect("the cylinder is created")
            .created_id()
            .expect("an id");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.inspector = PanelState { visible: true, expanded: true };
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().editor.select_nodes(vec![cylinder]);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the alias card paints");
        let path = directory.join(format!("primitive-alias-card-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the cylinder alias card is in {}", path.display());
    }
}

/// Draws one frame and uploads its texture deltas, returning the egui output for its accessibility
/// tree (the shot helpers above paint a frame and drop it).
fn frame_output(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
        app.frame(ui);
    });
    let mut delta = std::mem::take(&mut output.textures_delta);
    {
        let mut renderer = render_state.renderer.write();
        for (id, images) in &delta.set {
            for image in images {
                renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
            }
        }
        for id in &delta.free {
            renderer.free_texture(id);
        }
    }
    delta.clear();
    output
}

/// Draws the box tool's base rectangle and pulled height into one picture.
///
/// The gesture is driven through the real shell with pointer events, so the shot proves the whole
/// path — the plane mapping, the wireframe prism, the live size and the grips — not only the shape
/// the editor holds. Escape drops the draft afterwards: the shot writes no scene.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/box-tool.png"]
fn the_box_tool_gesture_is_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("box-workspace.json");
    let session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the application builds");
    // The fill cells live on the Furniture tab, and the picture must show the armed cell, not the
    // tab a fresh workspace happens to open.
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);

    // Two points on the work plane, and the height the pointer pulls above the base.
    let corners = {
        let document = app.tabs.active_mut();
        // The frame cell arms the sketch's own rectangle tool, so the base is two clicks of the
        // sketch draft and the height is pulled from the figure it makes (N19).
        document.editor.start_product_box_drawing(ui::DrawTool::Rectangle);
        let rect = document.scene_rect().expect("the settled frame gives the scene a rectangle");
        let camera = document.camera();
        let project = document.session.project();
        let _ = project;
        let corner = |x: f64, y: f64, z: f64| {
            crate::gizmo_math::screen_point(camera, rect, geom::DVec3::new(x, y, z))
                .expect("the work plane is on screen")
        };
        // The pull follows the normal through the base corner, which is where a maker drags it.
        let anchor = corner(-300.0, -200.0, 0.0);
        let pull = egui::Pos2::new(anchor.x, anchor.y - 140.0);
        (anchor, corner(300.0, 200.0, 0.0), pull)
    };
    let click = |pointer: egui::Pos2, pressed: bool| egui::Event::PointerButton {
        pos: pointer,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let frames = vec![
        vec![egui::Event::PointerMoved(corners.0), click(corners.0, true), click(corners.0, false)],
        vec![egui::Event::PointerMoved(corners.1)],
        vec![click(corners.1, true), click(corners.1, false)],
        vec![egui::Event::PointerMoved(corners.2)],
        // One more frame at the same pointer: the card's area lays itself out on the frame it
        // appears, so the picture is taken once it has.
        vec![egui::Event::PointerMoved(corners.2)],
    ];
    let mut jobs = Vec::new();
    for events in frames {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            app.frame(ui);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    }
    {
        let document = app.tabs.active_mut();
        let draft = document.editor.box_draft().cloned().expect("the gesture is pulling its height");
        assert!(draft.height().is_positive(), "the height follows the pointer");
        assert_eq!(draft.sizes().map(|sizes| sizes[0].is_positive()), Some(true), "the base is the drawn box");
        assert!(document.tool_card_is_up(), "the height pull draws its tool card: {draft:?}");
    }
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("box-tool.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the box tool is in {}", path.display());
}

/// Draws three freshly built panels in both theme variants and reads their centre pixels (X182,
/// ADR 0416): no panel may turn orange or white by its id, and all three must draw the same neutral
/// placeholder. Ids 2, 3 and 4 are the three tones the old id-hashed palette handed out.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/fresh-panels-{dark,light}.png"]
fn freshly_built_panels_are_painted_in_one_neutral_tone_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let root = model::Container::new(model::Id::new(1).expect("root"), "Scene", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("a project");
    let root_id = project.root().id();
    let size = model::PanelNominalSize::new(testkit::millimetres(400), testkit::millimetres(300)).expect("a size");
    let mut panels = Vec::new();
    for index in 0..3 {
        let at =
            model::Placement::new(geom::DVec3::new((f64::from(index) - 1.0) * 500.0, 0.0, 0.0), geom::DQuat::IDENTITY)
                .expect("a place");
        let panel = project
            .add_panel(root_id, format!("Fresh {index}"), size, None, testkit::millimetres(18), at)
            .expect("a freshly built panel");
        panels.push(panel);
    }
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for (theme_name, variant) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("fresh-panels-{theme_name}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.scene.visible = false;
        settings.panels.inspector.visible = false;
        let session = engine::Session::with_directory(project.clone(), catalogue.clone());
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let centres: Vec<egui::Pos2> = {
            let document = app.tabs.active();
            let frame = document.drawn_frame();
            let scene = document.scene_rect().expect("a settled frame gives the scene a rectangle");
            panels
                .iter()
                .map(|panel| {
                    let placement = document.session.project().node(*panel).expect("the fresh panel").placement();
                    let mut world = placement.translation();
                    world.x += 200.0;
                    world.y += 150.0;
                    world.z += 9.0;
                    crate::gizmo_math::screen_point(frame.camera, scene, world).expect("the panel is on screen")
                })
                .collect()
        };
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let name = format!("fresh-panels-{theme_name}.png");
        let path = directory.join(&name);
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        let sample = |point: egui::Pos2| -> [u8; 3] {
            let centre_x = (point.x * pixels_per_point).round() as i32;
            let centre_y = (point.y * pixels_per_point).round() as i32;
            let mut sum = [0i32; 3];
            let mut count = 0i32;
            for dy in -2..=2 {
                for dx in -2..=2 {
                    let x = (centre_x + dx).clamp(0, picture.width as i32 - 1) as usize;
                    let y = (centre_y + dy).clamp(0, picture.height as i32 - 1) as usize;
                    let offset = (y * picture.width as usize + x) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += i32::from(picture.rgba[offset + channel]);
                    }
                    count += 1;
                }
            }
            [(sum[0] / count) as u8, (sum[1] / count) as u8, (sum[2] / count) as u8]
        };
        let colours: Vec<[u8; 3]> = centres.into_iter().map(sample).collect();
        println!("{name}: fresh panel centre colours {colours:?}");
        for (panel, colour) in panels.iter().zip(&colours) {
            let spread = colour.iter().max().expect("channels") - colour.iter().min().expect("channels");
            assert!(
                spread <= 28,
                "{name}: freshly built panel #{} is tinted ({colour:?}, spread {spread}), not neutral",
                panel.get()
            );
        }
        for (index, colour) in colours.iter().enumerate() {
            for other in colours.iter().skip(index + 1) {
                let difference = colour
                    .iter()
                    .zip(other.iter())
                    .map(|(a, b)| i32::from(*a) - i32::from(*b))
                    .map(i32::abs)
                    .max()
                    .unwrap_or(0);
                assert!(
                    difference <= 18,
                    "{name}: fresh panels {colour:?} and {other:?} draw different placeholder tones ({difference})"
                );
            }
        }
    }
}

/// Draws a picked panel in both theme variants: its silhouette in the selection ink and the
/// screen-space outline over the shaded board (X161, X168).
///
/// The rectangles cannot answer whether a pick reads: the face tint alone was almost invisible on a
/// board, so the picture is what says the edges now show.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/selection-highlight-{dark,light}.png"]
fn a_picked_panel_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    // The default ink and width in both themes, and one workspace-chosen colour and width, so the
    // picture says the settings reach the outline and the tint alike (U196).
    let custom = ui::settings::SelectionSettings { width_points: 3.0, color: Some([255, 64, 48]) };
    for (name, variant, selection) in [
        ("dark", ThemeChoice::Dark, ui::settings::SelectionSettings::default()),
        ("light", ThemeChoice::Light, ui::settings::SelectionSettings::default()),
        ("custom", ThemeChoice::Dark, custom),
    ] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("selection-workspace-{name}.json"));
        let session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.selection = selection.clone();
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let panel = model::Id::new(2).expect("the sample panel");
        app.tabs.active_mut().editor.select_nodes(vec![panel]);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        assert_eq!(
            app.tabs.active().highlighted_edges().len(),
            1,
            "the picked panel's silhouette is kept for the outline"
        );
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the picked panel paints");
        let path = directory.join(format!("selection-highlight-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        let ink = ui::theme::scene_ink(selection.ink());
        let painted = picture.near(ink);
        assert!(painted > 100, "the picked panel's outline reaches the picture in {name}: {painted} pixels");
        println!("the selection highlight is in {}", path.display());
    }
}

/// The size of the contour overlay's own shot, in points.
const OVERLAY_SHOT: egui::Vec2 = egui::vec2(520.0, 360.0);

/// The scale the overlay's shot is drawn at, in pixels per point.
///
/// The pair is 2 and 3.5 points wide, and at 1:1 the casing under the ink is a band under a pixel:
/// a stroke that thin cannot be counted, and this picture is here to be counted as well as looked
/// at. At 2:1 the casing is a band of a pixel and a half and both inks have a solid core; the
/// picture is the same drawing at double size, so what it shows is what a person sees magnified.
const OVERLAY_SCALE: f32 = 2.0;

/// How far the camera of the overlay's shot stands from the drawing, in millimetres.
const OVERLAY_CAMERA_MM: f64 = 750.0;

/// The point of the drawing the overlay's camera looks at, in millimetres: the middle of the
/// sketch, so the whole shape is in the picture.
const OVERLAY_CAMERA_TARGET: [f64; 3] = [150.0, 80.0, 0.0];

/// How far one pixel of a shot may be from an ink and still count as that ink.
///
/// The strokes have solid cores, so the tolerance only absorbs the rounding of the colour that
/// reaches the target; it is smaller than the distance between any two of the inks and the board.
const INK_TOLERANCE: i32 = 12;

/// The two boards the overlay is drawn over: the neutral placeholder every unassigned panel wears
/// since X182, and the dark tone every edge band wears.
///
/// A colour literal is not the theme's business in a test, and these two are read from the scene
/// rather than picked here, so a picture of the overlay moves when the material does.
fn boards() -> [(&'static str, egui::Color32); 2] {
    [
        ("panel", screen_ink(crate::scene_build::PANEL_PLACEHOLDER_COLOR)),
        ("band", screen_ink(crate::scene_build::EDGE_BAND_COLOR)),
    ]
}

/// A linear scene colour as the screen draws it: the sRGB transfer of each channel, without the
/// final render's tone curve, because the shot paints a surface rather than the light on one.
fn screen_ink(linear: [f32; 4]) -> egui::Color32 {
    let channel = |value: f32| {
        let value = value.clamp(0.0, 1.0);
        let encoded = if value <= 0.003_130_8 { value * 12.92 } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
        (encoded * 255.0).round() as u8
    };
    egui::Color32::from_rgb(channel(linear[0]), channel(linear[1]), channel(linear[2]))
}

/// A project with one closed sketch, and an edit of it that has already moved a corner.
///
/// The working copy differs from the shape the edit started from, which is the state the owner's
/// report is about: both are on screen at once and the change has to be readable.
fn overlay_draft() -> (model::Project, ui::ContourEdit) {
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let rectangle = model::Path::polyline(
        vec![
            [testkit::millimetres(0), testkit::millimetres(0)],
            [testkit::millimetres(300), testkit::millimetres(0)],
            [testkit::millimetres(300), testkit::millimetres(200)],
            [testkit::millimetres(0), testkit::millimetres(200)],
        ],
        true,
    )
    .expect("a closed rectangle");
    let sketch = project
        .add_object(root, "Sketch", model::Placement::IDENTITY, model::Geometry::Path(rectangle))
        .expect("a path object");
    let mut edit = ui::ContourEdit::start(&project, ui::ContourTarget::Path(sketch)).expect("a path is editable");
    let first = edit.draft().id_at(0).expect("a closed sketch has a first side");
    edit.move_corner_at(
        model::PathCorner::Start(first),
        [testkit::millimetres(60), testkit::millimetres(-40)],
        model::CornerMove::Free,
    )
    .expect("the corner moves");
    (project, edit)
}

/// Draws the contour overlay over a light and a dark board, in both variants (X97).
///
/// The owner reported the two shapes as almost one colour, which a rectangle test cannot answer:
/// the question is what the two inks look like over a material, and a material is a picture. The
/// shot paints the real gizmo — base, casing, working copy and grips — over the bright beech face
/// and the dark band tone, in both variants, and counts the pixels of each ink, so the pair is
/// known to reach the screen and the board to remain the ground of the picture.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/contour-overlay-*.png"]
fn the_contour_overlay_reads_over_a_light_and_a_dark_board() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, OVERLAY_SHOT);
    let [x, y, z] = OVERLAY_CAMERA_TARGET;
    let camera =
        scene::Camera::new(geom::DVec3::new(x, y, z), OVERLAY_CAMERA_MM).expect("a camera at the shot's distance");
    let (project, edit) = overlay_draft();

    for dark in [true, false] {
        for (board_name, board) in boards() {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(OVERLAY_SCALE);
            let preference = if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light };
            theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
            let mut inks = (egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT, egui::Color32::TRANSPARENT);
            let mut jobs = Vec::new();
            for _ in 0..SETTLE_FRAMES {
                jobs = paint_frame(&ctx, &render_state, screen, Vec::new(), |ui| {
                    ui.painter().rect_filled(screen, 0.0, board);
                    inks = (theme::original(ui), theme::working_copy(ui), theme::casing(ui));
                    let _ =
                        contour_gizmo::ContourGizmo::default().paint(ui, screen.shrink(24.0), camera, &project, &edit);
                });
            }
            let pixels_per_point = ctx.pixels_per_point();
            let size = [
                (OVERLAY_SHOT.x * pixels_per_point).round().max(1.0) as u32,
                (OVERLAY_SHOT.y * pixels_per_point).round().max(1.0) as u32,
            ];
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the overlay paints");
            let path =
                directory.join(format!("contour-overlay-{}-{board_name}.png", if dark { "dark" } else { "light" }));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            // Both inks of the pair reach the screen, and the casing under the working copy is
            // there to hold it off a board of its own colour.
            let (original, working, casing) = (picture.near(inks.0), picture.near(inks.1), picture.near(inks.2));
            assert!(
                original >= 100,
                "{}: the shape the edit started from reaches {original} pixels of its ink",
                path.display()
            );
            assert!(working >= 800, "{}: the working copy reaches {working} pixels", path.display());
            assert!(casing >= 300, "{}: the casing reaches {casing} pixels", path.display());
            // The board is still the ground of the picture: the overlay is a line, not a veil.
            let board_pixels = picture.near(board);
            assert!(
                board_pixels * 2 > picture.pixels(),
                "{}: the board covers {board_pixels} of {} pixels",
                path.display(),
                picture.pixels()
            );
            println!("{}: original {original}, working {working}, casing {casing}", path.display());
        }
    }
}

/// Draws the sketch overlay while a corner above the work plane captures the pointer.
///
/// The picture is the one the owner's report could not be answered from rectangles: the marker of a
/// snap and the end of the preview edge must be the same pixel, because the click stores exactly the
/// point the marker names (U119). The mode is the workspace's 2.5D reading, so the answer is the
/// candidate's foot on the drawing plane and the preview runs from the first point to that foot.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/snap-marker.png"]
fn the_snap_marker_is_painted_on_the_end_of_the_preview() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("snap-workspace.json");
    // A block hanging above the drawing plane, so the two readings of a candidate are far apart on
    // screen: the picture is about that distance, and a floor panel's 18 mm is a few pixels.
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let raised = model::Placement::new(geom::DVec3::new(420.0, -320.0, 320.0), model::Placement::IDENTITY.rotation())
        .expect("a place above the plane");
    project
        .add_object(root, "Raised", raised, model::Geometry::mesh(testkit::cube_mesh(testkit::millimetres(120))))
        .expect("a block above the plane");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the application builds");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);

    // A corner of that block, above the drawing plane, and the plane point the first click of the
    // sketch takes. The pointer goes where the eye sees the corner.
    let (first, candidate) = {
        let document = app.tabs.active_mut();
        document.editor.start_drawing(ui::DrawTool::Line);
        let rect = document.scene_rect().expect("the settled frame gives the scene a rectangle");
        let camera = document.camera();
        let project = document.session.project();
        let sight = document.editor.flags().sight();
        let candidate = project
            .snap_marks(sight)
            .into_iter()
            .find(|mark| mark.point.z > 250.0)
            .expect("the sample scene has a corner above the plane");
        let first = crate::gizmo_math::screen_point(camera, rect, geom::DVec3::new(140.0, -320.0, 0.0))
            .expect("the work plane is on screen");
        let at = crate::gizmo_math::screen_point(camera, rect, candidate.point).expect("the corner is on screen");
        (first, at)
    };
    let click = |pointer: egui::Pos2, pressed: bool| egui::Event::PointerButton {
        pos: pointer,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let frames = vec![
        vec![egui::Event::PointerMoved(first), click(first, true), click(first, false)],
        vec![egui::Event::PointerMoved(candidate)],
        vec![egui::Event::PointerMoved(candidate)],
        vec![egui::Event::PointerMoved(candidate)],
    ];
    let mut jobs = Vec::new();
    for events in frames {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            app.frame(ui);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    }

    // The marker is drawn at the point the draft stores, so the overlay's own value answers both:
    // the place the click takes and the end of the preview edge the picture shows.
    {
        let document = app.tabs.active();
        let placed = document.draw_gizmo.hover_point().expect("the pointer places a point");
        let marker = document.draw_gizmo.hover_screen().expect("a marker at the point it stores");
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        let stored = geom::DVec3::new(placed[0].millimetres_f64(), placed[1].millimetres_f64(), 0.0);
        let drawn = crate::gizmo_math::screen_point(document.camera(), rect, stored).expect("the point is on screen");
        assert!(
            (marker - drawn).length() < 0.5,
            "the marker stands on the point the click stores: {marker:?} against {drawn:?}"
        );
        assert_ne!(
            document.draw_gizmo.snap_kind(),
            Some(model::SnapKind::Grid),
            "a corner of the scene took the pointer"
        );
    }

    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("snap-marker.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the snap marker is in {}", path.display());
}

/// Draws a 3D sketch started on a board's top face: the plane guide and the marker on that face.
///
/// The picture is the one the 3D mode's switch cannot be answered from rectangles: the plane a sketch
/// is stored on is the face under its first click, so the guide's cross and the marker stand on the
/// board and not on the floor, and the preview edge runs in that face (U121). The mode is the
/// workspace's 3D reading; a click on the board's top face starts the draft and the pointer then
/// moves to its other corner.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/work-plane.png"]
fn the_sketch_on_a_face_plane_is_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("plane-workspace.json");
    // A block standing 320 mm above the floor: its top face is far enough from the world XY for the
    // picture to show which plane the sketch took.
    let mut project = testkit::sample_project();
    let root = project.root().id();
    let raised = model::Placement::new(geom::DVec3::new(420.0, -320.0, 320.0), model::Placement::IDENTITY.rotation())
        .expect("a place above the floor");
    project
        .add_object(root, "Raised", raised, model::Geometry::mesh(testkit::cube_mesh(testkit::millimetres(120))))
        .expect("a block above the floor");
    let session = engine::Session::with_directory(project, testkit::sample_catalog());
    let mut settings = Settings::default();
    settings.snaps.mode = model::SnapMode::Space;
    let mut app =
        App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the application builds");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);

    // The middle of the block's top face, its corners 60 mm either way, and the pointer beside one of
    // them so the sketch's own corner captures it in the 3D reading.
    let top = geom::DVec3::new(420.0, -320.0, 380.0);
    let (first, beside) = {
        let document = app.tabs.active_mut();
        document.editor.start_drawing(ui::DrawTool::Line);
        let rect = document.scene_rect().expect("the settled frame gives the scene a rectangle");
        let camera = document.camera();
        let first = crate::gizmo_math::screen_point(camera, rect, top).expect("the face is on screen");
        (first, first + egui::vec2(24.0, 0.0))
    };
    let click = |pointer: egui::Pos2, pressed: bool| egui::Event::PointerButton {
        pos: pointer,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let frames = vec![
        vec![egui::Event::PointerMoved(first)],
        vec![egui::Event::PointerMoved(first), click(first, true), click(first, false)],
        vec![egui::Event::PointerMoved(beside)],
        vec![egui::Event::PointerMoved(beside)],
    ];
    let mut jobs = Vec::new();
    for events in frames {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            app.frame(ui);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    }

    // The click on the face froze that face's plane, and the pointer beside the first point still
    // stores a point of it: the plane is not the floor, and the draft is not the camera's.
    {
        let document = app.tabs.active();
        let rect = document.scene_rect().expect("a drawn frame gives the scene a rectangle");
        let camera = document.camera();
        let plane = document.draw_gizmo.plane(camera);
        assert!(
            (plane.normal() - geom::DVec3::Z).length() < 1.0e-6,
            "the plane of the block's top face is horizontal: {:?}",
            plane.normal()
        );
        let plane_local = document.draw_gizmo.hover_point().expect("the pointer stores a point of the plane");
        let stored = plane.world(geom::DVec2::new(plane_local[0].millimetres_f64(), plane_local[1].millimetres_f64()));
        assert!((stored.z - top.z).abs() < 0.5, "the sketch is stored on the face, not on the floor: {stored:?}");
        let marker = document.draw_gizmo.hover_screen().expect("a marker at the point it stores");
        let drawn = crate::gizmo_math::screen_point(camera, rect, stored).expect("the point is on screen");
        assert!(
            (marker - drawn).length() < 0.5,
            "the marker stands on the point the click stores: {marker:?} against {drawn:?}"
        );
    }

    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("work-plane.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the sketch on the face plane is in {}", path.display());
}

/// Draws the product card in both theme variants: its number column and its folded class tree.
///
/// The picture answers the two questions a rectangle cannot: whether the three fields start on one
/// x with their unit outside the box, and whether a fold reads as the scene tree's fold rather than
/// as an indent. The card is the numeric path into `product.create` (ADR 0100), so a picture of it
/// is read before the fields it is about to grow are added.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/product-card-{dark,light}.png"]
fn the_product_card_is_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join("product-card-workspace.json");
        let session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        // The picture is the settled card, not a frame of its fade-in: an `Area` fades over the
        // style's animation time, which the shot's rapid frames never reach.
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.product_card.start();
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        assert!(app.product_card.is_open(), "the card is up");
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the card paints");
        let name = match variant {
            ThemeChoice::Light => "product-card-light.png",
            ThemeChoice::Dark | ThemeChoice::System => "product-card-dark.png",
        };
        let path = directory.join(name);
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the product card is in {}", path.display());
    }
}

/// Draws the selected product-frame card in both theme variants: its envelope dimensions and the
/// controls it no longer carries (U221).
///
/// The picture answers what a headless text assertion cannot: the three dimension fields share the
/// inspector's label and field columns in both themes, the card has no generic container, array or
/// contact-plane sections, and the numbers fit the narrowest inspector panel.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/frame-card-{dark,light}.png"]
fn the_frame_card_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join("frame-card-workspace.json");
        let (project, product) = testkit::sample_product_project();
        let session = engine::Session::with_directory(project, testkit::sample_catalog());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let panel = PanelState { visible: true, expanded: true };
        settings.panels.inspector = panel;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        app.tabs.active_mut().editor.select_node(Some(product));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame card paints");
        let name = match variant {
            ThemeChoice::Light => "frame-card-light.png",
            ThemeChoice::Dark | ThemeChoice::System => "frame-card-dark.png",
        };
        let path = directory.join(name);
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the frame card is in {}", path.display());
    }
}

/// Draws the catalogue material picker in both theme variants: its families, search, rows and
/// preview over the scene.
///
/// The picture answers what the rectangles cannot: the two floating surfaces share one opaque fill
/// and one hairline in both variants, a long record name is truncated inside its column instead of
/// widening the browser, and the three columns read as one list and one preview (U141).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/material-picker-{dark,light}.png"]
fn the_material_picker_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join("material-picker-workspace.json");
        let session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let panel = model::Id::new(2).expect("the sample panel");
        let document = app.tabs.active_mut();
        document.editor.select_nodes(vec![panel]);
        document
            .editor
            .open_material_picker(panel, document.session.project().panel(panel).and_then(model::Panel::material));
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        assert!(app.tabs.active().material_picker_is_open(), "the picker is up");
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the picker paints");
        let name = match variant {
            ThemeChoice::Light => "material-picker-light.png",
            ThemeChoice::Dark | ThemeChoice::System => "material-picker-dark.png",
        };
        let path = directory.join(name);
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the material picker is in {}", path.display());
    }
}

/// Draws the catalogue card with a record's render appearance in both theme variants (O46).
///
/// The picture answers what headless rectangles cannot: the two appearance pickers sit in the
/// card's narrow column, their labels align with the record's other rows, and a base and finish
/// read as names in both the dark and light chrome.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/catalogue-card-{dark,light}.png"]
fn the_catalogue_card_appearance_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let root = testkit::scratch_dir("ui-shots/catalogue-card");
    let package = root.join("packages").join("starter");
    std::fs::create_dir_all(package.join("items")).expect("the package folder");
    std::fs::write(root.join("directory.json"), r#"{"version":1,"packages":["starter"]}"#).expect("the list");
    std::fs::write(package.join("manifest.json"), r#"{"version":2,"id":1,"name":"Starter"}"#).expect("the manifest");
    std::fs::write(
        package.join("registry.json"),
        r#"{
            "version": 2,
            "kinds": [{"code": 5, "slug": "edge-banding", "label": "Edge banding",
                       "accepts": [1, 2], "required": [1, 2], "traits": ["banded"]}],
            "properties": [
                {"code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 400, "max_um": 1000000},
                {"code": 2, "slug": "width", "label": "Width", "type": "length", "min_um": 400, "max_um": 1000000}
            ]
        }"#,
    )
    .expect("the registry");
    std::fs::write(
        package.join("items").join("edge-banding-1.json"),
        r#"{
            "id": "1-1", "kind": "edge-banding", "name": "Oak ABS edge 0.5 x 22", "slug": "oak-abs-edge",
            "props": {
                "thickness": {"type": "length", "value": 500},
                "width": {"type": "length", "value": 22000}
            },
            "render_material": {"base": 4, "finish": 9}
        }"#,
    )
    .expect("the record");
    let library = materials::Catalog::from(
        materials::Library::new([
            materials::Material::of_base(
                materials::MaterialId::new(4).expect("an id"),
                "EGGER H1424 Oak",
                materials::Base::matte([0.5, 0.4, 0.25]).expect("a base"),
            )
            .expect("a material"),
            materials::Material::new(
                materials::MaterialId::new(9).expect("an id"),
                "Satin lacquer",
                None,
                Some(materials::Coat::glossed(85.0).expect("a coat")),
            )
            .expect("a material"),
        ])
        .expect("a library"),
    );
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, WINDOW.y));
    for (preference, name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        let ctx = egui::Context::default();
        ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
        ui::set_language(&ctx, ui::Lang::En);
        let mut editor = ui::CatalogueEditor::open(&root);
        editor.set_materials(library.clone());
        editor.select(model::ItemId::new(1, 1).expect("an id"));
        let mut jobs = Vec::new();
        for _ in 0..SETTLE_FRAMES {
            jobs = paint_frame(&ctx, &render_state, screen, Vec::new(), |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                editor.show(ui);
            });
            while let Some(query) = editor.take_query() {
                let Some(catalogue) = editor.catalogue_shared() else { break };
                let answer = catalogue.query(&query);
                editor.set_answer(query, answer);
            }
        }
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (screen.width() * pixels_per_point).round().max(1.0) as u32,
            (screen.height() * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the card paints");
        let path = directory.join(format!("catalogue-card-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the catalogue card is in {}", path.display());
    }
}

/// Draws the catalogue window with a human-unit price, where-to-buy quote and the read-only
/// starter package in both themes (O47).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/catalogue-o47-{price,readonly}-{dark,light}.png"]
fn the_catalogue_o47_window_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let root = testkit::scratch_dir("ui-shots/catalogue-o47");
    let package = root.join("packages").join("starter");
    std::fs::create_dir_all(package.join("items")).expect("the package folder");
    std::fs::write(root.join("directory.json"), r#"{"version":1,"packages":["starter"]}"#).expect("the list");
    std::fs::write(package.join("manifest.json"), r#"{"version":2,"id":1,"name":"Starter"}"#).expect("the manifest");
    std::fs::write(
        package.join("registry.json"),
        r#"{
            "version": 2,
            "kinds": [{"code": 1, "slug": "sheet-material", "label": "Sheet material",
                       "accepts": [1, 2], "required": [1], "traits": ["sheet", "price-sheet"]}],
            "properties": [
                {"code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000},
                {"code": 2, "slug": "price", "label": "Price", "type": "money"}
            ],
            "systems": [{"id": "erp", "label": "ERP"}]
        }"#,
    )
    .expect("the registry");
    let price = catalog::Price::imported(
        catalog::Money::from_minor(123_450),
        catalog::Currency::new("RUB", 100).expect("a currency"),
        catalog::ExternalSystemId::new("erp").expect("a system"),
        catalog::Date::new(2026, 11, 20).expect("a date"),
    );
    std::fs::write(
        package.join("items").join("sheet-material-1.json"),
        serde_json::json!({
            "id": "1-1", "kind": "sheet-material", "name": "Oak board", "slug": "oak-board",
            "props": {
                "thickness": {"type": "length", "value": 18000},
                "price": serde_json::to_value(catalog::PropertyValue::Money(price)).expect("a price")
            }
        })
        .to_string(),
    )
    .expect("the record");
    let overlays = package.join("overlays");
    std::fs::create_dir_all(&overlays).expect("the overlays folder");
    std::fs::write(
        overlays.join("erp-prices.json"),
        serde_json::json!({
            "version": 1, "kind": "price", "source": "erp", "currency": "RUB",
            "date": { "year": 2026, "month": 11, "day": 20 },
            "rows": [{ "id": "1-1", "price_minor": 999050 }]
        })
        .to_string(),
    )
    .expect("the quote");
    let read_only_root = testkit::scratch_dir("ui-shots/catalogue-o47-readonly");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, WINDOW.y));
    for (preference, name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        let ctx = egui::Context::default();
        ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
        ui::set_language(&ctx, ui::Lang::En);
        let mut editor = ui::CatalogueEditor::open(&root);
        editor.select(model::ItemId::new(1, 1).expect("an id"));
        let mut jobs = Vec::new();
        for _ in 0..SETTLE_FRAMES {
            jobs = paint_frame(&ctx, &render_state, screen, Vec::new(), |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                editor.show(ui);
            });
            while let Some(query) = editor.take_query() {
                let Some(catalogue) = editor.catalogue_shared() else { break };
                let answer = catalogue.query(&query);
                editor.set_answer(query, answer);
            }
        }
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (screen.width() * pixels_per_point).round().max(1.0) as u32,
            (screen.height() * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the price window paints");
        let path = directory.join(format!("catalogue-o47-price-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the priced catalogue window is in {}", path.display());

        let mut starter = ui::CatalogueEditor::open(&read_only_root);
        let mut jobs = Vec::new();
        for _ in 0..SETTLE_FRAMES {
            jobs = paint_frame(&ctx, &render_state, screen, Vec::new(), |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                starter.show(ui);
            });
            while let Some(query) = starter.take_query() {
                let Some(catalogue) = starter.catalogue_shared() else { break };
                let answer = catalogue.query(&query);
                starter.set_answer(query, answer);
            }
        }
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the read-only window paints");
        let path = directory.join(format!("catalogue-o47-readonly-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the read-only catalogue window is in {}", path.display());
    }
}

/// Draws the catalogue window at the 720 px minimum width in both languages and themes (O48).
///
/// The picture answers what the rectangle test cannot: the two-row toolbar, the truncated folder
/// path with its tooltip, the dirty badge and the status revision all fit one window.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/catalogue-o48-{en,ru}-{dark,light}.png"]
fn the_catalogue_o48_toolbar_fits_seven_twenty_in_both_languages() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let root = testkit::scratch_dir("ui-shots/catalogue-o48");
    let package = root.join("packages").join("starter");
    std::fs::create_dir_all(package.join("items")).expect("the package folder");
    std::fs::write(root.join("directory.json"), r#"{"version":1,"packages":["starter"]}"#).expect("the list");
    std::fs::write(
        package.join("manifest.json"),
        serde_json::to_string(&catalog::ManifestWire::new(1, "Starter")).expect("the manifest"),
    )
    .expect("the manifest");
    std::fs::write(
        package.join("registry.json"),
        r#"{
            "version": 2,
            "kinds": [{"code": 1, "slug": "sheet-material", "label": "Sheet material",
                       "accepts": [1, 2], "required": [1], "traits": ["sheet", "price-sheet"]}],
            "properties": [
                {"code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000},
                {"code": 2, "slug": "color", "label": "Decor", "type": "text", "max_chars": 48}
            ]
        }"#,
    )
    .expect("the registry");
    std::fs::write(
        package.join("items").join("sheet-material-1.json"),
        r#"{
            "id": "1-1", "kind": "sheet-material", "name": "White melamine chipboard 18 mm", "slug": "white-melamine",
            "props": {"thickness": {"type": "length", "value": 18000}, "color": {"type": "text", "value": "white"}}
        }"#,
    )
    .expect("the record");
    let supplier = root.join("packages").join("supplier");
    std::fs::create_dir_all(supplier.join("items")).expect("the supplier folder");
    std::fs::write(
        supplier.join("manifest.json"),
        serde_json::to_string(&catalog::ManifestWire::new(2, "Supplier")).expect("the supplier manifest"),
    )
    .expect("the supplier manifest");
    std::fs::write(supplier.join("registry.json"), r#"{"version":2}"#).expect("the supplier registry");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720.0, 600.0));
    for (preference, name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for (lang, code) in [(ui::Lang::En, "en"), (ui::Lang::Ru, "ru")] {
            let ctx = egui::Context::default();
            ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
            ui::set_language(&ctx, lang);
            let mut editor = ui::CatalogueEditor::open(&root);
            editor.select(model::ItemId::new(1, 1).expect("an id"));
            let mut jobs = Vec::new();
            for _ in 0..SETTLE_FRAMES {
                jobs = paint_frame(&ctx, &render_state, screen, Vec::new(), |ui| {
                    ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                    editor.show(ui);
                });
                while let Some(query) = editor.take_query() {
                    let Some(catalogue) = editor.catalogue_shared() else { break };
                    let answer = catalogue.query(&query);
                    editor.set_answer(query, answer);
                }
            }
            let pixels_per_point = ctx.pixels_per_point();
            let size = [
                (screen.width() * pixels_per_point).round().max(1.0) as u32,
                (screen.height() * pixels_per_point).round().max(1.0) as u32,
            ];
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the 720 window paints");
            let path = directory.join(format!("catalogue-o48-{code}-{name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the 720 catalogue window is in {}", path.display());
        }
    }
}

/// Draws the O49 nomenclature card and kind-specific table for a board, hardware and a tool, at
/// the wide window and at 720 px in both themes.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/catalogue-o49-*.png"]
fn the_catalogue_o49_kind_cards_and_tables_are_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let root = testkit::scratch_dir("ui-shots/catalogue-o49");
    let package = root.join("packages").join("starter");
    std::fs::create_dir_all(package.join("items")).expect("the package folder");
    std::fs::create_dir_all(package.join("overlays")).expect("the overlays folder");
    std::fs::write(root.join("directory.json"), r#"{"version":1,"packages":["starter"]}"#).expect("the list");
    std::fs::write(package.join("manifest.json"), r#"{"version":2,"id":1,"name":"Starter"}"#).expect("the manifest");
    std::fs::write(
        package.join("registry.json"),
        serde_json::json!({
            "version": 2,
            "kinds": [
                {
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "accepts": [1, 2, 3, 4, 5, 6], "required": [1],
                    "traits": ["sheet", "nestable", "bought", "price-sheet"]
                },
                {
                    "code": 2, "slug": "component", "label": "Component",
                    "accepts": [7, 8, 9, 10, 5, 6], "required": [7, 8, 9],
                    "traits": ["piece", "bought", "price-piece"]
                },
                {
                    "code": 3, "slug": "saw-blade", "label": "Saw blade",
                    "accepts": [11, 12, 5, 6], "required": [11],
                    "traits": ["saw", "piece", "bought", "price-piece"]
                }
            ],
            "properties": [
                {"code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 400, "max_um": 1000000},
                {"code": 2, "slug": "color", "label": "Decor", "type": "text", "max_chars": 48},
                {"code": 3, "slug": "sheet-length", "label": "Sheet length", "type": "length", "min_um": 400, "max_um": 6000000},
                {"code": 4, "slug": "sheet-width", "label": "Sheet width", "type": "length", "min_um": 400, "max_um": 6000000},
                {"code": 5, "slug": "price", "label": "Price", "type": "money"},
                {"code": 6, "slug": "group", "label": "Stock group", "type": "text", "max_chars": 64},
                {"code": 7, "slug": "length", "label": "Length", "type": "length", "min_um": 400, "max_um": 6000000},
                {"code": 8, "slug": "width", "label": "Width", "type": "length", "min_um": 400, "max_um": 1000000},
                {"code": 9, "slug": "depth", "label": "Depth", "type": "length", "min_um": 400, "max_um": 1000000},
                {"code": 10, "slug": "article", "label": "Article", "type": "text", "max_chars": 32},
                {"code": 11, "slug": "kerf", "label": "Kerf", "type": "length", "min_um": 400, "max_um": 1000000},
                {"code": 12, "slug": "cutting-length", "label": "Cutting length", "type": "length", "min_um": 400, "max_um": 1000000}
            ],
            "folders": [
                {"code": 1, "slug": "materials", "label": "Materials"},
                {"code": 2, "slug": "components", "label": "Components"},
                {"code": 3, "slug": "tools", "label": "Tools"}
            ],
            "systems": [{"id": "erp", "label": "ERP"}]
        })
        .to_string(),
    )
    .expect("the registry");
    let money = |minor: u64| {
        serde_json::to_value(catalog::PropertyValue::Money(catalog::Price::typed(
            catalog::Money::from_minor(minor),
            catalog::Currency::new("RUB", 100).expect("a currency"),
        )))
        .expect("a price value")
    };
    std::fs::write(
        package.join("items").join("sheet-material-1.json"),
        serde_json::json!({
            "id": "1-1", "kind": "sheet-material", "name": "White melamine chipboard 18 mm", "slug": "white-melamine",
            "folder": "materials",
            "props": {
                "thickness": {"type": "length", "value": 18000},
                "color": {"type": "text", "value": "white"},
                "sheet-length": {"type": "length", "value": 2800000},
                "sheet-width": {"type": "length", "value": 2070000},
                "group": {"type": "text", "value": "chipboard-18-white"},
                "price": money(240_000)
            },
            "render_material": {"base": 4}
        })
        .to_string(),
    )
    .expect("the board record");
    std::fs::write(
        package.join("items").join("component-2.json"),
        serde_json::json!({
            "id": "1-2", "kind": "component", "name": "Adjustable leg 60 x 60 x 50", "slug": "leg-60",
            "folder": "components",
            "props": {
                "length": {"type": "length", "value": 60000},
                "width": {"type": "length", "value": 60000},
                "depth": {"type": "length", "value": 50000},
                "article": {"type": "text", "value": "LEG-60"},
                "group": {"type": "text", "value": "leg-60"},
                "price": money(18_000)
            }
        })
        .to_string(),
    )
    .expect("the hardware record");
    std::fs::write(
        package.join("items").join("saw-blade-3.json"),
        serde_json::json!({
            "id": "1-3", "kind": "saw-blade", "name": "4 mm kerf blade", "slug": "blade-4",
            "folder": "tools",
            "props": {
                "kerf": {"type": "length", "value": 4000},
                "cutting-length": {"type": "length", "value": 30000},
                "group": {"type": "text", "value": "blade-4"},
                "price": money(45_000)
            }
        })
        .to_string(),
    )
    .expect("the tool record");
    std::fs::write(
        package.join("overlays").join("erp-stock.json"),
        serde_json::json!({
            "version": 1, "kind": "stock", "source": "erp",
            "date": { "year": 2026, "month": 11, "day": 20 },
            "rows": [
                {"id": "1-1", "on_hand": 24},
                {"id": "1-2", "on_hand": 120},
                {"id": "1-3", "on_hand": 6}
            ]
        })
        .to_string(),
    )
    .expect("the stock overlay");
    let materials = materials::Catalog::from(
        materials::Library::new([materials::Material::of_base(
            materials::MaterialId::new(4).expect("an id"),
            "EGGER H1424 Oak",
            materials::Base::matte([0.72, 0.65, 0.56]).expect("a base"),
        )
        .expect("a material")])
        .expect("a library"),
    );
    let targets = [
        (1u16, model::ItemId::new(1, 1).expect("an id"), "board"),
        (2, model::ItemId::new(1, 2).expect("an id"), "hardware"),
        (3, model::ItemId::new(1, 3).expect("an id"), "tool"),
    ];
    for (preference, theme_name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for (kind, id, kind_name) in targets {
            for (width, width_name) in [(1400.0f32, "wide"), (720.0, "720")] {
                let ctx = egui::Context::default();
                ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
                ui::set_language(&ctx, ui::Lang::En);
                ctx.all_styles_mut(|style| style.animation_time = 0.0);
                let mut editor = ui::CatalogueEditor::open(&root);
                editor.set_materials(materials.clone());
                editor.set_price_aging(Some(catalog::Date::new(2026, 11, 20).expect("a date")), Some(365));
                editor.set_preferred_source(Some("erp".to_owned()));
                editor.select(id);
                editor.set_kind_filter(catalog::KindCode::new(kind));
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, WINDOW.y));
                let mut jobs = Vec::new();
                for _ in 0..SETTLE_FRAMES {
                    jobs = paint_frame(&ctx, &render_state, screen, Vec::new(), |ui| {
                        ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                        editor.show(ui);
                    });
                    while let Some(query) = editor.take_query() {
                        let Some(catalogue) = editor.catalogue_shared() else { break };
                        let answer = catalogue.query(&query);
                        editor.set_answer(query, answer);
                    }
                }
                let pixels_per_point = ctx.pixels_per_point();
                let size = [
                    (screen.width() * pixels_per_point).round().max(1.0) as u32,
                    (screen.height() * pixels_per_point).round().max(1.0) as u32,
                ];
                let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the catalogue window paints");
                let path = directory.join(format!("catalogue-o49-{kind_name}-{width_name}-{theme_name}.png"));
                testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
                let picture = Picture { width: size[0], height: size[1], rgba };
                assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
                println!("the O49 catalogue shot is in {}", path.display());
            }
        }
    }
}

/// Draws the O50 Registries tab: human labels, pickers/chips, grouped technical rows, read-only
/// package and inline validation, at the wide and 720 px windows in both themes and languages.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/catalogue-o50-*.png"]
fn the_catalogue_o50_registries_is_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let root = testkit::scratch_dir("ui-shots/catalogue-o50");
    let package = root.join("packages").join("starter");
    std::fs::create_dir_all(package.join("items")).expect("the package folder");
    std::fs::write(root.join("directory.json"), r#"{"version":1,"packages":["starter"]}"#).expect("the list");
    std::fs::write(package.join("manifest.json"), r#"{"version":2,"id":1,"name":"Starter"}"#).expect("the manifest");
    std::fs::write(
        package.join("registry.json"),
        serde_json::json!({
            "version": 2,
            "kinds": [
                {
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "accepts": [1, 2, 3, 5], "required": [1],
                    "sets": ["sheet-material"], "traits": ["sheet", "nestable", "bought", "price-sheet"]
                },
                {
                    "code": 2, "slug": "fastener", "label": "Fastener",
                    "accepts": [1, 4, 5], "required": [1, 4],
                    "traits": ["piece", "bought", "price-piece"]
                }
            ],
            "sets": [
                {
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "entries": [
                        {"property": 1, "required": true, "default": {"type": "length", "value": 18000}},
                        {"property": 2, "required": false, "default": {"type": "text", "value": "white"}}
                    ]
                },
                {
                    "code": 2, "slug": "sheet", "label": "Sheet",
                    "entries": [
                        {"property": 6, "required": false, "default": {"type": "length", "value": 2800000}},
                        {"property": 7, "required": false, "default": {"type": "length", "value": 2070000}}
                    ]
                }
            ],
            "properties": [
                {"code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 400, "max_um": 1000000},
                {"code": 2, "slug": "color", "label": "Decor", "type": "text", "max_chars": 48},
                {"code": 3, "slug": "material", "label": "Made of", "type": "text", "max_chars": 48},
                {"code": 4, "slug": "layout-rule", "label": "Layout rule", "type": "rule", "family": "fastener"},
                {"code": 5, "slug": "price", "label": "Price", "type": "money"},
                {"code": 6, "slug": "sheet-length", "label": "Sheet length", "type": "length", "min_um": 400, "max_um": 6000000},
                {"code": 7, "slug": "sheet-width", "label": "Sheet width", "type": "length", "min_um": 400, "max_um": 6000000},
                {"code": 8, "slug": "point-angle", "label": "Point angle", "type": "number", "unit": "degree", "min": 30000, "max": 180000}
            ],
            "units": [
                {"code": 1, "slug": "mm", "label": "Millimetre", "quantity": "length", "scale": 1000, "decimals": 1},
                {"code": 2, "slug": "degree", "label": "Degree", "quantity": "angle", "scale": 1000, "decimals": 0}
            ],
            "folders": [
                {"code": 1, "slug": "materials", "label": "Materials"},
                {"code": 2, "slug": "tools", "label": "Tools"}
            ]
        })
        .to_string(),
    )
    .expect("the registry");
    let readonly_root = testkit::scratch_dir("ui-shots/catalogue-o50-readonly");
    let readonly_package = readonly_root.join("packages").join("starter");
    std::fs::create_dir_all(readonly_package.join("items")).expect("the package folder");
    std::fs::write(
        readonly_root.join("directory.json"),
        r#"{"version":1,"packages":["starter"],"read_only":["starter"]}"#,
    )
    .expect("the list");
    std::fs::write(readonly_package.join("manifest.json"), r#"{"version":2,"id":1,"name":"Starter"}"#)
        .expect("the manifest");
    std::fs::copy(package.join("registry.json"), readonly_package.join("registry.json"))
        .expect("the read-only registry");

    let frame =
        |ctx: &egui::Context, screen: egui::Rect, editor: &mut ui::CatalogueEditor, events: Vec<egui::Event>| {
            let mut output =
                ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                    editor.show(ui);
                });
            let rects = crate::test_support::drawn_text_rects(&output.shapes);
            let mut delta = std::mem::take(&mut output.textures_delta);
            {
                let mut renderer = render_state.renderer.write();
                for (id, images) in &delta.set {
                    for image in images {
                        renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                    }
                }
                for id in &delta.free {
                    renderer.free_texture(id);
                }
            }
            delta.clear();
            let _ = ctx.tessellate(output.shapes, output.pixels_per_point);
            while let Some(query) = editor.take_query() {
                let Some(catalogue) = editor.catalogue_shared() else { break };
                let answer = catalogue.query(&query);
                editor.set_answer(query, answer);
            }
            rects
        };
    let click = |ctx: &egui::Context, screen: egui::Rect, editor: &mut ui::CatalogueEditor, word: &str| {
        let drawn = frame(ctx, screen, editor, Vec::new());
        let at = drawn
            .iter()
            .find(|(_, text)| text == word)
            .map(|(rect, _)| rect.center())
            .unwrap_or_else(|| panic!("the catalogue shot frame drew no `{word}`"));
        let _ = frame(ctx, screen, editor, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            let _ = frame(
                ctx,
                screen,
                editor,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        let _ = frame(ctx, screen, editor, Vec::new());
    };
    let paint_catalogue = |ctx: &egui::Context, screen: egui::Rect, editor: &mut ui::CatalogueEditor, path: &Path| {
        let mut jobs = Vec::new();
        for _ in 0..SETTLE_FRAMES {
            jobs = paint_frame(ctx, &render_state, screen, Vec::new(), |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                editor.show(ui);
            });
            while let Some(query) = editor.take_query() {
                let Some(catalogue) = editor.catalogue_shared() else { break };
                let answer = catalogue.query(&query);
                editor.set_answer(query, answer);
            }
        }
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (screen.width() * pixels_per_point).round().max(1.0) as u32,
            (screen.height() * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the catalogue window paints");
        testkit::write_png(path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the O50 catalogue shot is in {}", path.display());
    };

    for (preference, theme_name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for (lang, code) in [(ui::Lang::En, "en"), (ui::Lang::Ru, "ru")] {
            for (width, width_name) in [(1400.0f32, "wide"), (720.0, "720")] {
                let ctx = egui::Context::default();
                ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
                ui::set_language(&ctx, lang);
                ctx.all_styles_mut(|style| style.animation_time = 0.0);
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, WINDOW.y));
                let mut editor = ui::CatalogueEditor::open(&root);
                click(&ctx, screen, &mut editor, if lang == ui::Lang::En { "Registries" } else { "Реестры" });
                let kind_word =
                    if lang == ui::Lang::En { "Sheet material" } else { "Листовой материал" };
                click(&ctx, screen, &mut editor, kind_word);
                paint_catalogue(
                    &ctx,
                    screen,
                    &mut editor,
                    &directory.join(format!("catalogue-o50-kind-{code}-{width_name}-{theme_name}.png")),
                );
            }
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, WINDOW.y));
        let ctx = egui::Context::default();
        ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
        ui::set_language(&ctx, ui::Lang::En);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);

        let mut technical = ui::CatalogueEditor::open(&root);
        let tall = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1200.0));
        click(&ctx, tall, &mut technical, "Registries");
        click(&ctx, tall, &mut technical, "Technical");
        paint_catalogue(
            &ctx,
            tall,
            &mut technical,
            &directory.join(format!("catalogue-o50-technical-{theme_name}.png")),
        );

        let mut error = ui::CatalogueEditor::open(&root);
        click(&ctx, screen, &mut error, "Registries");
        click(&ctx, screen, &mut error, "New property");
        click(&ctx, screen, &mut error, "Save row");
        paint_catalogue(&ctx, screen, &mut error, &directory.join(format!("catalogue-o50-error-{theme_name}.png")));

        let mut readonly = ui::CatalogueEditor::open(&readonly_root);
        click(&ctx, screen, &mut readonly, "Registries");
        click(&ctx, screen, &mut readonly, "Thickness");
        paint_catalogue(
            &ctx,
            screen,
            &mut readonly,
            &directory.join(format!("catalogue-o50-readonly-{theme_name}.png")),
        );
    }
}

/// Draws the O51 supplier quote and on-hand editor: preferred/stale rows, the add form, the remove
/// confirmation and a read-only package, at 1400 and 720 px in both themes and languages.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/catalogue-o51-*.png"]
fn the_catalogue_o51_prices_are_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    fn write_fixture(root: &Path, read_only: bool) {
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::create_dir_all(package.join("overlays")).expect("the overlays folder");
        let directory = if read_only {
            r#"{"version":1,"packages":["starter"],"read_only":["starter"]}"#
        } else {
            r#"{"version":1,"packages":["starter"]}"#
        };
        std::fs::write(root.join("directory.json"), directory).expect("the list");
        std::fs::write(package.join("manifest.json"), r#"{"version":2,"id":1,"name":"Starter"}"#)
            .expect("the manifest");
        std::fs::write(
            package.join("registry.json"),
            serde_json::json!({
                "version": 2,
                "kinds": [{
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "accepts": [1, 2], "required": [1], "traits": ["sheet", "price-sheet"]
                }],
                "properties": [
                    {"code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000},
                    {"code": 2, "slug": "price", "label": "Price", "type": "money"}
                ],
                "systems": [{"id": "erp", "label": "ERP"}, {"id": "dealer", "label": "Dealer"}]
            })
            .to_string(),
        )
        .expect("the registry");
        let price = catalog::Price::typed(
            catalog::Money::from_minor(123_450),
            catalog::Currency::new("RUB", 100).expect("a currency"),
        );
        std::fs::write(
            package.join("items").join("sheet-material-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "sheet-material", "name": "Oak board", "slug": "oak-board",
                "props": {
                    "thickness": {"type": "length", "value": 18000},
                    "price": serde_json::to_value(catalog::PropertyValue::Money(price)).expect("a price")
                }
            })
            .to_string(),
        )
        .expect("the record");
        let overlays = package.join("overlays");
        std::fs::write(
            overlays.join("prices-erp.json"),
            serde_json::json!({
                "version": 1, "kind": "price", "source": "erp", "currency": "RUB",
                "date": { "year": 2025, "month": 1, "day": 10 },
                "rows": [{ "id": "1-1", "price_minor": 320_000 }]
            })
            .to_string(),
        )
        .expect("the erp quote");
        std::fs::write(
            overlays.join("prices-dealer.json"),
            serde_json::json!({
                "version": 1, "kind": "price", "source": "dealer", "currency": "RUB",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "price_minor": 350_000 }]
            })
            .to_string(),
        )
        .expect("the dealer quote");
        std::fs::write(
            overlays.join("erp-stock.json"),
            serde_json::json!({
                "version": 1, "kind": "stock", "source": "erp",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "on_hand": 24 }]
            })
            .to_string(),
        )
        .expect("the stock count");
    }
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let root = testkit::scratch_dir("ui-shots/catalogue-o51");
    write_fixture(&root, false);
    let readonly_root = testkit::scratch_dir("ui-shots/catalogue-o51-readonly");
    write_fixture(&readonly_root, true);
    let today = catalog::Date::new(2026, 11, 20).expect("a date");
    for (preference, theme_name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for (lang, code) in [(ui::Lang::En, "en"), (ui::Lang::Ru, "ru")] {
            for (width, width_name) in [(1400.0f32, "wide"), (720.0, "720")] {
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, WINDOW.y));
                let paint = |ctx: &egui::Context, editor: &mut ui::CatalogueEditor, state: &str, suffix: &str| {
                    let mut jobs = Vec::new();
                    for _ in 0..SETTLE_FRAMES {
                        jobs = paint_frame(ctx, &render_state, screen, Vec::new(), |ui| {
                            ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                            editor.show(ui);
                        });
                        while let Some(query) = editor.take_query() {
                            let Some(catalogue) = editor.catalogue_shared() else { break };
                            let answer = catalogue.query(&query);
                            editor.set_answer(query, answer);
                        }
                    }
                    let pixels_per_point = ctx.pixels_per_point();
                    let size = [
                        (screen.width() * pixels_per_point).round().max(1.0) as u32,
                        (screen.height() * pixels_per_point).round().max(1.0) as u32,
                    ];
                    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the catalogue paints");
                    let path =
                        directory.join(format!("catalogue-o51-{state}-{code}-{width_name}-{theme_name}{suffix}.png"));
                    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
                    let picture = Picture { width: size[0], height: size[1], rgba };
                    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
                    println!("the O51 catalogue shot is in {}", path.display());
                };
                let click_editor = |ctx: &egui::Context, editor: &mut ui::CatalogueEditor, word: &str| {
                    let apply_textures = |output: &mut egui::FullOutput| {
                        let mut delta = std::mem::take(&mut output.textures_delta);
                        {
                            let mut renderer = render_state.renderer.write();
                            for (id, images) in &delta.set {
                                for image in images {
                                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                                }
                            }
                            for id in &delta.free {
                                renderer.free_texture(id);
                            }
                        }
                        delta.clear();
                    };
                    let mut drawn = Vec::new();
                    for _ in 0..SETTLE_FRAMES {
                        let mut output = ctx.run_ui(
                            egui::RawInput { screen_rect: Some(screen), events: Vec::new(), ..Default::default() },
                            |ui| {
                                ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                                editor.show(ui);
                            },
                        );
                        drawn = crate::test_support::drawn_text_rects(&output.shapes);
                        while let Some(query) = editor.take_query() {
                            let Some(catalogue) = editor.catalogue_shared() else { break };
                            let answer = catalogue.query(&query);
                            editor.set_answer(query, answer);
                        }
                        apply_textures(&mut output);
                        output.drop_without_applying_deltas();
                    }
                    let at = drawn
                        .iter()
                        .rfind(|(_, text)| text == word)
                        .map(|(rect, _)| rect.center())
                        .unwrap_or_else(|| panic!("the O51 frame drew no `{word}`"));
                    let mut moved = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            events: vec![egui::Event::PointerMoved(at)],
                            ..Default::default()
                        },
                        |ui| editor.show(ui),
                    );
                    apply_textures(&mut moved);
                    moved.drop_without_applying_deltas();
                    for pressed in [true, false] {
                        let mut output = ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(screen),
                                events: vec![egui::Event::PointerButton {
                                    pos: at,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                }],
                                ..Default::default()
                            },
                            |ui| editor.show(ui),
                        );
                        while let Some(query) = editor.take_query() {
                            let Some(catalogue) = editor.catalogue_shared() else { break };
                            let answer = catalogue.query(&query);
                            editor.set_answer(query, answer);
                        }
                        apply_textures(&mut output);
                        output.drop_without_applying_deltas();
                    }
                };
                let ctx = egui::Context::default();
                ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
                ui::set_language(&ctx, lang);
                ctx.all_styles_mut(|style| style.animation_time = 0.0);

                let mut list = ui::CatalogueEditor::open(&root);
                list.set_price_aging(Some(today), Some(365));
                list.set_preferred_source(Some("dealer".to_owned()));
                list.select(model::ItemId::new(1, 1).expect("an id"));
                paint(&ctx, &mut list, "list", "");

                let mut form = ui::CatalogueEditor::open(&root);
                form.set_price_aging(Some(today), Some(365));
                form.select(model::ItemId::new(1, 1).expect("an id"));
                click_editor(&ctx, &mut form, ui::Message::CatalogueAddQuote.text(lang));
                paint(&ctx, &mut form, "form", "");

                let mut confirm = ui::CatalogueEditor::open(&root);
                confirm.set_price_aging(Some(today), Some(365));
                confirm.select(model::ItemId::new(1, 1).expect("an id"));
                click_editor(&ctx, &mut confirm, "…");
                click_editor(&ctx, &mut confirm, ui::Message::CatalogueRemoveQuote.text(lang));
                paint(&ctx, &mut confirm, "confirm", "");

                let mut stale = ui::CatalogueEditor::open(&root);
                stale.set_price_aging(Some(today), Some(365));
                stale.select(model::ItemId::new(1, 1).expect("an id"));
                paint(&ctx, &mut stale, "stale", "");

                let mut readonly = ui::CatalogueEditor::open(&readonly_root);
                readonly.set_price_aging(Some(today), Some(365));
                readonly.select(model::ItemId::new(1, 1).expect("an id"));
                paint(&ctx, &mut readonly, "readonly", "");
            }
        }
    }
}

/// Draws the fastener section and its parameter card in both theme variants.
///
/// The picture answers what rectangles cannot: the main card is one short row per line and the
/// numbers sit in an opaque card over the scene; the light variant keeps the panel's dim captions
/// readable beside the combos and fields (U147).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/fastener-card-{dark,light}.png"]
fn the_fastener_card_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join("fastener-card-workspace.json");
        let mut session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let panel = model::Id::new(2).expect("the shelf");
        let fastener = model::ItemId::new(1, 302).expect("the dowel");
        let anchor =
            model::MachiningAnchor::edge(model::EdgeRef::Rect { edge: model::EdgeId::new(1).expect("edge 1") });
        let span = model::FastenSpan::Bounded {
            from: model::FastenEnd::Start,
            inset: testkit::millimetres(37),
            length: testkit::millimetres(200),
        };
        let request = engine::PanelMachiningAdd {
            panel,
            anchor,
            params: model::MachiningParams::Fasten(model::Fastening::new(fastener, span)),
        };
        session
            .dispatch(engine::panel_cmds::MACHINING_ADD_ID, &serde_json::to_value(request).expect("params"))
            .expect("seed the fastener line");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().editor.select_nodes(vec![panel]);
        let _ = settle(&mut app, &ctx, &render_state, screen);

        // Open the Fasteners family in the inspector strip and then the line's card, through the real frame.
        let find = |app: &mut App, ctx: &egui::Context, text: &str| {
            let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                app.frame(ui);
            });
            output.textures_delta.clear();
            crate::test_support::drawn_text_rects(&output.shapes)
                .into_iter()
                .find(|(_, drawn)| drawn == text)
                .map(|(rect, _)| rect.center())
                .unwrap_or_else(|| panic!("the frame drew no `{text}`"))
        };
        let header = app_control(
            &mut app,
            &ctx,
            &render_state,
            screen,
            egui::accesskit::Role::Button,
            text::Message::SectionFasteners.text(text::Lang::En),
        )
        .expect("the inspector strip publishes the Fasteners tab");
        let click = |app: &mut App, ctx: &egui::Context, render_state: &egui_wgpu::RenderState, at: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run_frame(app, ctx, render_state, screen, vec![egui::Event::PointerMoved(at)]);
            let _ = run_frame(app, ctx, render_state, screen, vec![button(true)]);
            let _ = run_frame(app, ctx, render_state, screen, vec![button(false)]);
        };
        click(&mut app, &ctx, &render_state, header);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let name = find(&mut app, &ctx, "Dowel 8 x 30");
        click(&mut app, &ctx, &render_state, name);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        assert!(app.tabs.active().operation_card_is_open(), "the fastener card is up");
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the card paints");
        let name = match variant {
            ThemeChoice::Light => "fastener-card-light.png",
            ThemeChoice::Dark | ThemeChoice::System => "fastener-card-dark.png",
        };
        let path = directory.join(name);
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the fastener card is in {}", path.display());
    }
}

/// Draws the Model ribbon with the new Profile cell in its Create group (X169).
///
/// The picture answers what the cell list tests cannot: whether the new `bodies/profile` glyph sits
/// beside Extrude at the ribbon's 26 pt size, and whether the Create row still fits the band without
/// pushing a sibling cell out of place.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/ribbon-profile.png"]
fn the_model_ribbon_shows_the_profile_cell() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("ribbon-profile-workspace.json");
    let session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the application builds");
    if let Some(tab) = ui::toolbars::spec::tab("model") {
        app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the ribbon paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("ribbon-profile.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the Model ribbon is in {}", path.display());
}

/// Draws a cone's base round and its pull card into one picture.
///
/// The cone cell draws the base circle and hands the pointer to the pull, whose card carries the
/// height `H` beside the top radius `R` (ADR 0141). The picture answers two questions a rectangle
/// cannot: whether the cone cell's glyph reads beside the box, cylinder and sphere in the *Model*
/// row, and whether two lettered fields fit one plate at the hand.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/cone-pull-{dark,light}.png"]
fn the_cone_pull_is_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("cone-workspace-{name}.json"));
        let session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        // The picture must show the Model tab the cone cell lives on, not the tab a fresh workspace opens.
        if let Some(tab) = ui::toolbars::spec::tab("model") {
            app.tabs.active_mut().editor.set_ribbon_tab(tab);
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);

        // A base circle drawn by its centre and a rim point, which the cell commits as a sharp cone at
        // the ribbon's height and hands to the pull.
        let mm = testkit::millimetres;
        let object = {
            let document = app.tabs.active_mut();
            document.editor.start_primitive_drawing(ui::DrawTool::Cone).expect("the cone cell draws a base round");
            for point in [[0, 0], [250, 0]] {
                document.editor.drawing_point([mm(point[0]), mm(point[1])]).expect("a point of the base circle");
            }
            document.commit_drawing(text::Lang::En).expect("the cone's base commits");
            document.editor.selected_node().expect("the new cone is selected")
        };
        let pointer = screen.center();
        for _ in 0..2 {
            let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(pointer)]);
        }
        {
            let document = app.tabs.active_mut();
            document.preview_extrude(object, mm(400), Some(units::Length::ZERO)).expect("the height step previews");
            assert!(document.extrude_gizmo.advance_cone_step(), "the shot shows the second step");
            document.preview_extrude(object, mm(400), Some(mm(90))).expect("the pulled cone previews");
            assert!(document.tool_card_is_up(), "the pull draws its card");
        }
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(pointer)]);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("cone-pull-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the cone's pull is in {}", path.display());
    }
}

/// Draws a selected product frame with its fourteen grips into one picture.
///
/// A frame owns the same box editor as a solid (ADR 0101), with two differences the pixels have to
/// show: all eight corners are drawn, because the reserved box is tall, and the two top corners sit
/// on the reserved height rather than on the floor. The frame is created through `product.create`,
/// so the shot proves the grips read the envelope and not a primitive.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/frame-grips.png"]
fn the_frame_grips_are_painted_offscreen() {
    let render_state = match render_state() {
        Ok(state) => state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("frame-grips-workspace.json");
    // An empty document, so the picture is the reserved box and nothing else.
    let session = crate::scene_build::empty_session().expect("an empty session");
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the application builds");
    // The fill cells live on the Furniture tab, and the picture must show the armed cell, not the
    // tab a fresh workspace happens to open.
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);
    {
        let document = app.tabs.active_mut();
        let root = document.session.project().root().id();
        let params = serde_json::to_value(engine::ProductCreate {
            parent: root,
            name: "Cabinet".to_owned(),
            class: Some(model::ClassCode::GENERAL_PRODUCT),
            envelope: model::Envelope::new(
                testkit::millimetres(900),
                testkit::millimetres(560),
                testkit::millimetres(1200),
            )
            .expect("a frame"),
            placement: model::Placement::IDENTITY,
        })
        .expect("params");
        let frame = document
            .session
            .dispatch(engine::product_cmds::PRODUCT_CREATE_ID, &params)
            .expect("the frame is created")
            .created_id()
            .expect("an id");
        // The frame stays open, so its envelope is drawn in the active ink: a closed frame with no
        // parts draws a dimmer box, and a shot of dim lines is no eye check (ADR 0100).
        document.session.open_product(frame);
        document.editor.select_node(Some(frame));
    }
    // The bounds follow a rebuilt scene, so the fit waits for one frame before it fits the box.
    let _ = settle(&mut app, &ctx, &render_state, screen);
    {
        // Frame the box the grips belong to: a two-metre frame would otherwise stand with its top
        // corners past the camera that was fitted to the empty scene.
        let document = app.tabs.active_mut();
        document.frame_all();
    }
    let mut jobs = Vec::new();
    for _ in 0..SETTLE_FRAMES {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            app.frame(ui);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    }
    {
        // The grips the picture shows are the frame's, not a solid's: eight corners and six faces.
        let document = app.tabs.active_mut();
        let selected = document.editor.selected_nodes();
        let [frame] = selected else { panic!("the frame is selected") };
        let body = crate::box_gizmo::BoxBody::read(document.session.project(), *frame)
            .expect("a selected frame is a box the grips can read");
        assert_eq!(body.grips().len(), 14, "a frame shows eight corners and six faces");
    }
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("frame-grips.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the frame grips are in {}", path.display());
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/drillings.png"]
fn the_drillings_are_painted_offscreen() {
    let render_state = match render_state() {
        Ok(state) => state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("drillings-workspace.json");
    // A board with a post standing on it and one confirmat's line through both, built in code: an
    // example a person opens lives in their own folder, and the tree keeps no scene of it.
    let mut app = App::test_app(
        &ctx,
        Some(render_state.clone()),
        workspace,
        Settings::default(),
        crate::scene_build::confirmat_session(),
    )
    .expect("the application builds");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);
    {
        let document = app.tabs.active_mut();
        let first = document.session.project().drillings().first().copied();
        document.editor.select_node(first.map(|at| at.id()));
        // The picture is the bore, not the board: a fitted 700 mm plate draws an 18 mm cylinder three
        // pixels tall, and a shot nobody can read is no eye check.
        let bore = first.map(|at| at.origin() + at.axis() * 40.0);
        let box_ = geom::Aabb::of_points([first.map(|at| at.origin()).unwrap_or_default(), bore.unwrap_or_default()])
            .and_then(|thin| {
                geom::Aabb::of_points([
                    thin.min() - geom::DVec3::new(40.0, 40.0, 40.0),
                    thin.max() + geom::DVec3::new(40.0, 40.0, 40.0),
                ])
            });
        match box_ {
            Some(extent) => document.frame_bounds(crate::scene_build::Bounds::of_aabb(extent)),
            None => document.frame_all(),
        }
    }
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    assert_eq!(app.tabs.active().drilling_shapes.len(), 1, "the frame builds one shape per segment");
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let shot = directory.join("drillings.png");
    testkit::write_png(&shot, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", shot.display());
    println!("the drillings are in {}", shot.display());
}

/// Draws one selected sample panel with its transform gizmo and returns the picture.
///
/// The two sizes are drawn through the real shell, so the shot answers what the setting does to the
/// handles and to the rings, not only what `GizmoSettings` holds (U86).
fn gizmo_picture(
    render_state: &egui_wgpu::RenderState,
    mode: crate::TransformMode,
    handle_points: u32,
    ring_percent: u32,
    path: &Path,
) -> Result<Picture, String> {
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("gizmo-workspace.json");
    let session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
    let mut settings = Settings::default();
    settings.gizmo.handle_points = handle_points;
    settings.gizmo.ring_percent = ring_percent;
    let mut app =
        App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the application builds");
    app.shell.mode = mode;
    // The sample shelf is the one node the picture selects; its pivot is where the gizmo stands.
    let node = model::Id::new(2).ok_or_else(|| "the sample shelf has no id".to_owned())?;
    app.tabs.active_mut().editor.select_node(Some(node));

    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let jobs = settle(&mut app, &ctx, render_state, screen);
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(render_state, &jobs, size, pixels_per_point)?;
    app.tabs.active_mut().release_target();
    testkit::write_png(path, size[0], size[1], &rgba).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Picture { width: size[0], height: size[1], rgba })
}

/// Draws one selected sample panel in the free move, optionally hovering the XY plane square, in
/// one theme variant. Used by the U263 both-theme shots of the centre and plane handles.
fn gizmo_move_handles_picture(
    render_state: &egui_wgpu::RenderState,
    variant: ThemeChoice,
    hover: bool,
    path: &Path,
) -> Result<Picture, String> {
    let theme_name = match variant {
        ThemeChoice::Light => "light",
        ThemeChoice::Dark | ThemeChoice::System => "dark",
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots")
        .join(format!("gizmo-move-handles-{theme_name}-{}.json", if hover { "hover" } else { "rest" }));
    let session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
    let mut settings = Settings::default();
    settings.appearance.theme = variant;
    let handle_length = settings.gizmo.handle_length();
    let mut app =
        App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the application builds");
    app.shell.mode = crate::TransformMode::Move;
    let node = model::Id::new(2).ok_or_else(|| "the sample shelf has no id".to_owned())?;
    app.tabs.active_mut().editor.select_node(Some(node));
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, render_state, screen);
    if hover {
        let document = app.tabs.active();
        let rect = document.scene_rect().ok_or_else(|| "the frame has no scene rectangle".to_owned())?;
        let camera = document.camera();
        let pivot = document
            .session
            .project()
            .pivot_world(node)
            .ok_or_else(|| "the selected sample shelf has no pivot".to_owned())?;
        let spec = crate::gizmo_math::HandleSpec {
            axes: crate::gizmo_math::ALL_AXES,
            length: handle_length,
            frame: crate::gizmo_math::AxisFrame::WORLD,
        };
        let at = crate::gizmo_math::move_handle_shapes(camera, rect, pivot, spec)
            .into_iter()
            .find(|shape| shape.handle == crate::gizmo_math::MoveHandle::Plane(crate::gizmo_math::Axis::Z))
            .map(|shape| shape.point)
            .ok_or_else(|| "the XY plane square is not drawn".to_owned())?;
        let _ = run_frame(&mut app, &ctx, render_state, screen, vec![egui::Event::PointerMoved(at)]);
    }
    let jobs = settle(&mut app, &ctx, render_state, screen);
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(render_state, &jobs, size, pixels_per_point)?;
    app.tabs.active_mut().release_target();
    testkit::write_png(path, size[0], size[1], &rgba).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Picture { width: size[0], height: size[1], rgba })
}

/// Draws the smallest and the largest transform gizmo into four pictures.
///
/// The handles are shot in Move mode and the rings in Rotate mode, at both ends of each range, so a
/// session can compare the gizmo the default draws with the one the sliders can reach (U86).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/gizmo-*.png"]
fn the_gizmo_sizes_are_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let small = gizmo_picture(
        &render_state,
        crate::TransformMode::Move,
        MIN_HANDLE_POINTS,
        MIN_RING_PERCENT,
        &directory.join("gizmo-handles-small.png"),
    )
    .expect("the small handles render");
    let large = gizmo_picture(
        &render_state,
        crate::TransformMode::Move,
        MAX_HANDLE_POINTS,
        MIN_RING_PERCENT,
        &directory.join("gizmo-handles-large.png"),
    )
    .expect("the large handles render");
    assert!(!small.is_flat() && !large.is_flat(), "both pictures draw more than one colour");
    assert!(
        large.differing_pixels(&small) > 500,
        "the handle length reaches the pixels: {} differ",
        large.differing_pixels(&small)
    );

    let small_ring = gizmo_picture(
        &render_state,
        crate::TransformMode::Rotate,
        ui::settings::DEFAULT_HANDLE_POINTS,
        MIN_RING_PERCENT,
        &directory.join("gizmo-rings-small.png"),
    )
    .expect("the small rings render");
    let large_ring = gizmo_picture(
        &render_state,
        crate::TransformMode::Rotate,
        ui::settings::DEFAULT_HANDLE_POINTS,
        MAX_RING_PERCENT,
        &directory.join("gizmo-rings-large.png"),
    )
    .expect("the large rings render");
    assert!(
        large_ring.differing_pixels(&small_ring) > 500,
        "the ring radius reaches the pixels: {} differ",
        large_ring.differing_pixels(&small_ring)
    );
    println!("the small and the large gizmo are in {}", directory.display());
}

/// Draws the U263 free-move centre and plane-square handles in both themes, at rest and with the
/// XY plane square hovered, into four pictures.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/gizmo-move-handles-{dark,light}{,-hover}.png"]
fn the_free_move_centre_and_plane_handles_are_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for (variant, name) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        let rest = gizmo_move_handles_picture(
            &render_state,
            variant,
            false,
            &directory.join(format!("gizmo-move-handles-{name}.png")),
        )
        .expect("the resting handles render");
        let hover = gizmo_move_handles_picture(
            &render_state,
            variant,
            true,
            &directory.join(format!("gizmo-move-handles-{name}-hover.png")),
        )
        .expect("the hovered handles render");
        assert!(!rest.is_flat() && !hover.is_flat(), "{name}: the handles draw more than one colour");
        assert!(
            hover.differing_pixels(&rest) > 100,
            "{name}: the hover reaches the pixels: {} differ",
            hover.differing_pixels(&rest)
        );
    }
    println!("the free-move handles are in {}", directory.display());
}

/// A root and one empty product of `600 x 560 x 720` millimetres, the void a fill needs.
///
/// The sample project carries a shelf and a drawer at the origin, which stand inside a product
/// created there; the fill rightly refuses a void holding them, so the shot uses a product of its
/// own instead of the shared sample.
fn empty_product() -> (model::Project, model::Id) {
    use model::{ClassCode, Container, Envelope, Id, Placement, Project};

    let root = Container::new(Id::new(1).expect("an id"), "Root", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("an empty project");
    let envelope = Envelope::new(testkit::millimetres(600), testkit::millimetres(560), testkit::millimetres(720))
        .expect("a valid box");
    let product = project
        .add_product(project.root().id(), "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
        .expect("a product");
    (project, product)
}

/// Draws the empty-space tool into two pictures, so its ghost and its menu can be looked at.
///
/// The matrix above varies the window's look; this shot varies the tool. It arms the shelf fill
/// inside an open product, moves the pointer onto the piece and renders the real frame offscreen, so
/// the ghost's wireframe, its three sizes and the two gap arrows with their fields are checked as
/// pixels and not only as shapes. A right click then opens the operation's own menu — the class, the
/// build and the spread, each with its tick in a column left of the label (U128) — and the second
/// picture is that frame.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/fill-ghost.png and fill-menu.png"]
fn the_empty_space_ghost_is_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("fill-workspace.json");
    let (project, product) = empty_product();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the application builds");
    // The fill cells live on the Furniture tab, and the picture must show the armed cell, not the
    // tab a fresh workspace happens to open.
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);

    let pointer = {
        let document = app.tabs.active_mut();
        document
            .editor
            .arm_fill(&document.session, model::ClassCode::HORIZONTAL_PANEL, model::FillMode::Shape, text::Lang::En)
            .expect("the shelf fill arms inside the open product");
        let project = document.session.project();
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let placement = project.world_placement(product).expect("a frame");
        let centre = placement.transform_point(size * 0.5);
        let rect = document.scene_rect().expect("the settled frame gives the scene a rectangle");
        crate::gizmo_math::screen_point(document.camera(), rect, centre).expect("the piece is on screen")
    };

    let mut jobs = Vec::new();
    for frame in 0..SETTLE_FRAMES {
        let events = if frame == 0 { vec![egui::Event::PointerMoved(pointer)] } else { Vec::new() };
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            app.frame(ui);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    }
    assert!(app.tabs.active().fill_gizmo.ghost().is_some(), "the pointer measured a ghost to draw");
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("fill-ghost.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the fill ghost is in {}", path.display());

    // The operation's own menu opens on a right click, so the second picture is the same frame with
    // the choices in front of it.
    let button = |pressed| egui::Event::PointerButton {
        pos: pointer,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    for frame in 0..SETTLE_FRAMES {
        let events = if frame == 0 { vec![button(true), button(false)] } else { Vec::new() };
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            app.frame(ui);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    }
    assert!(app.tabs.active().menu_rect().is_some(), "the right click opened the operation's menu");
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let menu = directory.join("fill-menu.png");
    testkit::write_png(&menu, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", menu.display());
    println!("the fill's menu is in {}", menu.display());
}

/// Draws the live row of an evenly fill, so its spread and its plates can be looked at.
///
/// «Равномерно» needs no anchoring click (U128): the pointer names a void and the boards are already
/// spread through it. The shot presses the count's plate, types four and settles, so the picture is
/// the row a maker would see while deciding — the arrows, the two numbers and the count beside the
/// hand.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/fill-row.png"]
fn the_live_row_is_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("fill-row-workspace.json");
    let (project, product) = empty_product();
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the application builds");
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);

    let pointer = {
        let document = app.tabs.active_mut();
        document.editor.set_panel_build(ui::PanelBuild {
            class: model::ClassCode::HORIZONTAL_PANEL,
            spread: ui::FillSpread::Even,
            ..ui::PanelBuild::default()
        });
        document
            .editor
            .arm_fill(&document.session, model::ClassCode::HORIZONTAL_PANEL, model::FillMode::Fit, text::Lang::En)
            .expect("the shelf fill arms inside the open product");
        let project = document.session.project();
        let envelope = project.container(product).and_then(|product| product.envelope()).expect("an envelope");
        let size = geom::DVec3::new(
            envelope.x().millimetres_f64(),
            envelope.y().millimetres_f64(),
            envelope.z().millimetres_f64(),
        );
        let placement = project.world_placement(product).expect("a frame");
        let centre = placement.transform_point(size * 0.5);
        let rect = document.scene_rect().expect("the settled frame gives the scene a rectangle");
        crate::gizmo_math::screen_point(document.camera(), rect, centre).expect("the piece is on screen")
    };

    let mut jobs = Vec::new();
    let run = |app: &mut App, events: Vec<egui::Event>, jobs: &mut Vec<egui::ClippedPrimitive>| {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            app.frame(ui);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        *jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    };
    for frame in 0..SETTLE_FRAMES {
        let events = if frame == 0 { vec![egui::Event::PointerMoved(pointer)] } else { Vec::new() };
        run(&mut app, events, &mut jobs);
    }
    // The count is typed in the inspector's row; the shot writes it through the same path, so the
    // picture is the row a maker reads while deciding — four boards with the same air at both ends.
    app.tabs.active_mut().apply_tool_outcome(
        &ctx,
        ui::ToolOutcome {
            edits: vec![ui::ToolEdit { param: ui::ToolParam::Count, value: 4.0, scope: None }],
            ..ui::ToolOutcome::default()
        },
    );
    for _ in 0..SETTLE_FRAMES {
        run(&mut app, Vec::new(), &mut jobs);
    }
    assert!(app.tabs.active().fill_gizmo.row().is_some(), "the pointer spread a live row");

    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("fill-row.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the live row is in {}", path.display());
}

/// A scene whose tree is taller than a panel and whose inspector card is the longest one.
///
/// Forty components make the tree scroll to a last row (the demo scene holds six), and the last
/// component holds a panel, so the inspector draws its placement, pivot, panel and property cards —
/// the body whose last row the horizontal bar used to cross (X39).
fn deep_session() -> Result<(engine::Session, model::Id), String> {
    use model::{Container, Id, PanelNominalSize, Placement, Project};

    let root_id = Id::new(1).ok_or("id 1 is the root")?;
    let root = Container::new(root_id, "Scene", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).map_err(|error| error.to_string())?;
    let mut last = root_id;
    for index in 0..40 {
        last = project
            .add_component(root_id, format!("Cabinet {index:02}"), Placement::IDENTITY)
            .map_err(|error| error.to_string())?;
    }
    let millimetres = |value: i64| units::Length::from_millimetres(value).ok_or("a length");
    let size = PanelNominalSize::new(millimetres(600)?, millimetres(400)?).map_err(|error| error.to_string())?;
    let panel = project
        .add_panel(last, "Shelf", size, None, millimetres(18)?, Placement::IDENTITY)
        .map_err(|error| error.to_string())?;
    project.validate().map_err(|error| error.to_string())?;
    let session = engine::Session::with_directory(project, crate::scene_build::default_catalog()?);
    Ok((session, panel))
}

/// Draws both side panels scrolled to their last row in both themes, the way X39 hid a row.
///
/// The regression was pixels, not rectangles: the floating bar was drawn over the last row of the
/// inspector and the tree scrolled by its own route. The shot turns the wheel over each panel until
/// its body reaches the end, so the picture shows the row the bar would cover in either theme.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/side-panels-{dark,light}.png"]
fn the_panels_last_row_is_painted_clear_of_the_bar() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for variant in VARIANTS {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join("side-panels-workspace.json");
        let (session, panel) = deep_session().expect("the deep scene builds");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        app.tabs.active_mut().editor.select_node(Some(panel));
        let mut jobs = settle(&mut app, &ctx, &render_state, screen);

        // Every frame turns the wheel over one panel, alternating, so both bodies reach their end
        // before the picture is taken.
        let mut chrome = None;
        for step in 0..24 {
            let target = chrome.as_ref().and_then(
                |chrome: &crate::side_panels::Chrome| {
                    if step % 2 == 0 { chrome.panels.left } else { chrome.panels.right }
                },
            );
            let events = target.map(|rect| {
                vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -600.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Wheel,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            });
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(screen), events: events.unwrap_or_default(), ..Default::default() },
                |ui| {
                    chrome = Some(app.frame(ui));
                },
            );
            let mut delta = std::mem::take(&mut output.textures_delta);
            {
                let mut renderer = render_state.renderer.write();
                for (id, images) in &delta.set {
                    for image in images {
                        renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                    }
                }
                for id in &delta.free {
                    renderer.free_texture(id);
                }
            }
            delta.clear();
            jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        }
        assert!(chrome.is_some(), "the frame drew both panels");

        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let theme = match variant {
            ThemeChoice::Dark => "dark",
            ThemeChoice::Light => "light",
            ThemeChoice::System => "system",
        };
        let path = directory.join(format!("side-panels-{theme}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the scrolled panels are in {}", path.display());
    }
}

/// Draws the work cursor and its crosshair into one picture per theme variant.
///
/// The square is the shell's own pointer (U88): whether its outline carries on a shaded board and
/// whether the crosshair is a guide rather than a form edge cannot be read from a rectangle, so this
/// is the eye check the task names. The files are `work-cursor-dark.png` and `work-cursor-light.png`.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/work-cursor-*.png"]
fn the_work_cursor_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for (name, variant) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("cursor-{name}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.pointer.cursor_size = DEFAULT_CURSOR_POINTS;
        settings.pointer.crosshair = true;
        let session = crate::scene_build::demo_session().expect("the sample session builds");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        app.tabs.active_mut().zoom_active_view(1.0 / MODEL_ZOOM);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        // The pointer is inside the scene rectangle: the square no longer paints over a panel, a
        // toolbar or the corner widget, so the eye check has to look at the work area (X41).
        let pointer = app.tabs.active().scene_rect().expect("the settled frame gives the scene a rectangle").center();
        // The square is chrome over the scene, so the picture is taken once the pointer has been
        // reported and the frame that reads it has drawn.
        let mut jobs = Vec::new();
        for _ in 0..2 {
            let events = vec![egui::Event::PointerMoved(pointer)];
            let mut output =
                ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    app.frame(ui);
                });
            let mut delta = std::mem::take(&mut output.textures_delta);
            {
                let mut renderer = render_state.renderer.write();
                for (id, images) in &delta.set {
                    for image in images {
                        renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                    }
                }
                for id in &delta.free {
                    renderer.free_texture(id);
                }
            }
            delta.clear();
            jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        }
        let drawn = app.shell.work_cursor.expect("the pointer over the scene draws the cursor");
        assert_eq!(drawn.square.center(), pointer, "the {name} frame draws the square on the pointer");
        assert!(drawn.crosshair.is_some(), "the {name} frame draws the crosshair the setting turned on");
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("work-cursor-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the {name} work cursor is in {}", path.display());
    }
}

/// Draws the inspector card of a panel, an object and a product frame in both theme variants.
///
/// The three cards are the inspector's only reading surface, and U93 rebuilt the object card as one
/// reading order (ADR 0116). Whether the head fits the panel's 300 pt column, whether the fields read
/// as one group and whether the action row carries in the light theme cannot be decided from
/// rectangles, so these six pictures are the eye check the task names: `card-<kind>-<variant>.png`.
/// The scene is left out: the question is the card's own order, not how it sits over the model,
/// which the full-window matrix already answers.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/card-*.png"]
fn the_three_cards_are_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, CARD_CANVAS);
    for (preference, name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for (index, card) in ["panel", "object", "frame"].into_iter().enumerate() {
            let (session, selections) = card_session().expect("the card document builds");
            let mut session = session;
            let mut editor = ui::Editor::new();
            editor.select_node(Some(selections[index]));
            let ctx = egui::Context::default();
            ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
            ui::set_language(&ctx, ui::Lang::En);
            let path = directory.join(format!("card-{card}-{name}.png"));
            let picture = paint_card(&render_state, &ctx, canvas, &mut editor, &mut session, &path);
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the {card} card is in {}", path.display());
        }
    }
}

/// Draws the profile member's inspector card in both theme variants (N42).
///
/// The Profile section adds three groups to the object card's reading order: the guide with its
/// segmented Straight/Bent choice and signed numbers, the section's mirrors, turn and offsets, and
/// the two end treatments with their cut choices. These two pictures are the native-size eye check
/// that the labels, units and segmented choices sit in the column without widening it.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/card-profile-{dark,light}.png"]
fn the_profile_card_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, CARD_CANVAS);
    for (preference, theme_name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for (lang, lang_name) in [(ui::Lang::En, "en"), (ui::Lang::Ru, "ru")] {
            let mut project = testkit::sample_project();
            let root = project.root().id();
            let member = model::ProfileMember::new(
                model::Path::rectangle(
                    [units::Length::ZERO, units::Length::ZERO],
                    [testkit::millimetres(40), testkit::millimetres(20)],
                )
                .expect("a section"),
                None,
                model::ProfileGuide::bent(
                    testkit::millimetres(300),
                    testkit::millimetres(120),
                    testkit::millimetres(-40),
                )
                .expect("a bent guide"),
                model::SectionPlacement {
                    mirror_x: true,
                    turn: units::Degrees::from_millidegrees(45_000),
                    ..model::SectionPlacement::IDENTITY
                },
                model::ProfileEnds {
                    start: model::EndTreatment {
                        trim: testkit::millimetres(10),
                        cut: model::EndCut::Width { angle: units::Degrees::from_millidegrees(30_000) },
                    },
                    end: model::EndTreatment::default(),
                },
            )
            .expect("a profile member");
            let object = project
                .add_object(root, "Plinth", model::Placement::IDENTITY, model::Geometry::Profile(member))
                .expect("the profile object");
            project
                .set_property(
                    object,
                    model::SYSTEM_CLASS,
                    model::PropertyValue::class("20.02".parse().expect("the plinth class")),
                )
                .expect("the plinth class");
            let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
            let mut editor = ui::Editor::new();
            editor.select_node(Some(object));
            let ctx = egui::Context::default();
            ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
            ui::set_language(&ctx, lang);
            let path = directory.join(format!("card-profile-{lang_name}-{theme_name}.png"));
            // The narrowest inspector column is the worst case for a segmented row.
            let column = if lang == ui::Lang::Ru { ui::settings::MIN_PANEL_WIDTH as f32 } else { CARD_COLUMN };
            let picture = paint_card_at(&render_state, &ctx, canvas, &mut editor, &mut session, &path, column);
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the profile card is in {}", path.display());
        }
    }
}

/// Draws the bent-panel ribbon cell, the full panel card with its bend section and a wall and an
/// arc bent panel in both themes (U220, ADR 0390).
///
/// The picture answers what rectangles cannot: the `scene/bent` glyph sits beside its sibling
/// panel cells at the ribbon's 26 pt size, the card shows the panel's own family sections beside
/// the bend fields in one label column, and the viewport draws real curved slabs.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/bent-panel-{dark,light}.png"]
fn the_bent_panel_cell_card_and_geometry_are_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let workspace =
            testkit::ui_shots_dir().expect("the shots directory").join(format!("bent-workspace-{name}.json"));
        let mut project = testkit::sample_project();
        let root = project.root().id();
        let product = project
            .add_product(
                root,
                "Bent cabinet",
                "10.01".parse().expect("a product class"),
                model::Envelope::new(testkit::millimetres(1400), testkit::millimetres(500), testkit::millimetres(900))
                    .expect("an envelope"),
                model::Placement::IDENTITY,
            )
            .expect("a product");
        let wall = project
            .add_panel_with_bend(
                product,
                "Bent wall",
                model::BentForm::Wall {
                    leg_a: testkit::millimetres(300),
                    leg_b: testkit::millimetres(300),
                    angle: units::Degrees::from_millidegrees(90_000),
                    radius: testkit::millimetres(150),
                    width: testkit::millimetres(500),
                    symmetric: true,
                    axis: model::BendAxis::Y,
                    concave: false,
                },
                Some(testkit::sample_material_id()),
                testkit::millimetres(18),
                model::Placement::IDENTITY,
            )
            .expect("a bent wall");
        project
            .add_panel_with_bend(
                product,
                "Bent arc",
                model::BentForm::Arc {
                    chord: testkit::millimetres(600),
                    sagitta: testkit::millimetres(100),
                    width: testkit::millimetres(400),
                    shift: units::Length::ZERO,
                    axis: model::BendAxis::Y,
                    concave: false,
                },
                Some(testkit::sample_material_id()),
                testkit::millimetres(18),
                model::Placement::new(geom::DVec3::new(0.0, 650.0, 0.0), geom::DQuat::IDENTITY).expect("a placement"),
            )
            .expect("a bent arc");
        let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
        assert!(session.open_product(product), "the product opens for the creation cell");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.inspector = PanelState { visible: true, expanded: true };
        settings.panels.scene = PanelState { visible: true, expanded: true };
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        if let Some(tab) = ui::toolbars::spec::tab("furniture") {
            app.tabs.active_mut().editor.set_ribbon_tab(tab);
        }
        app.tabs.active_mut().editor.select_node(Some(wall));
        app.tabs.active_mut().frame_all();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the bent panel paints");
        let path = directory.join(format!("bent-panel-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the bent panel is in {}", path.display());
    }
}

/// Draws the card column the context's editor holds for `SETTLE_FRAMES`, writes it to `path` and
/// answers the pixels.
fn paint_card(
    render_state: &egui_wgpu::RenderState,
    ctx: &egui::Context,
    canvas: egui::Rect,
    editor: &mut ui::Editor,
    session: &mut engine::Session,
    path: &Path,
) -> Picture {
    paint_card_at(render_state, ctx, canvas, editor, session, path, CARD_COLUMN)
}

/// Draws the card column at `column` points wide, so a card can be checked at the narrowest panel.
fn paint_card_at(
    render_state: &egui_wgpu::RenderState,
    ctx: &egui::Context,
    canvas: egui::Rect,
    editor: &mut ui::Editor,
    session: &mut engine::Session,
    path: &Path,
    column: f32,
) -> Picture {
    let mut jobs = Vec::new();
    for _ in 0..SETTLE_FRAMES {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(canvas), ..Default::default() }, |ui| {
            draw_card_column_at(ui, canvas, editor, session, column);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    }
    let pixels_per_point = ctx.pixels_per_point();
    let size = [
        (canvas.width() * pixels_per_point).round().max(1.0) as u32,
        (canvas.height() * pixels_per_point).round().max(1.0) as u32,
    ];
    let rgba = paint(render_state, &jobs, size, pixels_per_point).expect("the card paints");
    testkit::write_png(path, size[0], size[1], &rgba).expect("the picture is written");
    Picture { width: size[0], height: size[1], rgba }
}

/// Draws the panel card on both sides of the material section, in both themes.
/// The record name the owner's report measured against the card's column (X153).
const LONG_MATERIAL_NAME: &str = "White melamine chipboard 18 mm";

///
/// D8's switch must be told apart in one look: the «Материал» side reads a catalogue record, the
/// «Толщина» side edits the board's own name and number and leaves the record row empty. That is a
/// question about ink and layout, not about rectangles, so the four pictures are
/// `card-panel-material-<variant>.png` and `card-panel-thickness-<variant>.png`.
///
/// The board is named as long as a workshop stocks one, because the fixture's «Chipboard» is exactly
/// what hid the card growing 90 pt wide under a real name (X153).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/card-panel-{material,thickness}-*.png"]
fn the_panel_cards_two_material_positions_are_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, CARD_CANVAS);
    for (preference, variant) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for side in ["thickness", "material"] {
            let (mut session, panel) = long_named_card_session().expect("the card document builds");
            if side == "material" {
                let request = engine::PanelMaterialSet { panel, material: testkit::sample_material_id() };
                session
                    .dispatch("panel.material.set", &serde_json::to_value(request).expect("parameters"))
                    .expect("the record lands");
            }
            let mut editor = ui::Editor::new();
            editor.select_node(Some(panel));
            editor.set_panel_category(ui::PanelCategory::Material);
            let ctx = egui::Context::default();
            ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
            ui::set_language(&ctx, ui::Lang::En);
            let path = directory.join(format!("card-panel-{side}-{variant}.png"));
            let picture = paint_card(&render_state, &ctx, canvas, &mut editor, &mut session, &path);
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the panel card on «{side}» is in {}", path.display());
        }
    }
}

/// Draws the audited flat panel card families in both themes (U223): Dimensions without any
/// make-bent control, Shape with its secondary sections folded, Material with Picture placement
/// folded and Machining with the Cut-by-contour tool at the bottom folded.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/panel-audit-{dimensions,shape,material,machining}-{dark,light}.png"]
fn the_panel_card_audit_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, CARD_CANVAS);
    for (preference, variant) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for (category, name) in [
            (ui::PanelCategory::Dimensions, "dimensions"),
            (ui::PanelCategory::Shape, "shape"),
            (ui::PanelCategory::Material, "material"),
            (ui::PanelCategory::Machining, "machining"),
        ] {
            let (mut session, panel) = long_named_card_session().expect("the card document builds");
            let request = engine::PanelMaterialSet { panel, material: testkit::sample_material_id() };
            session
                .dispatch("panel.material.set", &serde_json::to_value(request).expect("parameters"))
                .expect("the record lands");
            // A decorated render material makes Picture placement present, folded at the bottom of
            // the Material family.
            let mm = |value: i64| units::Length::from_millimetres(value).expect("whole millimetres");
            let decor = materials::Decor::mapped(
                "textures/oak.png",
                mm(600),
                mm(600),
                [mm(-40), mm(15)],
                materials::Turns::ALONG,
                materials::DecorProjection::Planar,
            )
            .expect("a decor");
            let base =
                materials::Base::new([0.6, 0.45, 0.25], Some(decor), 0.7, 0.0, 1.5, 0.0, [0.0; 3]).expect("a base");
            let oak = materials::Material::of_base(materials::MaterialId::new(1).expect("id"), "Oak", base)
                .expect("a material");
            session.set_materials(std::sync::Arc::new(materials::Catalog::from(
                materials::Library::new([oak]).expect("a library"),
            )));
            let surface = engine::NodeMaterialSet {
                node: panel,
                material: Some(model::MaterialRef::new(1).expect("a material ref")),
                finish: None,
            };
            session
                .dispatch(engine::node_cmds::NODE_MATERIAL_SET_ID, &serde_json::to_value(surface).expect("params"))
                .expect("the render material lands");
            let mut editor = ui::Editor::new();
            editor.select_node(Some(panel));
            editor.set_panel_category(category);
            let ctx = egui::Context::default();
            ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
            ui::set_language(&ctx, ui::Lang::En);
            let path = directory.join(format!("panel-audit-{name}-{variant}.png"));
            let picture = paint_card(&render_state, &ctx, canvas, &mut editor, &mut session, &path);
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the audited panel card is in {}", path.display());
        }
    }
}

/// The panel card's document with the board named as long as a workshop stocks one, and that panel.
///
/// A shot of `Chipboard` cannot show a surface that only a long record name breaks (X153).
fn long_named_card_session() -> Result<(engine::Session, model::Id), String> {
    let (project, _frame) = testkit::sample_product_project();
    let panel = project.root().children().first().map(model::Node::id).ok_or("no panel to select")?;
    let session = engine::Session::with_directory(project, testkit::sample_catalog_named(LONG_MATERIAL_NAME));
    Ok((session, panel))
}

/// The canvas a card picture is drawn on, in points.
const CARD_CANVAS: egui::Vec2 = egui::vec2(420.0, 1900.0);

/// The width of the inspector panel's column, in points: the one width the workspace's two panels
/// draw at (`ui::settings::DEFAULT_PANEL_WIDTH`), so a card shot and the window cannot drift.
const CARD_COLUMN: f32 = ui::settings::DEFAULT_PANEL_WIDTH as f32;

/// The gap between the canvas edge and the panel column, in points.
const CARD_MARGIN: f32 = 8.0;

/// Draws one inspector column on the canvas: the chrome behind it, then the card the selection owns.
fn draw_card_column_at(
    ui: &mut egui::Ui,
    canvas: egui::Rect,
    editor: &mut ui::Editor,
    session: &mut engine::Session,
    column: f32,
) {
    let corner = egui::CornerRadius::same(ui::theme::RADIUS);
    ui.painter().rect_filled(canvas, corner, ui::theme::chrome(ui));
    let column = egui::Rect::from_min_size(
        canvas.min + egui::vec2(CARD_MARGIN, CARD_MARGIN),
        egui::vec2(column, canvas.height() - 2.0 * CARD_MARGIN),
    );
    ui.painter().rect_filled(column, corner, ui::theme::panel(ui));
    ui.scope_builder(egui::UiBuilder::new().max_rect(column.shrink(CARD_MARGIN)), |ui| {
        let _ = editor.show_card(ui, session, None, None, column);
    });
}

/// The document the three cards are shot from, and the node each of them is drawn for.
///
/// A panel, a primitive object and a product frame: the three kinds whose cards are different
/// surfaces rather than different fields of one card.
fn card_session() -> Result<(engine::Session, [model::Id; 3]), String> {
    use model::{Geometry, Placement, Primitive};
    let (mut project, frame) = testkit::sample_product_project();
    let root = project.root().id();
    let panel = project.root().children().first().map(model::Node::id).ok_or("no panel to select")?;
    let mm = testkit::millimetres;
    let sphere = Primitive::sphere(mm(400), 24, 12).map_err(|error| error.to_string())?;
    let object = project
        .add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(sphere))
        .map_err(|error| error.to_string())?;
    Ok((engine::Session::with_directory(project, testkit::sample_catalog()), [panel, object, frame]))
}

/// Draws the rubber band mid-drag in both themes, for each of its two rules.
///
/// The band is translucent chrome over the model with a solid outline when it encloses and a dashed
/// one when it crosses (ADR 0137), and neither the fill's weight over a shaded board nor the
/// difference between the two outlines can be read from a rectangle. The four files are
/// `band-window-dark.png`, `band-crossing-dark.png` and the light pair.
/// The first node called `name` in the tree, so a shot can move a part without a click.
fn find_named(nodes: &[model::Node], name: &str) -> Option<model::Id> {
    for node in nodes {
        if node.name() == name {
            return Some(node.id());
        }
        if let Some(children) = node.children()
            && let Some(found) = find_named(children, name)
        {
            return Some(found);
        }
    }
    None
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/wireframe-ink.png"]
fn the_wireframe_on_the_dark_theme_draws_the_black_ink() {
    // U108 made the outline ink black on both variants; a wireframe has no face under its lines, so
    // this picture is the one that says how much of it survives on the dark background.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("wireframe-ink.json");
    let mut settings = Settings::default();
    settings.appearance.theme = ThemeChoice::Dark;
    settings.viewport.style = ui::display::ShadingStyle::Wireframe;
    let session = crate::scene_build::demo_session().expect("the sample session builds");
    let mut app =
        App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the application builds");
    let _ = settle(&mut app, &ctx, &render_state, screen);
    let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let path = directory.join("wireframe-ink.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    println!("the dark wireframe with the black ink is in {}", path.display());
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/floor-opacity-*.png"]
fn the_floor_at_full_and_at_forty_percent_shows_what_stands_under_it() {
    // U109: the plate is blended, so one scene under the same camera at 100 % and at 40 % is the pair
    // that says what the setting does — the shelf moved under the floor is hidden by the opaque
    // plate and seen through the tinted one, and the shadow beside it is drawn in both.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for opacity in [100, 40] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("floor-opacity-{opacity}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = ThemeChoice::Dark;
        settings.viewport.shadow_strength = 65;
        settings.viewport.floor_opacity = opacity;
        let mut session = crate::scene_build::demo_session().expect("the sample session builds");
        let shelf =
            find_named(std::slice::from_ref(&model::Node::Container(session.project().root().clone())), "Loose shelf")
                .expect("the demo scene holds the loose shelf");
        let below =
            model::Placement::new(geom::DVec3::new(150.0, -500.0, -500.0), geom::DQuat::IDENTITY).expect("a placement");
        let params =
            serde_json::to_value(engine::NodePlacementSet { node: shelf, placement: below, unmeasured: false })
                .expect("params");
        session.dispatch("node.placement.set", &params).expect("the shelf moves under the floor");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("floor-opacity-{opacity}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the floor at {opacity} % over a shelf below it is in {}", path.display());
    }
}

/// Draws the Settings › Scene factory material page in both themes (U225), with the longest real
/// record names selected on the three rows.
/// Draws the header's build marker and Settings › About in both themes (U234).
///
/// The rectangle tests prove the strings are drawn; these pictures prove the marker fits beside the
/// wordmark and the full build line reads in the fixed Settings rectangle in both variants.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/build-header-{dark,light}.png and build-about-{dark,light}.png"]
fn the_build_marker_and_about_page_are_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for (name, variant) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("build-info-{name}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let session = crate::scene_build::demo_session().expect("the sample session builds");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let write = |app: &mut App, suffix: &str| {
            let jobs = run_frame(app, &ctx, &render_state, screen, Vec::new());
            let pixels_per_point = ctx.pixels_per_point();
            let size = [
                (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
                (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
            ];
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
            let path = directory.join(format!("build-{suffix}-{name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            assert!(!Picture { width: size[0], height: size[1], rgba }.is_flat(), "{} draws pixels", path.display());
            println!("the {name} {suffix} shot is in {}", path.display());
        };
        write(&mut app, "header");
        app.settings_open = true;
        app.settings_section = ui::settings::SettingsSection::About;
        let _ = settle(&mut app, &ctx, &render_state, screen);
        write(&mut app, "about");
        app.tabs.active_mut().release_target();
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/settings-scene-{dark,light}.png"]
fn the_settings_scene_page_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for (name, variant) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("settings-scene-{name}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut session = crate::scene_build::demo_session().expect("the sample session builds");
        let base = materials::Base::matte([0.62, 0.42, 0.22]).expect("a finish");
        let record =
            materials::Material::of_base(materials::MaterialId::new(1).expect("finish id"), "Oak veneer natural", base)
                .expect("a finish record");
        session.set_materials(std::sync::Arc::new(materials::Catalog::from(
            materials::Library::new([record]).expect("one finish"),
        )));
        let board = session.catalogue().boards().next().expect("a board").id;
        let edge = session.catalogue().bandings().next().expect("an edge band").id;
        let finish = model::MaterialRef::new(1).expect("a render finish");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let mut scene = app.tabs.active().scene_settings();
        scene.panel = model::PanelMaterialDefaults { board: Some(board), edge: Some(edge), finish: Some(finish) };
        app.tabs.active_mut().set_scene_settings(scene);
        app.settings_open = true;
        app.settings_section = ui::settings::SettingsSection::Scene;
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("settings-scene-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the {name} Settings › Scene page is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/settings-view-*.png"]
fn the_settings_window_draws_the_floor_opacity_beside_the_three_strengths() {
    // U109: the floor's opacity is the fourth value in Settings › View, under one *Reset display*
    // with the three display strengths. The picture is the check that the row fits the page and
    // speaks both languages' words, which no assertion can see.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for (name, variant) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("settings-view-{name}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.viewport.floor_opacity = 40;
        let session = crate::scene_build::demo_session().expect("the sample session builds");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        app.settings_open = true;
        app.settings_section = ui::settings::SettingsSection::Viewport;
        let _ = settle(&mut app, &ctx, &render_state, screen);
        // The right column scrolls inside the modal: the picture is taken at its bottom, where the
        // *Display* strengths, the floor opacity and the *Selection* group live (U109, U196).
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -400.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        };
        for _ in 0..6 {
            let _ = run_frame(
                &mut app,
                &ctx,
                &render_state,
                screen,
                vec![egui::Event::PointerMoved(egui::pos2(760.0, 420.0)), wheel.clone()],
            );
        }
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("settings-view-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the {name} Settings › View page is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/display-strength-*.png"]
fn the_display_strengths_fade_the_grid_the_outlines_and_the_shadow() {
    // U64 shipped three display sliders and only one of them ever reached the frame; this pair is
    // the picture that says all three do — the grid, the form outlines and the ground shadow at the
    // workspace's own strengths and at zero.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for (name, grid, edges, shadows) in [("full", 100, 100, 65), ("none", 0, 0, 0)] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("display-strength-{name}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = ThemeChoice::Dark;
        settings.viewport.grid_strength = grid;
        settings.viewport.edge_strength = edges;
        settings.viewport.shadow_strength = shadows;
        let session = crate::scene_build::demo_session().expect("the sample session builds");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        // The fitted view, so the floor, its grid and the shadow under the model are all in frame.
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("display-strength-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the three display strengths at {name} are in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/shadows-*.png"]
fn the_shadow_is_per_view_and_the_view_tab_carries_both_controls() {
    // U107: the View tab's Display group holds the shadow's switch and its one intensity, and a
    // split workspace darkens one cell's floor while the other keeps its own (ADR 0142).
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    // The 200 % cell is the one that shows whether the field and the glyph survive the scale.
    for (name, variant, scale) in
        [("dark", ThemeChoice::Dark, 100), ("light", ThemeChoice::Light, 100), ("dark-200", ThemeChoice::Dark, 200)]
    {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("shadows-{name}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.ui_scale = scale;
        let session = crate::scene_build::demo_session().expect("the sample session builds");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        {
            let document = app.tabs.active_mut();
            document.set_ribbon_open(true);
            document.editor.set_ribbon_tab(ui::toolbars::spec::tab("view").expect("the view tab exists"));
        }
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("shadows-view-tab-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        println!("the {name} View tab's Display group is in {}", path.display());
        if scale != 100 {
            continue;
        }

        // The same view with the switch off, for the eye to compare with the picture above: the
        // floor keeps its plate and loses the silhouette (U107).
        app.tabs.active_mut().toggle_shadows();
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("shadows-off-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        println!("the {name} shadow switched off is in {}", path.display());

        // Four cells of one workspace: the active front view draws no shadow while the top and the
        // axonometric cells keep theirs, so the split is one switch per view, not one per window.
        {
            let document = app.tabs.active_mut();
            document.toggle_shadows();
            document.set_layout(crate::view_layout::LayoutKind::Quad);
            document.toggle_shadows();
        }
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("shadows-split-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the {name} four views with one shadow switched off are in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/flat-view-*.png"]
fn the_simple_view_mode_is_flat_in_both_themes() {
    // Y93: the Simple style draws every face in its flat base colour in both themes, with no
    // lighting, shadow, ambient occlusion or tone curve; the cluster cell names the mode.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for (name, variant) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("flat-view-{name}.json"));
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.viewport.style = ui::display::ShadingStyle::Simple;
        let session = crate::scene_build::demo_session().expect("the sample session builds");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("flat-view-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the {name} Simple view is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/band-*.png"]
fn the_rubber_band_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for (name, variant) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        for rule in ["window", "crossing"] {
            let ctx = egui::Context::default();
            let workspace = testkit::scratch_dir("ui-shots").join(format!("band-{name}-{rule}.json"));
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            let session = crate::scene_build::demo_session().expect("the sample session builds");
            let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
                .expect("the application builds");
            let _ = settle(&mut app, &ctx, &render_state, screen);
            // The whole piece stays in view: the shot is about the rectangle around it, so the
            // camera is not moved in the way the panel shots move it.
            let (low, high) = {
                let document = app.tabs.active();
                let frame = document.frame();
                let scene = document.scene_rect().expect("a settled frame gives the scene a rectangle");
                let mut model = egui::Rect::NOTHING;
                for drawable in frame.drawables() {
                    for position in drawable.mesh.positions.iter() {
                        let world = drawable.world_transform.transform_point3(geom::DVec3::new(
                            f64::from(position[0]),
                            f64::from(position[1]),
                            f64::from(position[2]),
                        ));
                        if let Some(point) = crate::gizmo_math::screen_point(frame.camera, scene, world) {
                            model = model.union(egui::Rect::from_min_max(point, point));
                        }
                    }
                }
                let margin = 40.0;
                (
                    egui::pos2(model.left() - margin, model.bottom() + margin),
                    egui::pos2(model.right() + margin, model.top() - margin),
                )
            };
            // A window is drawn from the low corner to the high one, a crossing band back again.
            let (from, to) = if rule == "window" { (low, high) } else { (high, low) };
            let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(from)]);
            let press = egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![press]);
            let jobs = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(to)]);
            let band = app.tabs.active().rubber_band().expect("the drag drew the band");
            assert_eq!(band.from, from, "the {name} {rule} band starts where the press landed");
            let pixels_per_point = ctx.pixels_per_point();
            let size = [
                (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
                (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
            ];
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
            let path = directory.join(format!("band-{rule}-{name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            app.tabs.active_mut().release_target();
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the {name} {rule} band is in {}", path.display());
        }
    }
}

/// The library's id `value`, as the records of a shot are filed.
fn material(value: u32) -> materials::MaterialId {
    materials::MaterialId::new(value).expect("a non-zero material")
}

/// Draws the material window over the render place: the records, the channels and the decor's swatch.
///
/// A rectangle test cannot answer whether the swatch shows the grain at its scale and its turn, or
/// whether the fields read as one column beside the list; the picture is the answer, and the window's
/// own acts are asserted headlessly in `frame_tests` (Y14, ADR 0251).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/material-window.png"]
fn the_material_window_is_painted_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    // The picture is the settled window, not a frame of its fade-in (an `Area` fades over the
    // style's time, which the shot's rapid frames never reach).
    ctx.all_styles_mut(|style| {
        style.animation_time = 0.0;
        style.scroll_animation = egui::style::ScrollAnimation::none();
    });
    let workspace = testkit::scratch_dir("ui-shots/material").join("workspace.json");
    let store = materials::Store::at(workspace.parent().expect("a folder").to_path_buf());
    // A scan of the sample board, four tones, so the swatch's tiles and their turn are visible.
    let scan: Vec<u8> = [[176, 128, 78, 255], [150, 104, 62, 255], [196, 148, 96, 255], [128, 88, 52, 255]].concat();
    std::fs::create_dir_all(store.textures()).expect("the textures folder");
    testkit::write_png(&store.textures().join("oak.png"), 2, 2, &scan).expect("the scan is written");
    let decor = materials::Decor::new(
        "textures/oak.png",
        units::Length::from_millimetres(150).expect("a length"),
        materials::Turns::ALONG,
    )
    .expect("a decor");
    let oak = materials::Base::new([0.62, 0.42, 0.22], Some(decor), 0.6, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
    let coat = materials::Coat::glossed(85.0).expect("a lacquer");
    let records = [
        materials::Material::of_base(material(1), "Oak, natural", oak)
            .expect("a record")
            .with_emboss(Some(materials::Emboss::preset(materials::EmbossPreset::St10).expect("a preset")))
            .expect("an embossed record"),
        materials::Material::new(material(2), "Lacquer 85", None, Some(coat)).expect("a record"),
    ];
    let library = materials::Library::new(records).expect("two records");
    store.write(&library).expect("the library file");
    let catalog = materials::Catalog::open(Some(&store)).expect("the catalog reads the workspace");
    let mut project = testkit::sample_project();
    let panel = model::Id::new(2).expect("the fixture's panel");
    project
        .set_node_material(panel, Some(model::Appearance::base_only(model::MaterialRef::new(1).expect("a material"))))
        .expect("the panel wears the board");
    let session = engine::Session::new(project.clone()).with_materials(catalog.clone());
    let session_light = engine::Session::new(project).with_materials(catalog);
    let workspace_light = workspace.clone();
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the shell builds");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);
    app.tabs.active_mut().render_open = true;
    app.material_window.open();
    let _ = settle(&mut app, &ctx, &render_state, screen);
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let path = directory.join("material-window.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the material window is in {}", path.display());

    // The Emboss card: scroll the centre field column down to its fields and relief preview.
    for _ in 0..24 {
        let events = vec![
            egui::Event::PointerMoved(egui::pos2(520.0, 600.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -120.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            },
        ];
        app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
    }
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the emboss frame paints");
    let path = directory.join("material-emboss.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    println!("the emboss card is in {}", path.display());

    // The Procedural tab: built-in relief maps with their generated previews (U205).
    let procedural = app_control(
        &mut app,
        &ctx,
        &render_state,
        screen,
        egui::accesskit::Role::Button,
        ui::Message::MaterialsTabProcedural.text(ui::Lang::En),
    )
    .expect("the window publishes the Procedural tab");
    for events in [
        vec![egui::Event::PointerMoved(procedural)],
        vec![pointer(procedural, true)],
        vec![pointer(procedural, false)],
        Vec::new(),
    ] {
        app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
    }
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the procedural frame paints");
    let path = directory.join("material-procedural.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    println!("the procedural tab is in {}", path.display());

    // The Textures tab: every texture card draws its own picture (U204).
    let textures = app_control(
        &mut app,
        &ctx,
        &render_state,
        screen,
        egui::accesskit::Role::Button,
        ui::Message::MaterialsTabTextures.text(ui::Lang::En),
    )
    .expect("the window publishes the Textures tab");
    for events in [
        vec![egui::Event::PointerMoved(textures)],
        vec![pointer(textures, true)],
        vec![pointer(textures, false)],
        Vec::new(),
    ] {
        app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
    }
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the texture frame paints");
    let path = directory.join("material-textures.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the textures tab is in {}", path.display());

    // The same two tabs in the light theme, so the colour tokens are checked by eye too.
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.all_styles_mut(|style| {
        style.animation_time = 0.0;
        style.scroll_animation = egui::style::ScrollAnimation::none();
    });
    let shot = Shot {
        preset: ThemePreset::GraphiteCopper,
        variant: ThemeChoice::Light,
        opacity: DEFAULT_PANEL_OPACITY,
        folded: false,
        scale: 100,
    };
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace_light, shot.settings(), session_light)
        .expect("the light shell builds");
    app.tabs.active_mut().render_open = true;
    app.material_window.open();
    let _ = settle(&mut app, &ctx, &render_state, screen);
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let pixels_per_point = ctx.pixels_per_point();
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the light frame paints");
    let path = directory.join("material-window-light.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the light material window is in {}", path.display());
    let textures = app_control(
        &mut app,
        &ctx,
        &render_state,
        screen,
        egui::accesskit::Role::Button,
        ui::Message::MaterialsTabTextures.text(ui::Lang::En),
    )
    .expect("the light window publishes the Textures tab");
    for events in [
        vec![egui::Event::PointerMoved(textures)],
        vec![pointer(textures, true)],
        vec![pointer(textures, false)],
        Vec::new(),
    ] {
        app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
    }
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the light texture frame paints");
    let path = directory.join("material-textures-light.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the light textures tab is in {}", path.display());
}

/// Draws the Materials window with a revealed workspace record selected and highlighted in both
/// themes (U244): the tree row scrolled into view, the record card on the right of it and the
/// AssistantUi highlight ring over the selected row.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/material-show-*.png"]
fn the_material_window_show_material_selection_is_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let workspace = testkit::scratch_dir("ui-shots/material-show").join("workspace.json");
    let store = materials::Store::at(workspace.parent().expect("a folder").to_path_buf());
    let oak = materials::Material::of_base(
        material(17),
        "Procedural Oak Demo",
        materials::Base::matte([0.62, 0.42, 0.22]).expect("a board"),
    )
    .expect("a record")
    .with_group("Wood/Veneer")
    .expect("a folder");
    store.write(&materials::Library::new([oak]).expect("one record")).expect("the workspace library writes");
    let catalog = materials::Catalog::open(Some(&store)).expect("the catalog reads the workspace");
    let project = testkit::sample_project();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for (variant, name) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| {
            style.animation_time = 0.0;
            style.scroll_animation = egui::style::ScrollAnimation::none();
        });
        let shot = Shot {
            preset: ThemePreset::GraphiteCopper,
            variant,
            opacity: DEFAULT_PANEL_OPACITY,
            folded: false,
            scale: 100,
        };
        let session = engine::Session::new(project.clone()).with_materials(catalog.clone());
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace.clone(), shot.settings(), session)
            .expect("the shell builds");
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let answer =
            app.apply_ui_action(mcp::UiRequest::ShowMaterial { id: Some(17), name: None, materials_tab: None });
        assert!(!answer.failed(), "show_material reveals the record: {:?}", answer.body());
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("material-show-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the selected material window is in {}", path.display());
        app.tabs.active_mut().release_target();
    }
}

/// Draws the transient assistant highlight on a registered UI target in both themes (U245): the
/// accent ring and click marker wrap the header's assistant toggle, the same marker every
/// generalized `ui_action` target action paints.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/ui-target-highlight-{dark,light}.png"]
fn the_ui_target_highlight_is_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for (variant, name) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| {
            style.animation_time = 0.0;
            style.scroll_animation = egui::style::ScrollAnimation::none();
        });
        let shot = Shot {
            preset: ThemePreset::GraphiteCopper,
            variant,
            opacity: DEFAULT_PANEL_OPACITY,
            folded: false,
            scale: 100,
        };
        let workspace = testkit::scratch_dir("ui-shots").join(format!("ui-target-workspace-{name}.json"));
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, shot.settings(), session)
            .expect("the shell builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let answer = app.apply_ui_action(mcp::UiRequest::Highlight { id: "ui.header.assistant".to_owned() });
        assert!(!answer.failed(), "the registered header control can be highlighted: {:?}", answer.body());
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
        let path = directory.join(format!("ui-target-highlight-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the UI target highlight is in {}", path.display());
        app.tabs.active_mut().release_target();
    }
}

/// Draws the corner parameter card over the scene, in both themes.
///
/// U146: the inspector's corner row is one button, and the treatment list and its numbers live in a
/// card over the scene. The picture is the eye check the task names — `corner-card-dark.png` and
/// `corner-card-light.png` — because a card that floats over a translucent panel and a lit model is
/// judged by looking, not by its rectangles.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/corner-card-*.png"]
fn the_corner_parameter_card_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let name = match variant {
            ThemeChoice::Light => "light",
            ThemeChoice::Dark | ThemeChoice::System => "dark",
        };
        let ctx = egui::Context::default();
        // The shot aims its two presses at what the frame published, so the tree is on; the picture
        // is the settled card, not a frame of its fade-in (an `Area` fades over the style's time).
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let shot = Shot {
            preset: ThemePreset::GraphiteCopper,
            variant,
            opacity: DEFAULT_PANEL_OPACITY,
            folded: false,
            scale: 100,
        };
        let workspace = testkit::scratch_dir("ui-shots").join(format!("corner-card-{name}.json"));
        let session = crate::scene_build::demo_session().expect("the sample scene");
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, shot.settings(), session)
            .expect("the application builds offscreen");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        // The Shape section starts folded (U143), so its header is the first press; the corner's
        // button is the second, and it opens the card the picture is about.
        for (role, label) in [
            (egui::accesskit::Role::Button, ui::Message::SectionShape.text(ui::Lang::En)),
            (egui::accesskit::Role::Button, "Corner 1"),
        ] {
            let at = app_control(&mut app, &ctx, &render_state, screen, role, label)
                .unwrap_or_else(|| panic!("the frame publishes no {role:?} named {label:?}"));
            for events in
                [vec![egui::Event::PointerMoved(at)], vec![pointer(at, true)], vec![pointer(at, false)], Vec::new()]
            {
                let output = app_frame(&mut app, &ctx, &render_state, screen, events);
                output.drop_without_applying_deltas();
            }
        }
        assert!(app.tabs.active().operation_card_is_open(), "the corner button opens its card");
        // The radius is the treatment with a number in it, so the picture shows the field and the
        // card's own height rather than its shortest state.
        let radius = app_control(&mut app, &ctx, &render_state, screen, egui::accesskit::Role::Button, "Radius")
            .expect("the open card offers the radius");
        for events in [
            vec![egui::Event::PointerMoved(radius)],
            vec![pointer(radius, true)],
            vec![pointer(radius, false)],
            Vec::new(),
        ] {
            let output = app_frame(&mut app, &ctx, &render_state, screen, events);
            output.drop_without_applying_deltas();
        }
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the window paints");
        let path = directory.join(format!("corner-card-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the corner card is in {}", path.display());
    }
}

/// One frame of the whole window, with its textures uploaded, answered as what it drew.
fn app_frame(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
        app.frame(ui);
    });
    let mut delta = std::mem::take(&mut output.textures_delta);
    {
        let mut renderer = render_state.renderer.write();
        for (id, images) in &delta.set {
            for image in images {
                renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
            }
        }
        for id in &delta.free {
            renderer.free_texture(id);
        }
    }
    delta.clear();
    output
}

/// The middle of the control the last frame published with `role` and `label`.
fn app_control(
    app: &mut App,
    ctx: &egui::Context,
    render_state: &egui_wgpu::RenderState,
    screen: egui::Rect,
    role: egui::accesskit::Role,
    label: &str,
) -> Option<egui::Pos2> {
    let output = app_frame(app, ctx, render_state, screen, Vec::new());
    let update = output.platform_output.accesskit_update.as_ref()?;
    let at = update.nodes.iter().find_map(|(_, node)| {
        if node.role() != role || node.label() != Some(label) {
            return None;
        }
        let bounds = node.bounds()?;
        Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
    });
    output.drop_without_applying_deltas();
    at
}

fn pointer(at: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
#[ignore = "needs a GPU adapter and Z3L_SCENE; writes target/ui-shots/kitchen.png"]
fn a_saved_scene_is_drawn_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let Ok(path) = std::env::var("Z3L_SCENE") else {
        println!("Z3L_SCENE names no saved scene");
        return;
    };
    let Ok(scene) = project::SceneFile::read(std::path::Path::new(&path)) else {
        println!("{path} is no scene this build reads");
        return;
    };
    let session = engine::Session::with_directory(scene.document().clone(), testkit::sample_catalog());
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots/kitchen").join("workspace.json");
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the shell builds");
    app.tabs.active_mut().frame_all();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory");
    let out = directory.join("kitchen.png");
    testkit::write_png(&out, size[0], size[1], &rgba).expect("the picture is written");
    println!("{}", out.display());
}

/// Draws a picked open product frame: its envelope in the selection ink and the screen-space
/// outline, with the panel inside left unhighlighted (X162).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/open-frame-pick.png"]
fn a_picked_open_frame_is_painted_offscreen_with_its_outline_alone() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let mm = testkit::millimetres;
    let root = model::Container::new(model::Id::new(1).expect("id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("a project");
    let envelope = model::Envelope::new(mm(600), mm(560), mm(720)).expect("a box");
    let product = project
        .add_product(
            project.root().id(),
            "Cabinet",
            model::ClassCode::GENERAL_PRODUCT,
            envelope,
            model::Placement::IDENTITY,
        )
        .expect("a product");
    let size = model::PanelNominalSize::new(mm(500), mm(400)).expect("a panel size");
    project.add_panel(product, "Side", size, None, mm(18), model::Placement::IDENTITY).expect("a panel");
    let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
    assert!(session.open_product(product), "the fixture product opens");
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("open-frame-pick.json");
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, Settings::default(), session)
        .expect("the application builds");
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);
    app.tabs.active_mut().editor.select_nodes(vec![product]);
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    assert!(app.tabs.active().highlighted_edges().is_empty(), "no part is highlighted with the open frame");
    assert_eq!(app.tabs.active().highlighted_envelopes().len(), 1, "the frame's envelope carries the outline");
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the picked frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("open-frame-pick.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    let painted = picture.near(ui::theme::selection_ink());
    assert!(painted > 100, "the picked frame's outline reaches the picture: {painted} pixels");
    println!("the picked open frame is in {}", path.display());
}

/// Draws the viewport looking through an authored camera: the camera's render field is shown as a
/// dashed passepartout frame that follows the camera's resolution, aspect and projection (U213).
///
/// The camera is born 1920 x 1080 while the window is 1280 x 840, so the film is pillarboxed: the
/// dashed frame runs full width with bands above and below it, exactly as Blender's camera frame in
/// camera view. The picture is for the eye, not for a pixel comparison.
/// Draws the Render place with a finished picture and a dragged render region: the chosen crop
/// rectangle is outlined in guide ink with the outside dimmed, and the toolbar shows the Region
/// tool active (Y44). The picture is for the eye, not for a pixel comparison.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/render-region-frame.png"]
fn the_render_place_draws_the_dragged_region_frame() {
    for (variant, name) in
        [(ThemeChoice::Dark, "render-region-frame.png"), (ThemeChoice::Light, "render-region-frame-light.png")]
    {
        let render_state = match render_state() {
            Ok(render_state) => render_state,
            Err(reason) => {
                println!("{reason}");
                return;
            }
        };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(name.replace(".png", ".json"));
        let session = crate::scene_build::demo_session().expect("the demo session builds");
        let mut settings = Settings::default();
        settings.appearance.panel_opacity = 0;
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let document = app.tabs.active_mut();
        document.render_open = true;
        let frame = document.render_frame().expect("the demo scene has a frame");
        let camera = document.camera();
        let revision = document.session.project().revision().get();
        {
            let (render, _, _, _) = document.render_place.page_parts();
            render.width = 320;
            render.height = 200;
            render.samples = 4;
            render.auto_size = false;
            render.global_light = true;
            render.studio = 40.0;
            render.denoise = false;
        }
        document
            .render_place
            .start(&ctx, Some(&render_state), frame, camera, revision)
            .expect("the preview render starts");
        document.render_place.wait(&ctx, Some(&render_state));
        {
            let (render, _, _, _) = document.render_place.page_parts();
            render.set_crop_rect(ui::render_page::FrameRect { x: 60, y: 35, width: 180, height: 120 });
        }
        document.render_place.set_mode(ui::render_page::PictureMode::Region);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the render place paints");
        let directory = testkit::ui_shots_dir().expect("the shots directory is created");
        let path = directory.join(name);
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the render place's region frame is in {}", path.display());
    }
}

/// Draws the Render place in camera mode with Camera 1's 4500 x 3000 (3:2) frame: the full
/// Render window draft and picture, then a live render pane, in both themes (Y61). The picture
/// fills the 3:2 frame instead of the 16:9 window room.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/render-camera-frame-{dark,light}.png and render-camera-frame-pane-{dark,light}.png"]
fn the_camera_frame_render_place_and_live_pane_are_painted_in_both_themes() {
    use geom::{DQuat, DVec3};
    use model::{CameraProjection, CameraSize, Placement};

    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for (variant, suffix) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        let render_state = match render_state() {
            Ok(render_state) => render_state,
            Err(reason) => {
                println!("{reason}");
                return;
            }
        };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("render-camera-frame-{suffix}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let root = session.project().root().id();
        let target = [testkit::millimetres(450), testkit::millimetres(100), testkit::millimetres(400)];
        let create = serde_json::to_value(engine::CameraCreate {
            parent: root,
            name: "Camera 1".to_owned(),
            placement: Placement::new(DVec3::new(450.0, 900.0, 1_000.0), DQuat::IDENTITY).expect("placement"),
            projection: CameraProjection::DEFAULT,
            look_at: Some(target),
        })
        .expect("camera parameters");
        let camera = session
            .dispatch(engine::scene_cmds::CAMERA_CREATE_ID, &create)
            .expect("the camera is created")
            .created_id()
            .expect("a camera id");
        let size = CameraSize::new(4_500, 3_000).expect("Camera 1's frame");
        session
            .dispatch(
                engine::scene_cmds::CAMERA_SIZE_SET_ID,
                &serde_json::to_value(engine::scene_cmds::CameraSizeSet { camera, size }).expect("size parameters"),
            )
            .expect("the camera frame size is set");
        session
            .dispatch(
                engine::scene_cmds::SCENE_ACTIVE_CAMERA_SET_ID,
                &serde_json::to_value(engine::scene_cmds::SceneActiveCameraSet { camera: Some(camera) })
                    .expect("active camera parameters"),
            )
            .expect("the camera is active");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.panel_opacity = 100;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        app.tabs.active_mut().render_open = true;
        let _ = settle(&mut app, &ctx, &render_state, screen);
        {
            let document = app.tabs.active_mut();
            let (render, _, _, _) = document.render_place.page_parts();
            assert_eq!(
                u64::from(render.width) * u64::from(size.height()),
                u64::from(render.height) * u64::from(size.width()),
                "the full Render place draft is Camera 1's 3:2: {}x{}",
                render.width,
                render.height
            );
            render.samples = 4;
            render.denoise = false;
            render.global_light = true;
            render.studio = 40.0;
        }
        app.start_render(&ctx);
        app.tabs.active_mut().render_place.wait(&ctx, Some(&render_state));
        {
            let document = app.tabs.active_mut();
            let run = document.render_place.stage().run().expect("the full render finished").clone();
            assert_eq!(
                u64::from(run.width) * u64::from(size.height()),
                u64::from(run.height) * u64::from(size.width()),
                "the full Render picture is 3:2: {}x{}",
                run.width,
                run.height
            );
        }
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let shot_size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, shot_size, pixels_per_point).expect("the render place paints");
        let path = directory.join(format!("render-camera-frame-{suffix}.png"));
        testkit::write_png(&path, shot_size[0], shot_size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: shot_size[0], height: shot_size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the camera-mode render place is in {}", path.display());

        // The live render pane in the same scene uses the same camera field and aspect.
        app.tabs.active_mut().render_open = false;
        app.tabs.active_mut().set_active_content(crate::view_layout::LeafContent::Render);
        let slot = {
            let document = app.tabs.active_mut();
            let slot = document.render_pane_slots()[0];
            let (render, _, _, _) = document.render_slot_mut(slot).page_parts();
            render.samples = 4;
            render.denoise = false;
            render.global_light = true;
            render.studio = 40.0;
            slot
        };
        let _ = settle(&mut app, &ctx, &render_state, screen);
        {
            let document = app.tabs.active_mut();
            let (render, _, _, _) = document.render_slot_mut(slot).page_parts();
            assert_eq!(
                u64::from(render.width) * u64::from(size.height()),
                u64::from(render.height) * u64::from(size.width()),
                "the live pane draft is Camera 1's 3:2: {}x{}",
                render.width,
                render.height
            );
            // The first live-pane Interactive Preview starts on the frame the pane appears and is
            // one sample at 320–480 px; wait for that draft to answer before reading its stage.
            document.render_slot_mut(slot).wait(&ctx, Some(&render_state));
            let run = document.render_slot_mut(slot).stage().run().expect("the live pane render finished").clone();
            assert_eq!(
                u64::from(run.width) * u64::from(size.height()),
                u64::from(run.height) * u64::from(size.width()),
                "the live pane picture is 3:2: {}x{}",
                run.width,
                run.height
            );
        }
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let shot_size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, shot_size, pixels_per_point).expect("the live pane paints");
        let path = directory.join(format!("render-camera-frame-pane-{suffix}.png"));
        testkit::write_png(&path, shot_size[0], shot_size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: shot_size[0], height: shot_size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the camera-mode live pane is in {}", path.display());

        app.tabs.active_mut().render_slot_mut(slot).release(&render_state);
        app.tabs.active_mut().render_place.release(&render_state);
        app.tabs.active_mut().release_target();
    }
}

/// Draws the Render place's environment card with a bundled standard HDRI map selected and its
/// standard-map list open, in both themes (Y53).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/standard-hdri-{dark,light}.png"]
fn the_standard_hdri_picker_is_painted_offscreen_in_both_themes() {
    for (variant, name) in
        [(ThemeChoice::Dark, "standard-hdri-dark.png"), (ThemeChoice::Light, "standard-hdri-light.png")]
    {
        let render_state = match render_state() {
            Ok(render_state) => render_state,
            Err(reason) => {
                println!("{reason}");
                return;
            }
        };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| {
            style.animation_time = 0.0;
            style.scroll_animation = egui::style::ScrollAnimation::none();
        });
        let directory = testkit::ui_shots_dir().expect("the shots directory is created");
        let workspace = testkit::scratch_dir("ui-shots").join(name.replace(".png", ".json"));
        let session = crate::scene_build::demo_session().expect("the demo session builds");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.panel_opacity = 100;
        settings.panels.scene.visible = false;
        settings.panels.inspector.visible = false;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().render_open = true;
        let environment = model::Environment::builtin(
            model::BuiltinHdri::WarmSunrise,
            units::Degrees::from_millidegrees(45_000),
            1.2,
        )
        .expect("a bundled map");
        app.tabs
            .active_mut()
            .session
            .dispatch(engine::SCENE_ENVIRONMENT_SET_ID, &serde_json::json!({ "environment": environment }))
            .expect("the standard map is dispatched as one command");
        let _ = settle(&mut app, &ctx, &render_state, screen);
        // Scroll the rail to the Light & environment section and open the standard-map list.
        for _ in 0..9 {
            let events = vec![
                egui::Event::PointerMoved(egui::pos2(WINDOW.x - 150.0, 420.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -120.0),
                    modifiers: egui::Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                },
            ];
            app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
        }
        for _ in 0..40 {
            app_frame(&mut app, &ctx, &render_state, screen, Vec::new()).drop_without_applying_deltas();
        }
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let output = app_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let update = output.platform_output.accesskit_update.as_ref().expect("accesskit publishes the frame");
        let selected = ui::Message::RenderEnvironmentWarmSunrise.text(ui::Lang::En);
        let combo = update
            .nodes
            .iter()
            .find_map(|(_, node)| {
                if node.role() != egui::accesskit::Role::ComboBox || node.value() != Some(selected) {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            })
            .expect("the standard-map combo is published in the environment card");
        output.drop_without_applying_deltas();
        for events in [
            vec![egui::Event::PointerMoved(combo)],
            vec![pointer(combo, true)],
            vec![pointer(combo, false)],
            Vec::new(),
        ] {
            app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
        }
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the environment card paints");
        let path = directory.join(name);
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the standard HDRI picker is in {}", path.display());
    }
}

/// Draws the Render place's live camera mode twice: the cheap interactive draft while the hand
/// turns the view, then the full settled render after the one-second debounce (Y43).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/render-live-draft.png and render-live-settled.png"]
fn the_live_render_shows_a_cheap_draft_and_then_the_settled_render() {
    use std::time::{Duration, Instant};
    for (variant, suffix) in [(ThemeChoice::Dark, ""), (ThemeChoice::Light, "-light")] {
        let render_state = match render_state() {
            Ok(render_state) => render_state,
            Err(reason) => {
                println!("{reason}");
                return;
            }
        };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("render-live{suffix}.json"));
        let session = crate::scene_build::demo_session().expect("the demo session builds");
        let mut settings = Settings::default();
        settings.appearance.panel_opacity = 0;
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let directory = testkit::ui_shots_dir().expect("the shots directory is created");
        let paint_and_write = |app: &mut App, name: &str| {
            let jobs = settle(app, &ctx, &render_state, screen);
            let pixels_per_point = ctx.pixels_per_point();
            let size = [
                (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
                (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
            ];
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the render place paints");
            let path = directory.join(name);
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the live render place is in {}", path.display());
            picture
        };
        let (frame, camera, revision) = {
            let document = app.tabs.active_mut();
            document.render_open = true;
            let waited = Instant::now();
            while !document.render_place.is_tracer_ready() && waited.elapsed() < Duration::from_secs(10) {
                document.render_place.poll(&ctx, Some(&render_state));
                std::thread::sleep(Duration::from_millis(1));
            }
            let frame = document.render_frame().expect("the demo scene has a frame");
            let camera = document.camera();
            let revision = document.session.project().revision().get();
            {
                let (render, _, _, _) = document.render_place.page_parts();
                render.width = 640;
                render.height = 400;
                render.samples = 64;
                render.auto_size = false;
                render.global_light = true;
                render.studio = 40.0;
                render.denoise = true;
            }
            (frame, camera, revision)
        };
        {
            let document = app.tabs.active_mut();
            let plan = document.render_place.plan(camera, None).expect("the first plan");
            document.render_place.set_plan(Ok(plan));
            document
                .render_place
                .start(&ctx, Some(&render_state), frame.clone(), camera, revision)
                .expect("the first full render starts");
            document.render_place.wait(&ctx, Some(&render_state));
            document.render_place.set_mode(ui::render_page::PictureMode::Camera);
        }
        // Turn the live camera and let the cheap interactive pass answer.
        let draft_camera = {
            let document = app.tabs.active_mut();
            document.render_place.orbit(camera, 24.0, 9.0);
            let camera_now = document.render_place.camera_for(camera);
            assert!(document.render_place.take_due_draft(Instant::now()), "the camera move asks for a draft");
            document
                .render_place
                .start_draft(&ctx, Some(&render_state), frame.clone(), camera_now, revision)
                .expect("the interactive draft starts");
            let waited = Instant::now();
            while !document.render_place.is_draft_shown() && waited.elapsed() < Duration::from_secs(10) {
                document.render_place.poll(&ctx, Some(&render_state));
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(document.render_place.is_draft_shown(), "the interactive draft is the picture");
            camera_now
        };
        let draft = paint_and_write(&mut app, &format!("render-live-draft{suffix}.png"));
        // Release the hand: the full redraw waits out its one-second debounce (Y43), then starts and
        // settles on the full-quality picture.
        {
            let document = app.tabs.active_mut();
            document.render_place.settle_camera();
            assert!(!document.render_place.take_due_re_render(Instant::now()), "the full redraw is debounced");
            assert!(
                document.render_place.take_due_re_render(Instant::now() + Duration::from_millis(1100)),
                "the full redraw is due after about a second"
            );
            assert!(document.render_place.is_draft_shown(), "the interactive picture holds during the full run");
            let plan = document.render_place.plan(draft_camera, None).expect("the settled plan");
            document.render_place.set_plan(Ok(plan));
            document
                .render_place
                .start(&ctx, Some(&render_state), frame, draft_camera, revision)
                .expect("the settled full render starts");
            assert!(document.render_place.picture().is_some(), "the draft stays visible when the full render starts");
            let waited = Instant::now();
            while document.render_place.is_running()
                && document.render_place.is_draft_shown()
                && waited.elapsed() < Duration::from_secs(10)
            {
                document.render_place.poll(&ctx, Some(&render_state));
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(
                document.render_place.is_running(),
                "the 64-sample full run is still tracing when its first clean checkpoint arrives"
            );
            assert!(!document.render_place.is_draft_shown(), "the full checkpoint replaced the draft");
        }
        let _progressive = paint_and_write(&mut app, &format!("render-live-progressive{suffix}.png"));
        {
            let document = app.tabs.active_mut();
            document.render_place.wait(&ctx, Some(&render_state));
            assert!(!document.render_place.is_draft_shown(), "the settled run keeps the full picture");
        }
        let settled = paint_and_write(&mut app, &format!("render-live-settled{suffix}.png"));
        assert!(
            draft.differing_pixels(&settled) > 500,
            "the interactive draft and the settled render are visibly different pictures"
        );
        app.tabs.active_mut().render_place.release(&render_state);
        app.tabs.active_mut().release_target();
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/camera-view-passepartout.png"]
fn the_camera_view_draws_the_render_field_as_a_dashed_frame() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    use geom::{DQuat, DVec3};
    use model::{CameraProjection, CameraSize, Placement};

    let ctx = egui::Context::default();
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let workspace = testkit::scratch_dir("ui-shots").join("camera-view-passepartout.json");
    let mut session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
    let root = session.project().root().id();
    // A camera looking at the sample cabinet from above and behind, one metre from its target.
    let target = [testkit::millimetres(450), testkit::millimetres(100), testkit::millimetres(400)];
    let create = serde_json::to_value(engine::CameraCreate {
        parent: root,
        name: "Camera".to_owned(),
        placement: Placement::new(DVec3::new(450.0, 900.0, 1000.0), DQuat::IDENTITY).expect("a placement"),
        projection: CameraProjection::DEFAULT,
        look_at: Some(target),
    })
    .expect("the camera creation parameters");
    let camera = session
        .dispatch(engine::scene_cmds::CAMERA_CREATE_ID, &create)
        .expect("the camera is created")
        .created_id()
        .expect("a camera id");
    session
        .dispatch(
            engine::scene_cmds::SCENE_ACTIVE_CAMERA_SET_ID,
            &serde_json::to_value(engine::scene_cmds::SceneActiveCameraSet { camera: Some(camera) })
                .expect("the active camera parameters"),
        )
        .expect("the active camera is set");
    let mut settings = Settings::default();
    settings.appearance.panel_opacity = 0;
    let mut app =
        App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the application builds");
    // Look through the authored camera: the view is the camera's own, and its render field is
    // framed by the dashed passepartout.
    let active = app.tabs.active_mut().layout.active();
    app.tabs
        .active_mut()
        .layout
        .leaf_mut(active)
        .expect("the active leaf exists")
        .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);
    app.tabs.active_mut().zoom_active_view(1.0);
    let jobs = settle(&mut app, &ctx, &render_state, screen);
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the camera view paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("camera-view-passepartout.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    // The 1920 x 1080 film in a 1280 x 840 view is pillarboxed: full width, centred height.
    let frame = crate::scene_gizmo::camera_render_frame(
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 840.0)),
        CameraSize::new(1920, 1080).expect("high definition"),
    )
    .expect("a film frame");
    assert!((frame.min.y - 60.0).abs() < 1.0e-6 && (frame.max.y - 780.0).abs() < 1.0e-6);
    println!("the camera view is in {}", path.display());
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/camera-dof-{on,off}-{dark,light}.png"]
fn the_viewport_dof_preview_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    use geom::{DQuat, DVec3};
    use model::{CameraProjection, CameraSize, Placement};

    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("camera-dof-{name}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let root = session.project().root().id();
        let target = [testkit::millimetres(450), testkit::millimetres(100), testkit::millimetres(400)];
        let create = serde_json::to_value(engine::CameraCreate {
            parent: root,
            name: "Camera".to_owned(),
            placement: Placement::new(DVec3::new(450.0, 900.0, 1000.0), DQuat::IDENTITY).expect("a placement"),
            projection: CameraProjection::DEFAULT,
            look_at: Some(target),
        })
        .expect("the camera creation parameters");
        let camera = session
            .dispatch(engine::scene_cmds::CAMERA_CREATE_ID, &create)
            .expect("the camera is created")
            .created_id()
            .expect("a camera id");
        let lens = model::CameraLens::with_sensor_height(
            testkit::millimetres(25),
            testkit::millimetres(500),
            testkit::millimetres(24),
        )
        .expect("a lens");
        let lens_params = serde_json::to_value(engine::CameraLensSet { camera, lens }).expect("lens params");
        session.dispatch(engine::scene_cmds::CAMERA_LENS_SET_ID, &lens_params).expect("the lens is set");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.panel_opacity = 0;
        let mut app =
            App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the app builds");
        let active = app.tabs.active_mut().layout.active();
        app.tabs
            .active_mut()
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        app.tabs.active_mut().editor.select_nodes(vec![camera]);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let mut pictures = Vec::new();
        for on in [false, true] {
            app.tabs.active_mut().layout.set_active_dof_preview(on);
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the camera view paints");
            let suffix = if on { "on" } else { "off" };
            let path = directory.join(format!("camera-dof-{suffix}-{name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the DoF preview is in {}", path.display());
            pictures.push(picture);
        }
        assert!(
            pictures[0].differing_pixels(&pictures[1]) > 100,
            "the on preview visibly blurs the scene: {} pixels differ",
            pictures[0].differing_pixels(&pictures[1])
        );
        // The U213 frame rectangle stays legitimate while the preview is on.
        let frame = crate::scene_gizmo::camera_render_frame(
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 840.0)),
            CameraSize::new(1920, 1080).expect("high definition"),
        )
        .expect("a film frame");
        assert!((frame.min.y - 60.0).abs() < 1.0e-6);
        app.tabs.active_mut().release_target();
    }
}

/// Draws the Y73 quick-render camera badge and icon-only fast-render strip in both themes and both
/// languages, at 1280 x 840, at the minimum 640 x 480 window and at 200 % UI scale.
///
/// The badge is a photo-camera button at the top centre (with a compact lock when pinned), idle
/// has no duplicate text strip, running/kept states show 28 pt icon-only controls whose accessible
/// names the shot test presses, and progress/badge/Out of date/failure remain text. The overlay
/// keeps Y69's frame alignment, Hide/Show, Out of date, Clear/Cancel and no document mutation.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/camera-fast-render-*-{dark,light}-{en,ru}.png including 640x480 and scale200"]
fn the_fast_render_overlay_is_painted_in_both_themes_and_languages() {
    use std::time::{Duration, Instant};

    use model::CameraSize;

    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let role = egui::accesskit::Role::Button;
    for (variant, theme_name) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Light, "light")] {
        for (language, lang_name) in [(ui::settings::Language::English, "en"), (ui::settings::Language::Russian, "ru")]
        {
            let render_state = match render_state() {
                Ok(render_state) => render_state,
                Err(reason) => {
                    println!("{reason}");
                    return;
                }
            };
            let lang = if matches!(language, ui::settings::Language::Russian) { ui::Lang::Ru } else { ui::Lang::En };
            let build = |name: &str, screen: egui::Rect, scale: u32| {
                let ctx = egui::Context::default();
                ctx.enable_accesskit();
                ctx.all_styles_mut(|style| style.animation_time = 0.0);
                let workspace = testkit::scratch_dir("ui-shots")
                    .join(format!("camera-fast-render-{name}-{theme_name}-{lang_name}.json"));
                let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests")
                    .join("recipes")
                    .join("studio")
                    .join("studio-still-life.z3l");
                let scene = project::SceneFile::read(&path).expect("the still life reads");
                let project = scene.into_document();
                let camera = project.camera_ids().into_iter().next().expect("the still life camera");
                let mut session = engine::Session::with_directory(project, testkit::sample_catalog());
                let size = CameraSize::new(4500, 3000).expect("a 3:2 film");
                session
                    .dispatch(
                        engine::scene_cmds::CAMERA_SIZE_SET_ID,
                        &serde_json::to_value(engine::scene_cmds::CameraSizeSet { camera, size }).expect("size params"),
                    )
                    .expect("the camera frame size is set");
                session
                    .dispatch(
                        engine::scene_cmds::SCENE_ACTIVE_CAMERA_SET_ID,
                        &serde_json::to_value(engine::scene_cmds::SceneActiveCameraSet { camera: Some(camera) })
                            .expect("active camera parameters"),
                    )
                    .expect("the camera is active");
                let mut settings = Settings::default();
                settings.appearance.theme = variant;
                settings.appearance.language = language;
                settings.appearance.panel_opacity = 100;
                settings.appearance.ui_scale = scale;
                settings.panels.scene.visible = false;
                settings.panels.inspector.visible = false;
                let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
                    .expect("the application builds");
                {
                    let document = app.tabs.active_mut();
                    let active = document.layout.active();
                    document
                        .layout
                        .leaf_mut(active)
                        .expect("the active leaf exists")
                        .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
                    let (render, _, _, _) = document.render_place.page_parts();
                    render.samples = 4;
                    render.bounces = 4;
                    render.denoise = false;
                    render.global_light = false;
                }
                (ctx, app, camera, screen)
            };
            // The base launch-size shots carry every state (idle, running, done, hidden, outdated,
            // clear); the minimum window and 200 % scale get the layout/control states.
            for (layout_name, screen, scale, full) in [
                ("", egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW), 100_u32, true),
                ("-640x480", egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0)), 100, false),
                ("-scale200", egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW), 200, false),
            ] {
                let (ctx, mut app, camera, screen) = build(layout_name.trim_start_matches('-'), screen, scale);
                let _ = settle(&mut app, &ctx, &render_state, screen);
                let write = |app: &mut App, state: &str, directory: &Path, screen: egui::Rect| {
                    let jobs = settle(app, &ctx, &render_state, screen);
                    let ppp = ctx.pixels_per_point();
                    let shot_size = [
                        (screen.width() * ppp).round().max(1.0) as u32,
                        (screen.height() * ppp).round().max(1.0) as u32,
                    ];
                    let rgba = paint(&render_state, &jobs, shot_size, ppp).expect("the camera view paints");
                    let name = format!("camera-fast-render-{state}{layout_name}-{theme_name}-{lang_name}.png");
                    let path = directory.join(&name);
                    testkit::write_png(&path, shot_size[0], shot_size[1], &rgba).expect("the picture is written");
                    let picture = Picture { width: shot_size[0], height: shot_size[1], rgba };
                    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
                    println!("{} is in {}", name, path.display());
                };
                assert!(app.tabs.active().render_overlay_rect().is_none(), "idle draws no text strip");
                assert!(
                    app_control(
                        &mut app,
                        &ctx,
                        &render_state,
                        screen,
                        role,
                        ui::Message::RenderOverlayQuick.text(lang),
                    )
                    .is_some(),
                    "the quick-render camera badge is an accessible button"
                );
                assert!(
                    crate::scene_gizmo::camera_render_frame(
                        app.tabs.active().scene_rect().expect("a scene rect"),
                        CameraSize::new(4500, 3000).expect("a 3:2 film"),
                    )
                    .is_some(),
                    "the U213 dashed frame stays"
                );
                write(&mut app, "idle", &directory, screen);

                if !full {
                    // Placeholder running and out-of-date states for the narrow/200 % layout shots.
                    app.tabs.active_mut().hold_test_render_overlay();
                    let _ = settle(&mut app, &ctx, &render_state, screen);
                    assert!(app.tabs.active().render_overlay.place().overlay_is_running());
                    write(&mut app, "running", &directory, screen);
                    let rename = serde_json::to_value(engine::NodeRename { node: camera, name: "Camera B".to_owned() })
                        .expect("rename params");
                    app.tabs
                        .active_mut()
                        .session
                        .dispatch(engine::node_cmds::NODE_RENAME_ID, &rename)
                        .expect("the camera renames");
                    let _ = settle(&mut app, &ctx, &render_state, screen);
                    assert!(app.tabs.active().render_overlay.is_outdated(), "a document edit marks it out of date");
                    write(&mut app, "outdated", &directory, screen);
                    app.tabs.active_mut().clear_render_overlay_with(Some(&render_state));
                    app.tabs.active_mut().release_target();
                    drop(app);
                    continue;
                }

                click_control(&mut app, &ctx, &render_state, screen, ui::Message::RenderOverlayQuick.text(lang));
                let deadline = Instant::now() + Duration::from_secs(15);
                let mut finished = false;
                while Instant::now() <= deadline {
                    let _ = settle(&mut app, &ctx, &render_state, screen);
                    let document = app.tabs.active();
                    if document.render_overlay.error().is_some() {
                        break;
                    }
                    if let Some(run) = document.render_overlay.place().overlay_run()
                        && !document.render_overlay.place().overlay_is_running()
                        && run.done >= 4
                    {
                        finished = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                {
                    let document = app.tabs.active();
                    assert!(
                        document.render_overlay.error().is_none(),
                        "the overlay preview ran: {:?}",
                        document.render_overlay.error()
                    );
                    assert!(
                        finished,
                        "the overlay preview accumulated to its chosen 4 samples: run={:?} outdated={} running={}",
                        document.render_overlay.place().overlay_run(),
                        document.render_overlay.is_outdated(),
                        document.render_overlay.place().overlay_is_running()
                    );
                    let picture = document.render_overlay.place().picture().expect("the overlay drew a picture");
                    let aspect = picture.width as f64 / picture.height.max(1) as f64;
                    assert!(
                        (aspect - 1.5).abs() <= 0.01,
                        "the overlay plate keeps the camera's 3:2 film aspect: {}x{} ({aspect})",
                        picture.width,
                        picture.height
                    );
                    assert_eq!(document.render_overlay.plate_badge(), Some(crate::render_overlay::PlateBadge::Ready));
                }
                write(&mut app, "done", &directory, screen);

                click_control(&mut app, &ctx, &render_state, screen, ui::Message::RenderOverlayHide.text(lang));
                let _ = settle(&mut app, &ctx, &render_state, screen);
                assert!(!app.tabs.active().render_overlay.is_visible(), "Hide hides the plate");
                write(&mut app, "hidden", &directory, screen);

                click_control(&mut app, &ctx, &render_state, screen, ui::Message::RenderOverlayShow.text(lang));
                let _ = settle(&mut app, &ctx, &render_state, screen);
                assert!(app.tabs.active().render_overlay.is_visible(), "Show returns the plate");

                // A document change from another surface marks the kept plate out of date.
                let rename = serde_json::to_value(engine::NodeRename { node: camera, name: "Camera B".to_owned() })
                    .expect("rename params");
                app.tabs
                    .active_mut()
                    .session
                    .dispatch(engine::node_cmds::NODE_RENAME_ID, &rename)
                    .expect("the camera renames");
                let _ = settle(&mut app, &ctx, &render_state, screen);
                assert!(app.tabs.active().render_overlay.is_outdated(), "a document edit marks the plate out of date");
                write(&mut app, "outdated", &directory, screen);

                click_control(&mut app, &ctx, &render_state, screen, ui::Message::RenderOverlayClear.text(lang));
                let _ = settle(&mut app, &ctx, &render_state, screen);
                assert!(!app.tabs.active().render_overlay.is_active(), "Clear render drops the overlay");
                write(&mut app, "clear", &directory, screen);

                // Pinned mode keeps a compact lock indicator beside the camera glyph on the badge.
                app.tabs
                    .active_mut()
                    .apply_view_camera_request(ui::ViewCameraRequest::LookFrom { camera, pinned: true });
                let _ = settle(&mut app, &ctx, &render_state, screen);
                assert!(!app.tabs.active().quick_render_rects().is_empty(), "the pinned badge draws");
                write(&mut app, "pinned", &directory, screen);
                app.tabs
                    .active_mut()
                    .apply_view_camera_request(ui::ViewCameraRequest::LookFrom { camera, pinned: false });

                // Running state, drawn from the placeholder used by the raw frame tests.
                app.tabs.active_mut().hold_test_render_overlay();
                let _ = settle(&mut app, &ctx, &render_state, screen);
                assert!(app.tabs.active().render_overlay.place().overlay_is_running());
                write(&mut app, "running", &directory, screen);
                app.tabs.active_mut().clear_render_overlay_with(Some(&render_state));
                app.tabs.active_mut().release_target();
                drop(app);
            }
        }
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/camera-focus-{dark,light}.png"]
fn the_camera_focus_overlay_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    use geom::{DQuat, DVec3};
    use model::{CameraProjection, CameraSize, Placement};

    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("camera-focus-workspace-{name}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let root = session.project().root().id();
        let target = [testkit::millimetres(450), testkit::millimetres(100), testkit::millimetres(400)];
        let create = serde_json::to_value(engine::CameraCreate {
            parent: root,
            name: "Camera".to_owned(),
            placement: Placement::new(DVec3::new(450.0, 900.0, 1_000.0), DQuat::IDENTITY).expect("placement"),
            projection: CameraProjection::DEFAULT,
            look_at: Some(target),
        })
        .expect("camera parameters");
        let camera = session
            .dispatch(engine::scene_cmds::CAMERA_CREATE_ID, &create)
            .expect("the camera is created")
            .created_id()
            .expect("a camera id");
        let lens = model::CameraLens::with_sensor_height(
            testkit::millimetres(45),
            testkit::millimetres(1_000),
            testkit::millimetres(24),
        )
        .expect("a lens");
        session
            .dispatch(
                engine::scene_cmds::CAMERA_LENS_SET_ID,
                &serde_json::to_value(engine::CameraLensSet { camera, lens }).expect("lens parameters"),
            )
            .expect("the lens is set");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.panel_opacity = 0;
        let mut app =
            App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the app builds");
        app.tabs.active_mut().editor.select_nodes(vec![camera]);
        let active = app.tabs.active_mut().layout.active();
        app.tabs
            .active_mut()
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        // Open the Lens section so the U238 focus-under-cursor button and hint are in the shot.
        let mut output = run_frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        if let Some((rect, _)) =
            crate::test_support::drawn_text_rects(&output.shapes).into_iter().find(|(_, text)| text == "Lens")
        {
            let at = rect.center();
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = run_frame_output(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(at)]);
            let _ = run_frame_output(&mut app, &ctx, &render_state, screen, vec![press(true)]);
            let _ = run_frame_output(&mut app, &ctx, &render_state, screen, vec![press(false)]);
            output = run_frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        }
        let words = crate::test_support::drawn_text(&output.shapes);
        assert!(
            words.iter().any(|text| text == ui::Message::FocusCursor.text(text::Lang::En)),
            "the camera card draws the focus-under-cursor button: {words:?}"
        );
        assert!(
            words.iter().any(|text| text == ui::Message::FocusCursorHint.text(text::Lang::En)),
            "the camera card draws the focus-under-cursor hint: {words:?}"
        );
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the camera view paints");
        let path = directory.join(format!("camera-focus-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        assert!(
            crate::scene_gizmo::camera_render_frame(
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 840.0)),
                CameraSize::new(1920, 1080).expect("high definition")
            )
            .is_some(),
            "the film frame exists beside the focus overlay"
        );
        println!("the camera focus overlay is in {}", path.display());

        // X173: the look-through marker stays when selection clears or another node is selected.
        app.tabs.active_mut().editor.select_nodes(Vec::new());
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let output = run_frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        let words = crate::test_support::drawn_text(&output.shapes);
        assert!(
            words.iter().any(|text| text.starts_with("Focus ")),
            "an unselected look-through camera keeps its focus marker: {words:?}"
        );
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the unselected camera view paints");
        let unselected = directory.join(format!("camera-focus-unselected-{name}.png"));
        testkit::write_png(&unselected, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the unselected camera view is in {}", unselected.display());
        let other = app
            .tabs
            .active()
            .session
            .project()
            .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Panel))
            .into_iter()
            .next()
            .expect("the sample scene has another node");
        app.tabs.active_mut().editor.select_nodes(vec![other]);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let output = run_frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        let words = crate::test_support::drawn_text(&output.shapes);
        assert!(
            words.iter().any(|text| text.starts_with("Focus ")),
            "selecting another node keeps the look-through focus marker: {words:?}"
        );
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the other-node camera view paints");
        let other_node = directory.join(format!("camera-focus-other-node-{name}.png"));
        testkit::write_png(&other_node, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        println!("the other-node camera view is in {}", other_node.display());
    }
}

/// Draws the camera aim cube and focus ring after live drags in both themes (the U238 ring stays
/// at the picked point after release), then leaves the camera view for the free view to show the
/// selected camera figure and halo remain (U235).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/camera-aim-{drag,ring,free}-{dark,light}.png"]
fn the_camera_aim_drag_and_post_release_camera_are_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    use geom::{DQuat, DVec3};
    use model::{CameraProjection, Placement};

    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("camera-aim-workspace-{name}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let root = session.project().root().id();
        let target = [testkit::millimetres(450), testkit::millimetres(100), testkit::millimetres(400)];
        let create = serde_json::to_value(engine::CameraCreate {
            parent: root,
            name: "Camera".to_owned(),
            placement: Placement::new(DVec3::new(450.0, 900.0, 1_000.0), DQuat::IDENTITY).expect("placement"),
            projection: CameraProjection::DEFAULT,
            look_at: Some(target),
        })
        .expect("camera parameters");
        let camera = session
            .dispatch(engine::scene_cmds::CAMERA_CREATE_ID, &create)
            .expect("the camera is created")
            .created_id()
            .expect("a camera id");
        let lens = model::CameraLens::with_sensor_height(
            testkit::millimetres(45),
            testkit::millimetres(1_000),
            testkit::millimetres(24),
        )
        .expect("a lens");
        session
            .dispatch(
                engine::scene_cmds::CAMERA_LENS_SET_ID,
                &serde_json::to_value(engine::CameraLensSet { camera, lens }).expect("lens parameters"),
            )
            .expect("the lens is set");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.panel_opacity = 0;
        let mut app =
            App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the app builds");
        app.tabs.active_mut().editor.select_nodes(vec![camera]);
        let active = app.tabs.active_mut().layout.active();
        app.tabs
            .active_mut()
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let centre = app.tabs.active().scene_rect().expect("a scene rectangle").center();
        let press = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let shot = |jobs: &[egui::ClippedPrimitive], kind: &str| {
            let rgba = paint(&render_state, jobs, size, pixels_per_point).expect("the camera aim paints");
            let path = directory.join(format!("camera-aim-{kind}-{name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the camera aim shot is in {}", path.display());
        };
        // Drag the aim cube toward the panel so the new aim ray catches its focus, then paint the
        // settled camera view.
        let moved = centre + egui::vec2(24.0, 64.0);
        let focus_before_aim = app.tabs.active().session.project().camera(camera).expect("camera").lens().focus();
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(centre)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![press(centre, true)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(moved)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![press(moved, false)]);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        assert_eq!(
            app.tabs.active().layout.active_camera_mode(),
            crate::view_layout::CameraMode::Authored(camera),
            "the aim drag keeps the authored camera view"
        );
        assert_ne!(
            app.tabs.active().session.project().camera(camera).expect("camera").lens().focus(),
            focus_before_aim,
            "the aim drag caught the surface under the reticle"
        );
        shot(&jobs, "drag");
        // Drag the U232 focus ring onto a solid panel so the picked focus visibly changes.
        let ring = centre + egui::vec2(0.0, 30.0);
        let focus_before = app.tabs.active().session.project().camera(camera).expect("camera").lens().focus();
        let panel_at = {
            let document = app.tabs.active();
            let project = document.session.project();
            let panel = project
                .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Panel))
                .into_iter()
                .next()
                .expect("the sample scene has a panel");
            let (min, max) = project.bounds_world(panel).expect("the panel has a world box");
            let scene_camera = crate::scene_build::camera_by_id(project, camera).expect("the camera");
            let rect = document.scene_rect().expect("a scene rectangle");
            crate::gizmo_math::screen_point(scene_camera, rect, (min + max) * 0.5).expect("the panel is on screen")
        };
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(ring)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![press(ring, true)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(panel_at)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![press(panel_at, false)]);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        assert_ne!(
            app.tabs.active().session.project().camera(camera).expect("camera").lens().focus(),
            focus_before,
            "the ring picked the panel's focus"
        );
        assert_eq!(
            app.tabs.active().focus_gizmo.target_pointer(),
            Some(panel_at),
            "the ring stays at the picked screen point after release (U238)"
        );
        shot(&jobs, "ring");
        // Leave for the free view: the selected camera figure and halo remain after the drags.
        app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        assert_eq!(app.tabs.active().editor.selected_nodes(), &[camera]);
        shot(&jobs, "free");
        app.tabs.active_mut().release_target();
    }
}

/// Draws the free-view selected-camera aim marker, a live free-view cube drag and the camera
/// look-through view with its single U235 overlay in both themes (U236).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/camera-free-aim-{marker,drag,camera}-{dark,light}.png"]
fn the_free_view_camera_aim_marker_and_drag_are_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    use geom::{DQuat, DVec3};
    use model::{CameraProjection, Placement};

    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("camera-free-aim-workspace-{name}.json"));
        let mut session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let root = session.project().root().id();
        let target = [testkit::millimetres(450), testkit::millimetres(100), testkit::millimetres(400)];
        let create = serde_json::to_value(engine::CameraCreate {
            parent: root,
            name: "Camera".to_owned(),
            placement: Placement::new(DVec3::new(450.0, 900.0, 1_000.0), DQuat::IDENTITY).expect("placement"),
            projection: CameraProjection::DEFAULT,
            look_at: Some(target),
        })
        .expect("camera parameters");
        let camera = session
            .dispatch(engine::scene_cmds::CAMERA_CREATE_ID, &create)
            .expect("the camera is created")
            .created_id()
            .expect("a camera id");
        let lens = model::CameraLens::with_sensor_height(
            testkit::millimetres(45),
            testkit::millimetres(1_000),
            testkit::millimetres(24),
        )
        .expect("a lens");
        session
            .dispatch(
                engine::scene_cmds::CAMERA_LENS_SET_ID,
                &serde_json::to_value(engine::CameraLensSet { camera, lens }).expect("lens parameters"),
            )
            .expect("the lens is set");
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.panel_opacity = 0;
        let mut app =
            App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the app builds");
        app.tabs.active_mut().editor.select_nodes(vec![camera]);
        app.tabs.active_mut().apply_view_camera_request(ui::ViewCameraRequest::Free);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let cube = {
            let document = app.tabs.active();
            let project = document.session.project();
            let authored = crate::scene_build::camera_by_id(project, camera).expect("the camera");
            let aim = authored.eye() + authored.forward() * authored.focus();
            let rect = document.scene_rect().expect("a scene rectangle");
            crate::gizmo_math::screen_point(document.camera(), rect, aim).expect("the aim cube projects")
        };
        let press = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let shot = |jobs: &[egui::ClippedPrimitive], kind: &str| {
            let rgba = paint(&render_state, jobs, size, pixels_per_point).expect("the free aim paints");
            let path = directory.join(format!("camera-free-aim-{kind}-{name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            println!("the free-view camera aim shot is in {}", path.display());
        };
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        shot(&jobs, "marker");
        // U242: clearing selection or selecting another node hides the free-view marker too.
        app.tabs.active_mut().editor.select_nodes(Vec::new());
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let output = run_frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        let words = crate::test_support::drawn_text(&output.shapes);
        assert!(
            !words.iter().any(|text| text.starts_with("Focus ")),
            "an unselected free view paints no focus marker: {words:?}"
        );
        shot(&jobs, "unselected");
        let other = app
            .tabs
            .active()
            .session
            .project()
            .query(&model::NodeQuery::any().with_kind(model::StructuralKind::Panel))
            .into_iter()
            .next()
            .expect("the sample scene has another node");
        app.tabs.active_mut().editor.select_nodes(vec![other]);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let output = run_frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
        let words = crate::test_support::drawn_text(&output.shapes);
        assert!(
            !words.iter().any(|text| text.starts_with("Focus ")),
            "selecting another node hides the free-view focus marker: {words:?}"
        );
        shot(&jobs, "other-node");
        app.tabs.active_mut().editor.select_nodes(vec![camera]);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        // Drag the free-view aim cube to turn the selected camera and catch the aimed surface.
        let moved = cube + egui::vec2(24.0, 0.0);
        let before_forward = crate::scene_build::camera_by_id(app.tabs.active().session.project(), camera)
            .expect("the camera")
            .forward();
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(cube)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![press(cube, true)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(moved)]);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, vec![press(moved, false)]);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let after_forward = crate::scene_build::camera_by_id(app.tabs.active().session.project(), camera)
            .expect("the camera")
            .forward();
        assert!(
            (after_forward - before_forward).length() > 1.0e-3,
            "dragging the free-view aim cube turned the selected camera"
        );
        assert_eq!(
            app.tabs.active().layout.active_camera_mode(),
            crate::view_layout::CameraMode::Free,
            "the free-view drag does not enter the camera view"
        );
        assert_eq!(app.tabs.active().editor.selected_nodes(), &[camera]);
        let document = app.tabs.active();
        let authored = crate::scene_build::camera_by_id(document.session.project(), camera).expect("the camera");
        let cube_world = authored.eye() + authored.forward() * authored.focus();
        let rect = document.scene_rect().expect("the settled frame gives a scene rectangle");
        let projected = crate::gizmo_math::screen_point(document.camera(), rect, cube_world)
            .expect("the dragged aim cube projects");
        assert!(
            projected.distance(moved) < 0.5,
            "the dragged aim cube stays under the cursor at {moved:?}, got {projected:?}"
        );
        shot(&jobs, "drag");
        // Look through the same camera: its existing U235 overlay is drawn once, without the free marker.
        let active = app.tabs.active_mut().layout.active();
        app.tabs
            .active_mut()
            .layout
            .leaf_mut(active)
            .expect("the active leaf exists")
            .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        shot(&jobs, "camera");
        app.tabs.active_mut().release_target();
    }
}

/// Draws an object carry over a host face with the contact attachment previewed: the host face is
/// highlighted live, the ghost shows the landing, the step sentence names the drop, and the ribbon
/// shows the Furniture tab's contact cells (U214, ADR 0378).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/contact-carry.png"]
fn the_contact_carry_highlights_the_host_face_offscreen() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let ctx = egui::Context::default();
    let workspace = testkit::scratch_dir("ui-shots").join("contact-carry-workspace.json");
    let root = model::Container::new(model::Id::new(1).expect("root"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let root = project.root().id();
    let host = project
        .add_object(
            root,
            "Worktop",
            model::Placement::IDENTITY,
            model::Geometry::mesh(testkit::cube_mesh(testkit::millimetres(200))),
        )
        .expect("a host object");
    let item_place = model::Placement::new(geom::DVec3::new(-300.0, -260.0, 150.0), geom::DQuat::IDENTITY)
        .expect("an item placement");
    let item = project
        .add_object(root, "Handle", item_place, model::Geometry::mesh(testkit::cube_mesh(testkit::millimetres(40))))
        .expect("an item object");
    let plane = model::ContactPlane::new(
        model::ContactPlaneId::new(1).expect("plane id"),
        [units::Length::ZERO, units::Length::ZERO, units::Length::from_millimetres(-20).expect("-20")],
        -geom::DVec3::Z,
    )
    .expect("the item's contact plane");
    project.add_contact_plane(item, plane).expect("set the contact plane");
    project
        .add_contact_plane(
            host,
            model::ContactPlane::new(
                model::ContactPlaneId::new(1).expect("plane id"),
                [units::Length::ZERO, units::Length::ZERO, units::Length::from_millimetres(100).expect("100")],
                geom::DVec3::Z,
            )
            .expect("the host's contact plane"),
        )
        .expect("set the host contact plane");
    let session = engine::Session::with_directory(project, testkit::sample_catalog())
        .with_contact(crate::scene_build::contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine());
    let mut settings = Settings::default();
    settings.appearance.theme = ThemeChoice::Dark;
    settings.panels.scene = PanelState { visible: false, expanded: false };
    settings.panels.inspector = PanelState { visible: false, expanded: false };
    let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the shell");
    if let Some(tab) = ui::toolbars::spec::tab("furniture") {
        app.tabs.active_mut().editor.set_ribbon_tab(tab);
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    let _ = settle(&mut app, &ctx, &render_state, screen);
    app.tabs.active_mut().frame_all();
    let _ = settle(&mut app, &ctx, &render_state, screen);
    app.tabs.active_mut().editor.select_node(Some(item));
    app.shell.mode = ui::TransformMode::Object;
    let _ = settle(&mut app, &ctx, &render_state, screen);

    let (item_at, host_at) = {
        let document = app.tabs.active();
        let project = document.session.project();
        let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
        let camera = document.camera();
        let world = project.world_placement(item).expect("the item's world frame");
        let (min, max) = project.bounds_local(item).expect("the item's box");
        let item_at = crate::gizmo_math::screen_point(camera, rect, world.transform_point((min + max) * 0.5))
            .expect("the item is on screen");
        let host_world = project.world_placement(host).expect("the host's world frame");
        let (min, max) = project.bounds_local(host).expect("the host's box");
        let mut host_at = None;
        'search: for ix in 1..=5 {
            for iy in 1..=5 {
                let a = f64::from(ix) / 6.0;
                let b = f64::from(iy) / 6.0;
                let local = geom::DVec3::new(min.x + (max.x - min.x) * a, min.y + (max.y - min.y) * b, max.z);
                let Some(at) = crate::gizmo_math::screen_point(camera, rect, host_world.transform_point(local)) else {
                    continue;
                };
                if !rect.contains(at) {
                    continue;
                }
                let ray = crate::gizmo_math::ray_to(at, rect, camera);
                if let Some(probe) = crate::gizmo_math::surface_under(
                    project,
                    document.session.contact(),
                    ray.origin(),
                    ray.direction(),
                    model::Sight::none(),
                ) && probe.hit.id == host
                {
                    host_at = Some(at);
                    break 'search;
                }
            }
        }
        (item_at, host_at.expect("a visible host top-face point"))
    };
    let click = |pointer: egui::Pos2, pressed: bool| egui::Event::PointerButton {
        pos: pointer,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let frames = vec![
        vec![egui::Event::PointerMoved(item_at)],
        vec![egui::Event::PointerMoved(item_at), click(item_at, true), click(item_at, false)],
        vec![egui::Event::PointerMoved(host_at)],
        vec![egui::Event::PointerMoved(host_at)],
        vec![egui::Event::PointerMoved(host_at)],
    ];
    let mut jobs = Vec::new();
    for events in frames {
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            app.frame(ui);
        });
        let mut delta = std::mem::take(&mut output.textures_delta);
        {
            let mut renderer = render_state.renderer.write();
            for (id, images) in &delta.set {
                for image in images {
                    renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                }
            }
            for id in &delta.free {
                renderer.free_texture(id);
            }
        }
        delta.clear();
        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
    }
    assert!(
        app.tabs.active().translate_gizmo.contact_face().is_some(),
        "the carry previews a host face under the pointer"
    );
    let pixels_per_point = ctx.pixels_per_point();
    let size =
        [(WINDOW.x * pixels_per_point).round().max(1.0) as u32, (WINDOW.y * pixels_per_point).round().max(1.0) as u32];
    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the frame paints");
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let path = directory.join("contact-carry.png");
    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
    app.tabs.active_mut().release_target();
    let picture = Picture { width: size[0], height: size[1], rgba };
    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
    println!("the contact carry is in {}", path.display());
}

/// Draws the shared Contact planes panel and the quiet depth-tested plane overlay in both themes:
/// the selected block carries a visible top plane and a hidden bottom plane, the inspector lists
/// them with the highlight switch, and the status bar names the plane behind the body (U216).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/contact-planes-{dark,light}.png"]
fn the_contact_planes_panel_and_highlight_are_quiet_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("contact-planes-workspace-{name}.json"));
        let root =
            model::Container::new(model::Id::new(1).expect("root"), "Root", model::Placement::IDENTITY, Vec::new());
        let mut project = model::Project::new(root).expect("an empty project");
        let root = project.root().id();
        let block = project
            .add_object(
                root,
                "Worktop",
                model::Placement::IDENTITY,
                model::Geometry::mesh(testkit::cube_mesh(testkit::millimetres(200))),
            )
            .expect("a block");
        let mm = |value: i64| units::Length::from_millimetres(value).expect("millimetres");
        for (id, z, normal) in [(1, 100, geom::DVec3::Z), (2, -100, -geom::DVec3::Z)] {
            project
                .add_contact_plane(
                    block,
                    model::ContactPlane::new(
                        model::ContactPlaneId::new(id).expect("plane id"),
                        [units::Length::ZERO, units::Length::ZERO, mm(z)],
                        normal,
                    )
                    .expect("a contact plane"),
                )
                .expect("add the plane");
        }
        let session = engine::Session::with_directory(project, testkit::sample_catalog())
            .with_contact(crate::scene_build::contact_engine())
            .with_shapes(crate::contact_shapes::contact_shapes_engine());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.scene = PanelState { visible: false, expanded: false };
        settings.panels.inspector = PanelState { visible: true, expanded: true };
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the shell");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().frame_all();
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().editor.select_node(Some(block));
        let _ = settle(&mut app, &ctx, &render_state, screen);

        // Open the Contact planes section through the real frame.
        let mut seen: std::collections::HashMap<egui::accesskit::NodeId, egui::accesskit::Node> =
            std::collections::HashMap::new();
        let mut opened = false;
        for _ in 0..16 {
            let output = frame_output(&mut app, &ctx, &render_state, screen, Vec::new());
            if let Some(update) = output.platform_output.accesskit_update.as_ref() {
                for (id, node) in &update.nodes {
                    seen.insert(*id, node.clone());
                }
            }
            if opened {
                break;
            }
            let at = seen.values().find_map(|node| {
                if node.role() != egui::accesskit::Role::DisclosureTriangle
                    || node.is_expanded() != Some(false)
                    || node.label() != Some("Contact planes")
                {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            });
            let Some(at) = at else { break };
            opened = true;
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
                let _ = frame_output(&mut app, &ctx, &render_state, screen, events);
            }
        }
        assert!(opened, "the Contact planes section was opened");
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the contact panel paints");
        let path = directory.join(format!("contact-planes-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };

        if variant == ThemeChoice::Dark {
            let revision = app.tabs.active().session.project().revision();
            app.tabs.active_mut().editor.set_contact_highlight(false);
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the plain scene paints");
            let off_path = directory.join("contact-planes-dark-off.png");
            testkit::write_png(&off_path, size[0], size[1], &rgba).expect("the off picture is written");
            let off = Picture { width: size[0], height: size[1], rgba };
            assert!(picture.differing_pixels(&off) > 500, "turning the highlight off reaches the viewport pixels");
            assert_eq!(app.tabs.active().session.project().revision(), revision, "the switch is view state");
        }
        app.tabs.active_mut().release_target();
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the contact planes are in {}", path.display());
    }
}

/// Draws a carried cube over a host with two target contact planes in both themes: the active pair
/// and the other candidate are depth-tested outlines, the status bar names the chosen body and
/// plane, and the view cluster carries the `Consider contact planes` switch (U217).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/contact-mate-{dark,light}.png"]
fn the_contact_mate_candidates_are_depth_tested_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    for (name, variant) in [("dark", ThemeChoice::Dark), ("light", ThemeChoice::Light)] {
        let ctx = egui::Context::default();
        let workspace = testkit::scratch_dir("ui-shots").join(format!("contact-mate-workspace-{name}.json"));
        let root =
            model::Container::new(model::Id::new(1).expect("root"), "Root", model::Placement::IDENTITY, Vec::new());
        let mut project = model::Project::new(root).expect("an empty project");
        let root = project.root().id();
        let host = project
            .add_object(
                root,
                "Worktop",
                model::Placement::IDENTITY,
                model::Geometry::mesh(testkit::cube_mesh(testkit::millimetres(200))),
            )
            .expect("a host object");
        let item_place = model::Placement::new(geom::DVec3::new(-300.0, -260.0, 150.0), geom::DQuat::IDENTITY)
            .expect("an item placement");
        let item = project
            .add_object(root, "Cube", item_place, model::Geometry::mesh(testkit::cube_mesh(testkit::millimetres(40))))
            .expect("an item object");
        let mm = units::Length::from_millimetres;
        let plane = model::ContactPlane::new(
            model::ContactPlaneId::new(1).expect("plane id"),
            [units::Length::ZERO, units::Length::ZERO, mm(-20).expect("-20")],
            -geom::DVec3::Z,
        )
        .expect("the item's contact plane");
        project.add_contact_plane(item, plane).expect("set the contact plane");
        for (id, origin, normal) in [
            (1, [units::Length::ZERO, units::Length::ZERO, mm(100).expect("100")], geom::DVec3::Z),
            (2, [mm(100).expect("100"), units::Length::ZERO, units::Length::ZERO], geom::DVec3::X),
        ] {
            project
                .add_contact_plane(
                    host,
                    model::ContactPlane::new(model::ContactPlaneId::new(id).expect("plane id"), origin, normal)
                        .expect("a host contact plane"),
                )
                .expect("set the host contact plane");
        }
        let session = engine::Session::with_directory(project, testkit::sample_catalog())
            .with_contact(crate::scene_build::contact_engine())
            .with_shapes(crate::contact_shapes::contact_shapes_engine());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.panels.scene = PanelState { visible: false, expanded: false };
        settings.panels.inspector = PanelState { visible: false, expanded: false };
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the shell");
        if let Some(tab) = ui::toolbars::spec::tab("furniture") {
            app.tabs.active_mut().editor.set_ribbon_tab(tab);
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().frame_all();
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().editor.select_node(Some(item));
        app.shell.mode = ui::TransformMode::Object;
        let _ = settle(&mut app, &ctx, &render_state, screen);

        let (item_at, hover_at) = {
            let document = app.tabs.active();
            let project = document.session.project();
            let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
            let camera = document.camera();
            let world = project.world_placement(item).expect("the item's world frame");
            let (min, max) = project.bounds_local(item).expect("the item's box");
            let item_at = crate::gizmo_math::screen_point(camera, rect, world.transform_point((min + max) * 0.5))
                .expect("the item is on screen");
            let start_world = project.world_placement(item).expect("item world");
            let mut hover_at = None;
            let mut y = rect.top() + 170.0;
            while y < rect.bottom() - 160.0 && hover_at.is_none() {
                let mut x = rect.left() + 340.0;
                while x < rect.right() - 340.0 && hover_at.is_none() {
                    let pointer = egui::pos2(x, y);
                    let candidates = crate::contact_mate::collect_candidates(
                        project,
                        camera,
                        rect,
                        pointer,
                        item,
                        None,
                        None,
                        start_world,
                    );
                    let mut planes: Vec<_> =
                        candidates.iter().map(|candidate| (candidate.host, candidate.target_plane)).collect();
                    planes.sort();
                    planes.dedup();
                    if planes.len() >= 2 {
                        hover_at = Some(pointer);
                    }
                    x += 12.0;
                }
                y += 12.0;
            }
            (item_at, hover_at.expect("a pointer place with two host plane candidates"))
        };
        let click = |pointer: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos: pointer,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let frames = vec![
            vec![egui::Event::PointerMoved(item_at)],
            vec![egui::Event::PointerMoved(item_at), click(item_at, true), click(item_at, false)],
            vec![egui::Event::PointerMoved(hover_at)],
            vec![egui::Event::PointerMoved(hover_at)],
            vec![egui::Event::PointerMoved(hover_at)],
        ];
        let mut jobs = Vec::new();
        for events in frames {
            let mut output =
                ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    app.frame(ui);
                });
            let mut delta = std::mem::take(&mut output.textures_delta);
            {
                let mut renderer = render_state.renderer.write();
                for (id, images) in &delta.set {
                    for image in images {
                        renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                    }
                }
                for id in &delta.free {
                    renderer.free_texture(id);
                }
            }
            delta.clear();
            jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        }
        assert!(
            app.tabs.active().translate_gizmo.contact_keys().len() >= 2,
            "the shot shows the chosen pair and another candidate"
        );
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the contact mate paints");
        let path = directory.join(format!("contact-mate-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the contact mate candidate shot is in {}", path.display());

        // The explicit mate sequence on the same scene: cancel the carry, arm Mate by contact with
        // the source plane chosen and hover the target so the ghost, source and target planes show.
        app.tabs.active_mut().translate_gizmo.cancel();
        app.tabs.active_mut().editor.arm_contact_mate(item);
        app.tabs.active_mut().editor.set_contact_mate_source(item, model::ContactPlaneId::new(1).expect("plane"));
        let frames = vec![
            vec![egui::Event::PointerMoved(hover_at)],
            vec![egui::Event::PointerMoved(hover_at)],
            vec![egui::Event::PointerMoved(hover_at)],
        ];
        let mut jobs = Vec::new();
        for events in frames {
            let mut output =
                ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    app.frame(ui);
                });
            let mut delta = std::mem::take(&mut output.textures_delta);
            {
                let mut renderer = render_state.renderer.write();
                for (id, images) in &delta.set {
                    for image in images {
                        renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                    }
                }
                for id in &delta.free {
                    renderer.free_texture(id);
                }
            }
            delta.clear();
            jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        }
        let explicit_overlays = app.tabs.active().contact_gizmo.overlay_specs().to_vec();
        assert!(
            explicit_overlays.iter().any(|(_, _, style)| *style == crate::contact_gizmo::PlaneOverlayStyle::Source),
            "the explicit mate previews its source plane: {explicit_overlays:?}"
        );
        assert!(
            explicit_overlays.iter().any(|(_, _, style)| *style == crate::contact_gizmo::PlaneOverlayStyle::Active),
            "and its active target plane: {explicit_overlays:?}"
        );
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the explicit mate paints");
        let path = directory.join(format!("contact-mate-explicit-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the explicit picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the explicit mate shot is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/chat-{dark,light}.png"]
fn the_chat_dialogue_blocks_are_painted_offscreen_in_both_themes() {
    // J41, U246, U247: Person, Agent, Tool, Note and a bounded expanded reasoning block are
    // visibly distinct with role captions and gaps, and the framed input zone with its handle,
    // field, hint and Send/Copy/Attach row stays visible in both themes.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("chat-workspace-{name}.json"));
        let session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        app.assistant_open = true;
        {
            let chat = app.chat_mut();
            chat.conversation.push(mcp::Speaker::Person, "Собери шкаф 800 × 400 × 1800");
            let reasoning = ["Шаг 1: проверил зазор двери.", "Шаг 2: полка 764 мм влезает."].join("\n");
            chat.conversation.push(mcp::Speaker::Reasoning, reasoning);
            chat.expand_reasoning_for_test(1);
            chat.conversation.push(mcp::Speaker::Agent, "Готово: корпус собран, полка по центру.");
            chat.conversation.push(mcp::Speaker::Tool, "· command_batch · panel.create");
            chat.conversation.push(mcp::Speaker::Note, "одна запись истории");
            chat.conversation.push(
                mcp::Speaker::Error,
                "`https://api.example.com/v1` sent nothing for 180 s; the local idle timeout stopped the answer",
            );
            chat.input = "Добавь ещё одну полку\nна высоте 900".to_owned();
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        // Give the conversation enough room to show every speaker at once: drag the assistant
        // window's top edge up 170 pt before the settled frame is painted.
        let _ = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let panel = ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("assistant_panel")))
            .expect("the assistant panel drew");
        let from = egui::pos2(panel.center().x, panel.top() + 2.0);
        drag_pointer(&mut app, &ctx, &render_state, screen, from, from + egui::vec2(0.0, -170.0));
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the chat paints");
        let path = directory.join(format!("chat-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the chat shot is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/chat-findings-{dark,light}.png"]
fn the_chat_findings_panel_is_painted_offscreen_in_both_themes() {
    // U243: the header button with severity counts opens a bounded scrollable list over a real
    // conversation; the chat bodies and the pinned input stay readable in both themes.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    let node = model::Id::new(2).expect("a node id");
    let mut findings = Vec::new();
    for _ in 0..100 {
        findings.push(engine::Finding {
            code: engine::Code::ConnectionLost,
            severity: engine::Severity::Error,
            nodes: vec![node, model::Id::new(999).expect("id")],
            message: text::Message::FindingConnectionLost,
            args: vec!["7".to_owned(), "8".to_owned()],
            suggested_commands: Vec::new(),
            objects: Vec::new(),
            location: None,
        });
    }
    for n in 0..15 {
        findings.push(engine::Finding {
            code: engine::Code::ShelfFit,
            severity: engine::Severity::Warning,
            nodes: vec![node, model::Id::new(1_000 + n).expect("id")],
            message: text::Message::FindingShelfWide,
            args: vec!["Shelf".to_owned(), "1".to_owned(), "600".to_owned()],
            suggested_commands: if n == 0 {
                vec![engine::SuggestedCommand {
                    command: "panel.resize".to_owned(),
                    params: serde_json::json!({"panel": node.get(), "size": {"length": 700000, "width": 599000}}),
                }]
            } else {
                Vec::new()
            },
            objects: Vec::new(),
            location: None,
        });
    }
    for n in 0..5 {
        findings.push(engine::Finding {
            code: engine::Code::EdgeBand,
            severity: engine::Severity::Warning,
            nodes: vec![node, model::Id::new(2_000 + n).expect("id")],
            message: text::Message::FindingEdgeMissing,
            args: vec!["Panel".to_owned(), "1".to_owned()],
            suggested_commands: Vec::new(),
            objects: Vec::new(),
            location: None,
        });
    }
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("chat-findings-workspace-{name}.json"));
        let session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let revision = session.project().revision().get();
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        app.assistant_open = true;
        {
            let chat = app.chat_mut();
            chat.conversation.push(mcp::Speaker::Person, "Проверь шкаф 800 × 400 × 1800");
            chat.conversation
                .push(mcp::Speaker::Agent, "Проверил корпус: полка не помещается в проём, снимите 1 мм с длины.");
            chat.set_findings_for_test(findings.clone(), revision);
            chat.open_findings_for_test();
            chat.input = "Сделай полку по проёму".to_owned();
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the chat findings paint");
        let path = directory.join(format!("chat-findings-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the chat findings shot is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/chat-small-{dark,light}.png"]
fn the_chat_input_zone_stays_visible_at_the_small_size_in_both_themes() {
    // U247: at a smaller window with a long checklist, consent card and attachments in Russian,
    // the bounded auxiliary block scrolls and the framed input zone stays pinned at the bottom in
    // both themes.
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let catalogue = catalog::default_catalogue().expect("the starter catalogue");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("chat-small-workspace-{name}.json"));
        let image = workspace.with_file_name("chat-small-plan.png");
        testkit::write_png(&image, 2, 2, &[0xcc; 16]).expect("the attachment fixture is written");
        let session = engine::Session::with_directory(testkit::sample_project(), catalogue.clone());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        settings.appearance.language = ui::settings::Language::Russian;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        app.assistant_open = true;
        {
            let chat = app.chat_mut();
            chat.conversation.push(mcp::Speaker::Person, "Проверь шкаф 800 × 400 × 1800");
            chat.conversation
                .push(mcp::Speaker::Agent, "Проверил корпус: полка не помещается в проём, снимите 1 мм с длины.");
            chat.set_checklist_for_test((0..24).map(|n| format!("пункт {n}: проверьте полку и зазор двери")).collect());
            chat.request_consent("https://example.invalid/v1".to_owned());
            chat.input = "Сделай полку по проёму".to_owned();
        }
        app.attach_chat_path(&image);
        app.attach_chat_path(&image);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = run_frame(&mut app, &ctx, &render_state, screen, Vec::new());
        let panel = ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("assistant_panel")))
            .expect("the assistant panel drew");
        let from = egui::pos2(panel.right() - 2.0, panel.bottom() - 2.0);
        drag_pointer(&mut app, &ctx, &render_state, screen, from, from + egui::vec2(-60.0, -100.0));
        let _ = settle(&mut app, &ctx, &render_state, screen);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the small chat paints");
        let path = directory.join(format!("chat-small-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the small chat shot is in {}", path.display());
    }
}

/// Draws the studio still life with its authored camera selected in the free viewport, in both
/// themes: the camera wireframe stays visible and takes the selection halo (U232).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/still-life-camera-{dark,light}.png"]
fn the_still_life_camera_selection_halo_is_painted_offscreen_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let scene_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("recipes")
        .join("studio")
        .join("studio-still-life.z3l");
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let workspace = testkit::scratch_dir("ui-shots").join(format!("still-life-camera-workspace-{name}.json"));
        let scene = project::SceneFile::read(&scene_path).expect("the still life reads");
        let project = scene.into_document();
        let camera = project.camera_ids().into_iter().next().expect("the still life camera");
        let session = engine::Session::with_directory(project, testkit::sample_catalog());
        let mut settings = Settings::default();
        settings.appearance.theme = variant;
        let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
            .expect("the application builds");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let _ = settle(&mut app, &ctx, &render_state, screen);
        app.tabs.active_mut().editor.select_nodes(vec![camera]);
        let jobs = settle(&mut app, &ctx, &render_state, screen);
        let pixels_per_point = ctx.pixels_per_point();
        let size = [
            (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
            (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the still life paints");
        let path = directory.join(format!("still-life-camera-{name}.png"));
        testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
        app.tabs.active_mut().release_target();
        let picture = Picture { width: size[0], height: size[1], rgba };
        assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
        println!("the still life camera shot is in {}", path.display());
    }
}

#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/chat-sessions-{dark,light}-{en,ru}.png and settings-saved-chats-*.png"]
fn the_saved_chats_list_and_settings_saved_chats_are_painted_offscreen_in_both_themes_and_languages() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
    for variant in VARIANTS {
        let theme = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        for (language, lang_name) in [(ui::settings::Language::English, "en"), (ui::settings::Language::Russian, "ru")]
        {
            let lang =
                if matches!(language, ui::settings::Language::Russian) { text::Lang::Ru } else { text::Lang::En };
            let folder = testkit::scratch_dir(&format!("ui-shots-chat-sessions-{theme}-{lang_name}"));
            let workspace = folder.join("settings.json");
            let store = mcp::SessionStore::at(folder.join("assistant-sessions"));
            let now = mcp::now_millis();
            for (index, (title, project, pinned)) in [
                ("Flush cabinet 800", Some("/tmp/Kitchen-800.z3l"), true),
                ("Полочка в шкаф", Some("/tmp/Shelf.z3l"), false),
                ("Проверка корпуса", None, false),
            ]
            .into_iter()
            .enumerate()
            {
                let mut meta = mcp::SessionMeta::new(
                    format!("chat-shot-{index}"),
                    title,
                    mcp::ProjectBinding::from_path(project.map(std::path::Path::new)),
                    mcp::BackendInfo::endpoint("https://example.test/v1", "model-x"),
                    now.saturating_sub(u64::from(index as u32) * 3_600_000),
                );
                meta.pinned = pinned;
                let mut writer = store.create(meta, Vec::new()).expect("a shot session is created");
                writer
                    .turn_start(
                        1,
                        now,
                        mcp::TurnStart {
                            text: title.into(),
                            attachments: Vec::new(),
                            backend: mcp::BackendInfo::endpoint("https://example.test/v1", "model-x"),
                            project: mcp::ProjectBinding::from_path(project.map(std::path::Path::new)),
                            revision: Some(7),
                        },
                    )
                    .expect("a shot turn starts");
                writer
                    .record_captured(
                        1,
                        mcp::Captured::Stream {
                            speaker: mcp::StoredSpeaker::Agent,
                            text: "Готово: корпус собран, полка по центру.".to_owned(),
                            at: now,
                        },
                    )
                    .expect("a shot answer is recorded");
                writer.turn_end(1, now, "done", 4200, 3, mcp::StoredUsage::default()).expect("a shot turn ends");
            }
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let session = engine::Session::with_directory(
                testkit::sample_project(),
                catalog::default_catalogue().expect("catalogue"),
            );
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            settings.appearance.language = language;
            let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
                .expect("the application builds");
            app.assistant_open = true;
            {
                let chat = app.chat_mut();
                chat.apply_sessions(store);
                chat.conversation.push(mcp::Speaker::Person, "Собери шкаф 800 × 400 × 1800");
                chat.conversation.push(mcp::Speaker::Agent, "Готово: корпус собран, полка по центру.");
                chat.input = text::Message::AssistantPlaceholder.text(lang).to_owned();
                chat.open_sessions_for_test();
            }
            let _ = settle(&mut app, &ctx, &render_state, screen);
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            let ppp = ctx.pixels_per_point();
            let size = [(WINDOW.x * ppp).round().max(1.0) as u32, (WINDOW.y * ppp).round().max(1.0) as u32];
            let rgba = paint(&render_state, &jobs, size, ppp).expect("the saved chats list paints");
            let path = directory.join(format!("chat-sessions-{theme}-{lang_name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the list picture is written");
            assert!(!Picture { width: size[0], height: size[1], rgba }.is_flat(), "{} draws nothing", path.display());
            println!("the chat sessions shot is in {}", path.display());

            // Settings -> Assistant: fold the groups above Saved chats so the page shows it.
            app.settings_open = true;
            app.settings_section = ui::settings::SettingsSection::Assistant;
            app.assistant_open = false;
            let _ = settle(&mut app, &ctx, &render_state, screen);
            for header in [
                text::Message::AssistantByAddress.text(lang),
                text::Message::AssistantByProcess.text(lang),
                text::Message::AssistantLimitsHeading.text(lang),
            ] {
                click_text(&mut app, &ctx, &render_state, screen, header);
            }
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            let rgba = paint(&render_state, &jobs, size, ppp).expect("the settings saved chats paint");
            let path = directory.join(format!("settings-saved-chats-{theme}-{lang_name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the settings picture is written");
            assert!(!Picture { width: size[0], height: size[1], rgba }.is_flat(), "{} draws nothing", path.display());
            println!("the settings saved chats shot is in {}", path.display());
            app.tabs.active_mut().release_target();
        }
    }
}

/// Draws the O53 catalogue workspace states in both themes and languages at wide and 720 px.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/catalogue-o53-*.png"]
fn the_catalogue_o53_workspace_is_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    fn write_fixture(root: &Path, read_only: bool) {
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::create_dir_all(package.join("overlays")).expect("the overlays folder");
        let directory = if read_only {
            r#"{"version":1,"packages":["starter"],"read_only":["starter"]}"#
        } else {
            r#"{"version":1,"packages":["starter"]}"#
        };
        std::fs::write(root.join("directory.json"), directory).expect("the list");
        std::fs::write(package.join("manifest.json"), r#"{"version":2,"id":1,"name":"Starter"}"#)
            .expect("the manifest");
        std::fs::write(
            package.join("registry.json"),
            serde_json::json!({
                "version": 2,
                "kinds": [{
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "accepts": [1, 2, 3], "required": [1],
                    "traits": ["sheet", "price-sheet", "expandable"]
                }],
                "properties": [
                    {"code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000},
                    {"code": 2, "slug": "price", "label": "Price", "type": "money"},
                    {"code": 3, "slug": "color", "label": "Decor", "type": "text", "max_chars": 48}
                ],
                "sets": [{
                    "code": 1, "slug": "thick-preset", "label": "Thick preset",
                    "entries": [{
                        "property": 1, "required": false,
                        "default": { "type": "length", "value": 22000 }
                    }]
                }],
                "systems": [{"id": "erp", "label": "ERP"}, {"id": "dealer", "label": "Dealer"}]
            })
            .to_string(),
        )
        .expect("the registry");
        let price = catalog::Price::typed(
            catalog::Money::from_minor(123_450),
            catalog::Currency::new("RUB", 100).expect("a currency"),
        );
        std::fs::write(
            package.join("items").join("sheet-material-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "sheet-material", "name": "Oak board", "slug": "oak-board",
                "class": 101100,
                "props": {
                    "thickness": {"type": "length", "value": 18000},
                    "price": serde_json::to_value(catalog::PropertyValue::Money(price)).expect("a price"),
                    "color": {"type": "text", "value": "white"}
                }
            })
            .to_string(),
        )
        .expect("the record");
        let overlays = package.join("overlays");
        std::fs::write(
            overlays.join("prices-erp.json"),
            serde_json::json!({
                "version": 1, "kind": "price", "source": "erp", "currency": "RUB",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "price_minor": 320_000 }]
            })
            .to_string(),
        )
        .expect("the erp quote");
        std::fs::write(
            overlays.join("prices-dealer.json"),
            serde_json::json!({
                "version": 1, "kind": "price", "source": "dealer", "currency": "RUB",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "price_minor": 350_000 }]
            })
            .to_string(),
        )
        .expect("the dealer quote");
        std::fs::write(
            overlays.join("erp-stock.json"),
            serde_json::json!({
                "version": 1, "kind": "stock", "source": "erp",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "on_hand": 24 }]
            })
            .to_string(),
        )
        .expect("the erp stock");
        std::fs::write(
            overlays.join("dealer-stock.json"),
            serde_json::json!({
                "version": 1, "kind": "stock", "source": "dealer",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "on_hand": 7 }]
            })
            .to_string(),
        )
        .expect("the dealer stock");
    }
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let root = testkit::scratch_dir("ui-shots/catalogue-o53");
    write_fixture(&root, false);
    let readonly_root = testkit::scratch_dir("ui-shots/catalogue-o53-readonly");
    write_fixture(&readonly_root, true);
    let scene = testkit::scratch_dir("ui-shots/catalogue-o53-drop").join("part.z3l");
    std::fs::write(&scene, b"not read by the hover state").expect("the drop hover path");
    let today = catalog::Date::new(2026, 11, 20).expect("a date");
    for (preference, theme_name) in [(egui::ThemePreference::Dark, "dark"), (egui::ThemePreference::Light, "light")] {
        for (lang, code) in [(ui::Lang::En, "en"), (ui::Lang::Ru, "ru")] {
            for (width, width_name) in [(1400.0f32, "wide"), (720.0, "720")] {
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 1200.0));
                let apply_textures = |output: &mut egui::FullOutput| {
                    let mut delta = std::mem::take(&mut output.textures_delta);
                    {
                        let mut renderer = render_state.renderer.write();
                        for (id, images) in &delta.set {
                            for image in images {
                                renderer.update_texture(&render_state.device, &render_state.queue, *id, image);
                            }
                        }
                        for id in &delta.free {
                            renderer.free_texture(id);
                        }
                    }
                    delta.clear();
                };
                let paint_state = |ctx: &egui::Context,
                                   editor: &mut ui::CatalogueEditor,
                                   state: &str,
                                   hover: Option<&Path>| {
                    let mut jobs = Vec::new();
                    for _ in 0..SETTLE_FRAMES + 1 {
                        let mut events = Vec::new();
                        let mut hovered_files = Vec::new();
                        if let Some(path) = hover {
                            // Find the drop hint from the previous settled frame.
                            let mut probe = ctx.run_ui(
                                egui::RawInput { screen_rect: Some(screen), events: Vec::new(), ..Default::default() },
                                |ui| {
                                    ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                                    editor.show(ui);
                                },
                            );
                            let drawn = crate::test_support::drawn_text_rects(&probe.shapes);
                            apply_textures(&mut probe);
                            probe.drop_without_applying_deltas();
                            if let Some((rect, _)) =
                                drawn.iter().find(|(_, text)| text == ui::Message::CatalogueModelDropHint.text(lang))
                            {
                                events.push(egui::Event::PointerMoved(rect.center()));
                            }
                            hovered_files
                                .push(egui::HoveredFile { path: Some(path.to_path_buf()), mime: String::new() });
                        }
                        let mut output = ctx.run_ui(
                            egui::RawInput { screen_rect: Some(screen), events, hovered_files, ..Default::default() },
                            |ui| {
                                ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                                editor.show(ui);
                            },
                        );
                        while let Some(query) = editor.take_query() {
                            let Some(catalogue) = editor.catalogue_shared() else { break };
                            let answer = catalogue.query(&query);
                            editor.set_answer(query, answer);
                        }
                        apply_textures(&mut output);
                        jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
                    }
                    let pixels_per_point = ctx.pixels_per_point();
                    let size = [
                        (screen.width() * pixels_per_point).round().max(1.0) as u32,
                        (screen.height() * pixels_per_point).round().max(1.0) as u32,
                    ];
                    let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the catalogue paints");
                    let path = directory.join(format!("catalogue-o53-{state}-{code}-{width_name}-{theme_name}.png"));
                    testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
                    let picture = Picture { width: size[0], height: size[1], rgba };
                    assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
                    println!("the O53 catalogue shot is in {}", path.display());
                };
                let click_editor = |ctx: &egui::Context, editor: &mut ui::CatalogueEditor, word: &str, last: bool| {
                    let mut drawn = Vec::new();
                    for _ in 0..SETTLE_FRAMES {
                        let mut output = ctx.run_ui(
                            egui::RawInput { screen_rect: Some(screen), events: Vec::new(), ..Default::default() },
                            |ui| {
                                ui.painter().rect_filled(ui.max_rect(), 0.0, ui::theme::surface(ui));
                                editor.show(ui);
                            },
                        );
                        drawn = crate::test_support::drawn_text_rects(&output.shapes);
                        while let Some(query) = editor.take_query() {
                            let Some(catalogue) = editor.catalogue_shared() else { break };
                            let answer = catalogue.query(&query);
                            editor.set_answer(query, answer);
                        }
                        apply_textures(&mut output);
                        output.drop_without_applying_deltas();
                    }
                    let at = if last {
                        drawn.iter().rev().find(|(_, text)| text == word)
                    } else {
                        drawn.iter().find(|(_, text)| text == word)
                    }
                    .map(|(rect, _)| rect.center())
                    .unwrap_or_else(|| panic!("the O53 frame drew no `{word}`"));
                    let mut moved = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(screen),
                            events: vec![egui::Event::PointerMoved(at)],
                            ..Default::default()
                        },
                        |ui| editor.show(ui),
                    );
                    apply_textures(&mut moved);
                    moved.drop_without_applying_deltas();
                    for pressed in [true, false] {
                        let mut output = ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(screen),
                                events: vec![egui::Event::PointerButton {
                                    pos: at,
                                    button: egui::PointerButton::Primary,
                                    pressed,
                                    modifiers: egui::Modifiers::NONE,
                                }],
                                ..Default::default()
                            },
                            |ui| editor.show(ui),
                        );
                        while let Some(query) = editor.take_query() {
                            let Some(catalogue) = editor.catalogue_shared() else { break };
                            let answer = catalogue.query(&query);
                            editor.set_answer(query, answer);
                        }
                        apply_textures(&mut output);
                        output.drop_without_applying_deltas();
                    }
                };
                let ctx = egui::Context::default();
                ui::theme::install_with(&ctx, preference, ThemePreset::GraphiteCopper, None);
                ui::set_language(&ctx, lang);
                ctx.all_styles_mut(|style| style.animation_time = 0.0);
                let id = model::ItemId::new(1, 1).expect("an id");
                let fresh = |root: &Path| {
                    let mut editor = ui::CatalogueEditor::open(root);
                    editor.set_price_aging(Some(today), Some(365));
                    editor.select(id);
                    editor
                };
                let mut workspace = fresh(&root);
                paint_state(&ctx, &mut workspace, "workspace", None);

                let mut chips = fresh(&root);
                let class: model::ClassCode = "10.11".parse().expect("a class");
                let class_label = class.row().map_or_else(String::new, |row| row.label().text(lang).to_owned());
                let chip = format!("{class_label} (1)");
                click_editor(&ctx, &mut chips, &chip, false);
                paint_state(&ctx, &mut chips, "chips", None);

                let mut matrix = fresh(&root);
                matrix.set_preferred_source(Some("dealer".to_owned()));
                paint_state(&ctx, &mut matrix, "matrix", None);

                let mut template = fresh(&root);
                click_editor(&ctx, &mut template, ui::Message::CatalogueTemplateNone.text(lang), false);
                click_editor(&ctx, &mut template, "Thick preset", false);
                click_editor(&ctx, &mut template, ui::Message::CatalogueTemplateApply.text(lang), false);
                paint_state(&ctx, &mut template, "template", None);

                let mut hover = fresh(&root);
                paint_state(&ctx, &mut hover, "drop-hover", Some(&scene));

                let mut readonly = fresh(&readonly_root);
                paint_state(&ctx, &mut readonly, "readonly", None);

                let mut error = fresh(&root);
                click_editor(&ctx, &mut error, ui::Message::CatalogueTemplateSave.text(lang), false);
                click_editor(&ctx, &mut error, ui::Message::CatalogueSave.text(lang), true);
                paint_state(&ctx, &mut error, "error", None);
            }
        }
    }
}

/// Draws the level-exit context menu over an open group inside an open product frame, in both
/// themes and both languages: Close group / Close frame wording (U254).
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/context-menu-level-exits-{dark,light}-{en,ru}.png"]
fn the_level_exit_context_menu_is_painted_offscreen_in_both_themes_and_languages() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let mm = testkit::millimetres;
    let root = model::Container::new(model::Id::new(1).expect("an id"), "Root", model::Placement::IDENTITY, Vec::new());
    let mut project = model::Project::new(root).expect("an empty project");
    let envelope = model::Envelope::new(mm(500), mm(500), mm(500)).expect("a box");
    let product_at =
        model::Placement::new(geom::DVec3::new(4000.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("a product placement");
    let product = project
        .add_product(project.root().id(), "Cabinet", model::ClassCode::GENERAL_PRODUCT, envelope, product_at)
        .expect("a product");
    let size = model::PanelNominalSize::new(mm(100), mm(100)).expect("a panel size");
    let first = project
        .add_panel(project.root().id(), "Left", size, None, mm(18), model::Placement::IDENTITY)
        .expect("a panel at the root");
    let offset = model::Placement::new(geom::DVec3::new(1400.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("a placement");
    let second = project
        .add_panel(project.root().id(), "Right", size, None, mm(18), offset)
        .expect("a second panel at the root");
    let group = project.group_nodes(&[first, second], "Pair").expect("a group around the pair");

    for variant in VARIANTS {
        let theme = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        for (language, lang_name) in [(ui::settings::Language::English, "en"), (ui::settings::Language::Russian, "ru")]
        {
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let workspace = testkit::scratch_dir("ui-shots").join(format!("level-exits-{theme}-{lang_name}.json"));
            let mut session = engine::Session::with_directory(project.clone(), testkit::sample_catalog());
            assert!(session.open_product(product), "the fixture product opens");
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            settings.appearance.language = language;
            let mut app =
                App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the app builds");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
            let _ = settle(&mut app, &ctx, &render_state, screen);
            {
                let document = app.tabs.active_mut();
                document.editor.enter_group(&mut document.session, group);
            }
            app.tabs.active_mut().frame_all();
            let _ = settle(&mut app, &ctx, &render_state, screen);
            let at = {
                let document = app.tabs.active();
                let (low, high) = document.session.project().world_box(group).expect("the group has a box");
                let centre = (low + high) * 0.5;
                let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
                let at = crate::gizmo_math::screen_point(document.camera(), rect, centre).expect("on screen");
                assert!(rect.contains(at), "the press lands on the scene: {at:?} in {rect:?}");
                at
            };
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
                app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
            }
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            let ppp = ctx.pixels_per_point();
            let size = [(WINDOW.x * ppp).round().max(1.0) as u32, (WINDOW.y * ppp).round().max(1.0) as u32];
            let rgba = paint(&render_state, &jobs, size, ppp).expect("the level-exit menu paints");
            let path = directory.join(format!("context-menu-level-exits-{theme}-{lang_name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            assert!(
                !Picture { width: size[0], height: size[1], rgba }.is_flat(),
                "{} draws less than one colour",
                path.display()
            );
            println!("the level-exit context-menu shot is in {}", path.display());
            app.tabs.active_mut().release_target();
        }
    }
}

/// Draws a context-menu row under the pointer in both themes and both languages (X179), so the
/// hover fill can be judged on the pixels of the popup in every look.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/context-menu-hover-{dark,light}-{en,ru}.png"]
fn the_context_menu_row_hover_is_painted_offscreen_in_both_themes_and_languages() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    let mm = testkit::millimetres;
    for variant in VARIANTS {
        let theme = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        for (language, lang_name) in [(ui::settings::Language::English, "en"), (ui::settings::Language::Russian, "ru")]
        {
            let root = model::Container::new(
                model::Id::new(1).expect("an id"),
                "Root",
                model::Placement::IDENTITY,
                Vec::new(),
            );
            let mut project = model::Project::new(root).expect("an empty project");
            let size = model::PanelNominalSize::new(mm(400), mm(300)).expect("a panel size");
            let panel = project
                .add_panel(project.root().id(), "Front", size, None, mm(18), model::Placement::IDENTITY)
                .expect("a panel at the root");
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let workspace = testkit::scratch_dir("ui-shots").join(format!("menu-hover-{theme}-{lang_name}.json"));
            let session = engine::Session::with_directory(project, testkit::sample_catalog());
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            settings.appearance.language = language;
            let mut app =
                App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session).expect("the app builds");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
            let _ = settle(&mut app, &ctx, &render_state, screen);
            app.tabs.active_mut().frame_all();
            let _ = settle(&mut app, &ctx, &render_state, screen);
            let at = {
                let document = app.tabs.active();
                let (low, high) = document.session.project().world_box(panel).expect("the panel has a box");
                let centre = (low + high) * 0.5;
                let rect = document.scene_rect().expect("a settled frame gives the scene a rectangle");
                let at = crate::gizmo_math::screen_point(document.camera(), rect, centre).expect("on screen");
                assert!(rect.contains(at), "the press lands on the scene: {at:?} in {rect:?}");
                at
            };
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Secondary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in [vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]] {
                app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
            }
            let _ = settle(&mut app, &ctx, &render_state, screen);
            let menu = app.tabs.active().menu_rect().expect("the right click opened the node menu");
            let row = egui::pos2(menu.center().x, menu.top() + 5.0 + ui::menu::ROW_HEIGHT * 0.5);
            app_frame(&mut app, &ctx, &render_state, screen, vec![egui::Event::PointerMoved(row)])
                .drop_without_applying_deltas();
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            let ppp = ctx.pixels_per_point();
            let size = [(WINDOW.x * ppp).round().max(1.0) as u32, (WINDOW.y * ppp).round().max(1.0) as u32];
            let rgba = paint(&render_state, &jobs, size, ppp).expect("the hovered menu paints");
            let picture = Picture { width: size[0], height: size[1], rgba };
            let path = directory.join(format!("context-menu-hover-{theme}-{lang_name}.png"));
            testkit::write_png(&path, picture.width, picture.height, &picture.rgba).expect("the picture is written");
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            let sample = |x: f32, y: f32| -> [u8; 3] {
                let px = ((x * ppp).round() as u32).min(picture.width.saturating_sub(1)) as usize;
                let py = ((y * ppp).round() as u32).min(picture.height.saturating_sub(1)) as usize;
                let index = (py * picture.width as usize + px) * 4;
                let pixel = &picture.rgba[index..index + 3];
                [pixel[0], pixel[1], pixel[2]]
            };
            let difference = (6..=14)
                .map(|offset| {
                    let x = menu.right() - offset as f32;
                    let hovered = sample(x, row.y);
                    let quiet = sample(x, row.y + ui::menu::ROW_HEIGHT);
                    (0..3).map(|c| (i32::from(hovered[c]) - i32::from(quiet[c])).abs()).max().unwrap_or(0)
                })
                .max()
                .unwrap_or(0);
            assert!(
                difference >= 40,
                "{theme} {lang_name}: the hovered row and the quiet row below differ by only {difference} across the row's right edge"
            );
            println!("the hovered context-menu shot is in {}", path.display());
            app.tabs.active_mut().release_target();
        }
    }
}

/// Draws the scene tree mid-drag in both themes (X178): a carried row shows the thick accent
/// insertion line at a sibling's edge, or the accent outline around a container that would receive
/// it, while the status bar names the destination. The grab cursor is asserted headlessly by the
/// frame test because an offscreen picture has no OS pointer.
#[test]
#[ignore = "needs a GPU adapter; writes target/ui-shots/tree-drag-{insertion,container}-{dark,light}.png"]
fn the_scene_tree_drag_insertion_line_and_container_outline_are_painted_in_both_themes() {
    let render_state = match render_state() {
        Ok(render_state) => render_state,
        Err(reason) => {
            println!("{reason}");
            return;
        }
    };
    let directory = testkit::ui_shots_dir().expect("the shots directory is created");
    const ROW_HEIGHT: f32 = 24.0;
    for variant in VARIANTS {
        let name = if variant == ThemeChoice::Dark { "dark" } else { "light" };
        for (kind, from_name, to_name, fraction, hint) in [
            ("insertion", "Front", "Shelf", 0.9, "Move after Shelf"),
            ("container", "Shelf", "Drawer", 0.5, "Move into Drawer"),
        ] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let workspace = testkit::scratch_dir("ui-shots").join(format!("tree-drag-{kind}-{name}.json"));
            let session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
            let mut settings = Settings::default();
            settings.appearance.theme = variant;
            settings.panels.scene = PanelState { visible: true, expanded: true };
            settings.panels.inspector = PanelState { visible: true, expanded: true };
            let mut app = App::test_app(&ctx, Some(render_state.clone()), workspace, settings, session)
                .expect("the application builds");
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
            let _ = settle(&mut app, &ctx, &render_state, screen);
            let probe = app_frame(&mut app, &ctx, &render_state, screen, Vec::new());
            let rects = crate::test_support::drawn_text_rects(&probe.shapes);
            probe.drop_without_applying_deltas();
            let row = |prefix: &str| {
                rects
                    .iter()
                    .find(|(rect, text)| text.starts_with(prefix) && rect.right() < screen.center().x)
                    .map(|(rect, _)| *rect)
                    .unwrap_or_else(|| panic!("{kind}: the tree draws no row starting {prefix:?}"))
            };
            let from = egui::pos2(row(from_name).left() + 4.0, row(from_name).center().y);
            let to = egui::pos2(row(to_name).left() + 4.0, row(to_name).center().y + (fraction - 0.5) * ROW_HEIGHT);
            let button = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for events in
                [vec![egui::Event::PointerMoved(from)], vec![button(true, from)], vec![egui::Event::PointerMoved(to)]]
            {
                app_frame(&mut app, &ctx, &render_state, screen, events).drop_without_applying_deltas();
            }
            let jobs = settle(&mut app, &ctx, &render_state, screen);
            assert!(app.tabs.active().last_error.is_none(), "{kind}: carrying the row raised no error");
            assert_eq!(
                app.tabs.active().tree_drag_hint.as_deref(),
                Some(hint),
                "{kind}: the status bar names the target while the row is carried"
            );
            let pixels_per_point = ctx.pixels_per_point();
            let size = [
                (WINDOW.x * pixels_per_point).round().max(1.0) as u32,
                (WINDOW.y * pixels_per_point).round().max(1.0) as u32,
            ];
            let rgba = paint(&render_state, &jobs, size, pixels_per_point).expect("the drag frame paints");
            let path = directory.join(format!("tree-drag-{kind}-{name}.png"));
            testkit::write_png(&path, size[0], size[1], &rgba).expect("the picture is written");
            let picture = Picture { width: size[0], height: size[1], rgba };
            assert!(!picture.is_flat(), "{} draws less than one colour", path.display());
            app.tabs.active_mut().release_target();
            println!("the scene-tree drag {kind} is in {}", path.display());
        }
    }
}
