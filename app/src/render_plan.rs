//! The window a render traces: the crop rectangle or framed node, and its padded request (Y28).
//!
//! The command line and the Render place use this one plan, so a crop typed interactively is the
//! same request the `--crop` flag builds: the full frame stays the camera's frame, the output image
//! is the rectangle, and with the filter on the request traces a margin around the rectangle so
//! the filter sees the full frame's neighbours before the finished picture is cut back.
//!
//! Refuses: a crop outside the frame, a crop side below the tracer's floor or past its cap, a
//! region naming a node without a box or outside the camera's view, and a crop and a region at
//! once — each a readable sentence naming the numbers, never a silently clamped picture.

use geom::DVec3;
use model::{Id, Project};

use r#final::{Request, Window};

/// A rectangle of a full render frame, in pixels from its top-left corner (Y28).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CropRect {
    /// The first column.
    pub x: u32,
    /// The first row.
    pub y: u32,
    /// The width, which is also the output image's width.
    pub width: u32,
    /// The height, which is also the output image's height.
    pub height: u32,
}

/// The window one render traces, and where the requested crop sits inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowPlan {
    /// The request the tracer runs, padded around the crop when the filter is on.
    pub request: Request,
    /// The crop's offset inside the tracer window and the rectangle itself, when cropped.
    pub inner: Option<(u32, u32, CropRect)>,
}

impl WindowPlan {
    /// The output image width and height: the crop's own size, or the whole request when not cropped.
    pub fn output_size(&self) -> (u32, u32) {
        match self.inner {
            Some((_, _, rect)) => (rect.width, rect.height),
            None => (self.request.width(), self.request.height()),
        }
    }
}

/// The inputs one plan is built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlanInput {
    /// The full frame's width in pixels.
    pub frame_width: u32,
    /// The full frame's height in pixels.
    pub frame_height: u32,
    /// The samples taken per pixel.
    pub samples: u32,
    /// Whether the filter runs, which decides the traced margin.
    pub denoise: bool,
    /// The crop rectangle, when the area is a rectangle.
    pub crop: Option<CropRect>,
    /// The node whose projected bounds frame the crop, when the area is a region.
    pub region: Option<Id>,
}

/// Builds the tracer request and the crop plan for one render (Y28).
pub(crate) fn plan(input: PlanInput, camera: scene::Camera, project: Option<&Project>) -> Result<WindowPlan, String> {
    // The full frame is held to the same bounds as any image even when only a crop is written.
    let full = Request::new(input.frame_width, input.frame_height, input.samples).map_err(|error| error.to_string())?;
    let rect = match (input.crop, input.region) {
        (Some(_), Some(_)) => return Err("a crop and a region both name the frame; name one".to_owned()),
        (Some(crop), None) => Some(crop),
        (None, Some(region)) => {
            let Some(project) = project else {
                return Err("a region needs a scene to frame its node".to_owned());
            };
            Some(region_rect(project, region, camera, input.frame_width, input.frame_height)?)
        }
        (None, None) => None,
    };
    let Some(rect) = rect else {
        return Ok(WindowPlan { request: full, inner: None });
    };
    let requested = Window { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
    if !requested.fits(input.frame_width, input.frame_height) {
        return Err(format!(
            "the crop {}×{} at {},{} leaves the {}×{} frame",
            rect.width, rect.height, rect.x, rect.y, input.frame_width, input.frame_height
        ));
    }
    // The requested crop is a request of its own, so a side below the floor or past the cap is
    // refused with the same sentence a single render would use.
    let _requested = Request::windowed(input.frame_width, input.frame_height, requested, input.samples)
        .map_err(|error| error.to_string())?;
    // With the filter on, trace a margin so its widest tap sees the neighbours of the full frame.
    let pad = if input.denoise { r#final::denoise_pad_rows() } else { 0 };
    let expanded = expand_rect(rect, pad, input.frame_width, input.frame_height);
    let window = Window { x: expanded.x, y: expanded.y, width: expanded.width, height: expanded.height };
    let request = Request::windowed(input.frame_width, input.frame_height, window, input.samples)
        .map_err(|error| error.to_string())?;
    Ok(WindowPlan {
        request,
        inner: Some((rect.x.saturating_sub(expanded.x), rect.y.saturating_sub(expanded.y), rect)),
    })
}

/// The plan one Render place's settings ask for, with the camera and project the shell holds (Y28).
pub(crate) fn from_settings(
    settings: &ui::render_page::Settings,
    camera: scene::Camera,
    project: Option<&Project>,
) -> Result<WindowPlan, String> {
    let crop = (settings.area == ui::render_page::RenderArea::Crop).then_some(CropRect {
        x: settings.crop_x,
        y: settings.crop_y,
        width: settings.crop_width,
        height: settings.crop_height,
    });
    let region = (settings.area == ui::render_page::RenderArea::Region).then_some(settings.region).flatten();
    if settings.area == ui::render_page::RenderArea::Region && region.is_none() {
        return Err("the region names no node to frame".to_owned());
    }
    plan(
        PlanInput {
            frame_width: settings.width,
            frame_height: settings.height,
            samples: settings.samples,
            denoise: settings.denoise,
            crop,
            region,
        },
        camera,
        project,
    )
}

/// The screen rectangle that frames `id`'s world box under `camera`, in pixels of the full frame.
///
/// Every corner of the box must be in front of the camera; a node that occupies no box or projects
/// outside the frame is a readable refusal naming the node (U192).
pub(crate) fn region_rect(
    project: &Project,
    id: Id,
    camera: scene::Camera,
    frame_width: u32,
    frame_height: u32,
) -> Result<CropRect, String> {
    let Some((min, max)) = project.bounds_world(id) else {
        return Err(format!("the region node {id} has no box to frame"));
    };
    let aspect = f64::from(frame_width) / f64::from(frame_height.max(1));
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let corner = DVec3::new(x, y, z);
                let Some(ndc) = camera.project_ndc(corner, aspect) else {
                    return Err(format!("the region node {id} is not entirely in front of the camera"));
                };
                low[0] = low[0].min(ndc.x);
                low[1] = low[1].min(ndc.y);
                high[0] = high[0].max(ndc.x);
                high[1] = high[1].max(ndc.y);
            }
        }
    }
    if !low.iter().all(|value| value.is_finite()) || !high.iter().all(|value| value.is_finite()) {
        return Err(format!("the region node {id} has a box that cannot be projected"));
    }
    let width = f64::from(frame_width);
    let height = f64::from(frame_height);
    let left = ((low[0] + 1.0) * 0.5 * width).floor().clamp(0.0, width);
    let right = ((high[0] + 1.0) * 0.5 * width).ceil().clamp(0.0, width);
    let top = ((1.0 - high[1]) * 0.5 * height).floor().clamp(0.0, height);
    let bottom = ((1.0 - low[1]) * 0.5 * height).ceil().clamp(0.0, height);
    if right <= left || bottom <= top {
        return Err(format!("the region node {id} projects outside the frame"));
    }
    Ok(CropRect { x: left as u32, y: top as u32, width: (right - left) as u32, height: (bottom - top) as u32 })
}

/// Grows `rect` by `pad` pixels on every side, clipped to the frame (U192).
fn expand_rect(rect: CropRect, pad: u32, frame_width: u32, frame_height: u32) -> CropRect {
    let x = rect.x.saturating_sub(pad);
    let y = rect.y.saturating_sub(pad);
    let right = rect.x.saturating_add(rect.width).saturating_add(pad).min(frame_width);
    let bottom = rect.y.saturating_add(rect.height).saturating_add(pad).min(frame_height);
    CropRect { x, y, width: right.saturating_sub(x), height: bottom.saturating_sub(y) }
}
