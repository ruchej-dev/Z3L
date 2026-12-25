//! Test fixtures and helpers shared by Z3L crates.
//!
//! Development-only: nothing in the product may depend on this crate.
//!
//! A helper lives here when more than one crate's tests need it. `millimetres`, `open_path`,
//! `cube_mesh`, `sample_project`, `sample_product_project` and `cross_rings` are defined in
//! `model::testing` and re-exported here, because that is the only crate that can define
//! them for both itself and everyone else (C7).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod acp;
pub mod basis;

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver};

use catalog::{Catalogue, Currency, Money, Starter};
use model::{Id, ItemId, PanelNominalSize, PanelRect};
use serde_json::{Value, json};
use units::Length;

/// The fixtures every crate's tests start from, defined once in `model::testing`
/// (C7): a crate cannot re-export them back into `model`, because the dev-dependency
/// cycle would compile the model twice and its types would not match.
pub use model::testing::{
    cross_rings, cube_mesh, millimetres, open_path, sample_product_project, sample_project,
    sample_project_with_cutout_profile, store_profile_unchecked,
};

/// A unique, empty scratch directory under the session temp root.
///
/// A fixture that writes a file needs a path nobody else uses: the name keeps the call sites of one
/// test binary apart and the process id keeps two binaries running at once apart. The directory is
/// removed and created again, so a test that died halfway never hands its leftovers to the next
/// run. Failures are left to the test: a directory that cannot be made shows up as a missing file.
pub fn scratch_dir(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("z3l-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::create_dir_all(&directory);
    directory
}

/// The shared inter-process GPU lock every process that creates a wgpu device acquires (I10).
///
/// The file lives in the operating system's temporary directory under one fixed name, so test
/// binaries, the application, its command-line renderer and concurrent `cargo xtask ci` runs in
/// every worktree contend on the same lock. The first successful call opens the file, takes an
/// exclusive `flock`/`LockFileEx` through [`File::lock`], and stores the open file in a `OnceLock`
/// for the life of the process; every later call reuses it without locking again. The operating
/// system releases the lock when the process exits or unwinds, so a panic cannot strand it.
///
/// Contention is blocking rather than timed out: when another process holds the lock the helper
/// prints one sentence naming the file and then waits until that process finishes. Because the lock
/// is process-wide and taken only once, nested device creation on one process cannot deadlock
/// against itself.
pub fn gpu_lock() -> Result<&'static File, String> {
    static LOCK: OnceLock<Result<File, String>> = OnceLock::new();
    match LOCK.get_or_init(|| acquire_gpu_lock(&gpu_lock_path())) {
        Ok(file) => Ok(file),
        Err(error) => Err(error.clone()),
    }
}

/// The path of the shared inter-process GPU lock file: `std::env::temp_dir()/z3l-gpu-test.lock`.
pub fn gpu_lock_path() -> PathBuf {
    std::env::temp_dir().join("z3l-gpu-test.lock")
}

/// Opens and exclusively locks `path`, printing a clear sentence before blocking on contention.
///
/// `try_lock` first separates a free lock from a held one without blocking; only a real contention
/// takes the blocking `lock` path and reports it. Every other I/O error is returned as a sentence
/// the caller can show or turn into a missing-device refusal.
fn acquire_gpu_lock(path: &Path) -> Result<File, String> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|error| format!("cannot open the GPU test lock {}: {error}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            eprintln!("gpu-lock: another process is using the GPU; waiting for {} to be released", path.display());
            file.lock().map_err(|error| format!("cannot lock the GPU test lock {}: {error}", path.display()))?;
            Ok(file)
        }
        Err(TryLockError::Error(error)) => Err(format!("cannot lock the GPU test lock {}: {error}", path.display())),
    }
}

/// A stub endpoint on this machine's loopback: it answers one request with `answer` and hands the
/// request's JSON body to the test.
///
/// A client that speaks HTTP is proved without a network, a key or a provider: the listener takes a
/// port the operating system chooses and the thread answers the first connection with a fixed
/// completion, so a test asserts both what the client asked and what it did with the answer. The
/// returned string is the base URL a client is pointed at (`http://127.0.0.1:<port>/v1`).
#[allow(clippy::expect_used)]
pub fn stub_endpoint(answer: Value) -> (String, Receiver<Value>) {
    let (url, requests) = stub_seen(200, answer.to_string());
    let (sender, bodies) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(request) = requests.recv() {
            if sender.send(request.body).is_err() {
                break;
            }
        }
    });
    (url, bodies)
}

/// The same stub, but the test reads the whole request: its body and the headers the client sent.
///
/// The headers are part of the wire a gateway may require (a routing or session header), so a test
/// proves they travel instead of trusting the builder that set them.
#[allow(clippy::expect_used)]
pub fn stub_endpoint_request(answer: Value) -> (String, Receiver<Request>) {
    stub_seen(200, answer.to_string())
}

/// The same stub, answering one request with `status` and `body` in place of a completion.
///
/// It is how a refusal from a provider is proved: `complete` must carry the provider's own sentence
/// into the panel instead of losing it with the status code.
#[allow(clippy::expect_used)]
pub fn stub_endpoint_status(status: u16, body: impl Into<String>) -> (String, Receiver<Request>) {
    stub_seen(status, body.into())
}

/// What the stub read from one request: the path it asked for, the JSON body and every header,
/// names lowercased.
#[derive(Debug)]
pub struct Request {
    /// The path of the request line, as the client sent it (`/v1/models`).
    ///
    /// It is what a wire that reads a different endpoint is proved by: the base URL decides the
    /// path, and a stub that answered whatever came in would hide a client that asked the wrong one.
    pub path: String,
    /// The JSON body the client sent.
    pub body: Value,
    /// The headers in the order the client sent them, each name lowercased.
    pub headers: Vec<(String, String)>,
}

/// A stub endpoint that answers one request as a stream of events, one `data:` line each.
///
/// It is how a client that reads an answer while it is written is proved without a provider: the
/// listener writes each payload, flushes it and closes the connection, so the body ends where the
/// last event ended. The body carries no `Content-Length`, which is what a real stream does, and the
/// content type is the one that tells a client the answer arrives in pieces.
#[allow(clippy::expect_used)]
pub fn stub_events(events: Vec<String>) -> (String, Receiver<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the test takes a loopback port");
    let port = listener.local_addr().expect("the test reads the port it took").port();
    let (sender, requests) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let Some(request) = read_request(&mut stream) else { continue };
            let _ = sender.send(request);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                        Cache-Control: no-cache\r\nConnection: close\r\n\r\n";
            let _ = std::io::Write::write_all(&mut stream, head.as_bytes());
            for event in &events {
                let _ = std::io::Write::write_all(&mut stream, format!("data: {event}\n\n").as_bytes());
                let _ = std::io::Write::flush(&mut stream);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            break;
        }
    });
    (format!("http://127.0.0.1:{port}/v1"), requests)
}

/// One loopback listener whose connections are driven by `handler` after its request is read.
///
/// It is the streaming stub for tests that choose their own timing, headers or connection cut: the
/// handler receives the accepted stream with the request already consumed and writes whatever HTTP
/// response the scenario needs. The listener accepts connections until the test process ends.
#[allow(clippy::expect_used)]
pub fn stub_stream(mut handler: impl FnMut(&mut TcpStream) + Send + 'static) -> (String, Receiver<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the test takes a loopback port");
    let port = listener.local_addr().expect("the test reads the port it took").port();
    let (sender, requests) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let Some(request) = read_request(&mut stream) else { continue };
            let _ = sender.send(request);
            handler(&mut stream);
        }
    });
    (format!("http://127.0.0.1:{port}/v1"), requests)
}

/// One loopback listener that answers the first request with `status` and `answer` and breaks.
#[allow(clippy::expect_used)]
fn stub_seen(status: u16, answer: String) -> (String, Receiver<Request>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the test takes a loopback port");
    let port = listener.local_addr().expect("the test reads the port it took").port();
    let (sender, requests) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let Some(request) = read_request(&mut stream) else { continue };
            let _ = sender.send(request);
            let reason = if status == 200 { "OK" } else { "Error" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
            let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            break;
        }
    });
    (format!("http://127.0.0.1:{port}/v1"), requests)
}

/// One HTTP request, read off the socket by its own `Content-Length`.
fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut raw = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let read = std::io::Read::read(stream, &mut buffer).ok()?;
        if read == 0 {
            return None;
        }
        raw.extend_from_slice(&buffer[..read]);
        let head_end = raw.windows(4).position(|window| window == b"\r\n\r\n")? + 4;
        let head = String::from_utf8_lossy(&raw[..head_end - 4]).into_owned();
        let length: usize = head
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then_some(value.trim())
                    .and_then(|value| value.parse().ok())
            })
            .unwrap_or(0);
        if raw.len() >= head_end + length {
            // A request with no body — a `GET` — carries no `Content-Length` and reads as `Null`,
            // so a listing is served by the same stub a completion is.
            let body = match length {
                0 => Value::Null,
                _ => serde_json::from_slice(&raw[head_end..head_end + length]).ok()?,
            };
            // The request line is `METHOD SP request-target SP HTTP-version`; the target carries the
            // query a GET may use, so the whole of it is kept.
            let path =
                head.lines().next().and_then(|line| line.split_whitespace().nth(1)).unwrap_or_default().to_owned();
            let headers = head
                .lines()
                .skip(1)
                .filter_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    Some((name.trim().to_ascii_lowercase(), value.trim().to_owned()))
                })
                .collect();
            return Some(Request { path, body, headers });
        }
    }
}

/// One completion's answer that renames `panel` through one `command_batch` tool call.
///
/// It is the shape an OpenAI-compatible endpoint answers with, so a test of the wire and a test of
/// the window drive the same answer through the same parser.
pub fn batch_answer(panel: Id, name: &str) -> Value {
    let arguments = json!({
        "steps": [{ "command": "node.rename", "params": { "node": panel.get(), "name": name } }]
    });
    json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": format!("Renaming the side to {name}."),
                "tool_calls": [{
                    "id": "call-1",
                    "type": "function",
                    "function": { "name": "command_batch", "arguments": arguments.to_string() },
                }],
            }
        }]
    })
}

/// The package number the sample fixtures' directory uses.
pub const SAMPLE_PACKAGE: u32 = 1;

/// The stable id of the sample panel material.
#[allow(clippy::expect_used)]
pub fn sample_material_id() -> ItemId {
    ItemId::new(SAMPLE_PACKAGE, 1).expect("non-zero serial")
}

/// The stable id of the sample edge-banding material.
#[allow(clippy::expect_used)]
pub fn sample_edge_material_id() -> ItemId {
    ItemId::new(SAMPLE_PACKAGE, 101).expect("non-zero serial")
}

/// The fallback thickness of a sample panel.
pub const fn sample_panel_thickness() -> Length {
    Length::from_micrometres(18_000)
}

/// A 5 mm fallback thickness for material-change diagnostics.
pub const fn sample_thin_panel_thickness() -> Length {
    Length::from_micrometres(5_000)
}

/// A 500 mm banding thickness, wide enough to empty the sample core.
pub const fn sample_wide_band_thickness() -> Length {
    Length::from_micrometres(500_000)
}

/// A 2 mm banding profile thickness in the panel plane.
pub const fn sample_band_thickness() -> Length {
    Length::from_micrometres(2_000)
}

/// A 22 mm banding width.
pub const fn sample_band_width() -> Length {
    Length::from_micrometres(22_000)
}

/// A 700 x 500 mm nominal panel used by tests that need a valid size.
#[allow(clippy::expect_used)]
pub fn sample_panel_nominal_size() -> PanelNominalSize {
    PanelNominalSize::new(
        Length::from_millimetres(700).expect("700 mm fits a length"),
        Length::from_millimetres(500).expect("500 mm fits a length"),
    )
    .expect("sample panel size is within limits")
}

/// A second valid nominal panel size, used by resize tests.
#[allow(clippy::expect_used)]
pub fn sample_resized_panel_nominal_size() -> PanelNominalSize {
    PanelNominalSize::new(
        Length::from_millimetres(900).expect("900 mm fits a length"),
        Length::from_millimetres(600).expect("600 mm fits a length"),
    )
    .expect("sample panel size is within limits")
}

/// A 500 x 500 mm nominal panel, narrow enough to leave the 600 mm cutout fully outside the core.
#[allow(clippy::expect_used)]
pub fn sample_narrow_panel_nominal_size() -> PanelNominalSize {
    PanelNominalSize::new(
        Length::from_millimetres(500).expect("500 mm fits a length"),
        Length::from_millimetres(500).expect("500 mm fits a length"),
    )
    .expect("sample panel size is within limits")
}

/// The starter package with an 18 mm chipboard and a 2 x 22 mm PVC edge.
///
/// The board is stocked as a 2800 x 2070 mm sheet in the group `chipboard-18` and priced at 3200.00
/// roubles a sheet, so every fixture that exports a package exercises the stock block and the money
/// columns instead of an empty corner of the contract.
#[allow(clippy::expect_used)]
pub fn sample_catalog() -> Catalogue {
    let millimetres = |value: i64| Length::from_micrometres(value * 1_000);
    let sheet = (millimetres(2_800), millimetres(2_070));
    Starter::new()
        .board("chipboard", 1, "Chipboard", "chipboard", sample_panel_thickness())
        .decor("white")
        .in_sheet(sheet)
        .stocked("chipboard-18", Money::from_minor(320_000))
        .banding(101, "PVC edge", "pvc", millimetres(2), millimetres(22))
        .decor("white")
        .currency(Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("the sample package is valid")
}

/// The starter package with a board of `board` thickness and an edge band of `band` by `width`.
#[allow(clippy::expect_used)]
pub fn sample_catalog_with(board: Length, band: Length, width: Length) -> Catalogue {
    Starter::new()
        .board("mdf", 1, "Thick board", "mdf", board)
        .decor("white")
        .banding(101, "Thick edge", "abs", band, width)
        .decor("white")
        .currency(Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("the fixture package is valid")
}

/// The starter package with one board of `thickness` and no edge band.
///
/// A test that needs a board other than the sample one asks for it here instead of building a
/// catalogue of its own, so every fixture speaks the directory's language.
#[allow(clippy::expect_used)]
pub fn sample_catalog_with_thickness(thickness: Length) -> Catalogue {
    Starter::new()
        .board("mdf", 1, "Thin board", "mdf", thickness)
        .decor("white")
        .currency(Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("the fixture package is valid")
}

/// The starter package with one board called `name`, and nothing else.
///
/// A surface must hold the longest name a workshop stocks — X153 measured
/// «White melamine chipboard 18 mm» — so a test that measures a row asks for that name here
/// instead of the fixture's «Chipboard», which fits and proves nothing.
#[allow(clippy::expect_used)]
pub fn sample_catalog_named(name: &str) -> Catalogue {
    Starter::new()
        .board("chipboard", 1, name, "chipboard", sample_panel_thickness())
        .decor("white")
        .currency(Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("the named board package is valid")
}

/// The starter package with one edge band of `thickness` and `width`, and no board.
#[allow(clippy::expect_used)]
pub fn sample_catalog_with_band(thickness: Length, width: Length) -> Catalogue {
    Starter::new()
        .banding(101, "Thick edge", "abs", thickness, width)
        .decor("white")
        .currency(Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("the fixture package is valid")
}

/// A 100 x 50 mm cutout rectangle at `(10, 10)` on the sample panel.
#[allow(clippy::expect_used)]
pub fn sample_cutout_rect() -> PanelRect {
    PanelRect::new(
        Length::from_millimetres(10).expect("10 mm fits a length"),
        Length::from_millimetres(10).expect("10 mm fits a length"),
        Length::from_millimetres(100).expect("100 mm fits a length"),
        Length::from_millimetres(50).expect("50 mm fits a length"),
    )
    .expect("sample cutout rectangle is valid")
}

/// A rectangle that overlaps [`sample_cutout_rect`] on the sample panel.
#[allow(clippy::expect_used)]
pub fn sample_overlapping_cutout_rect() -> PanelRect {
    PanelRect::new(
        Length::from_millimetres(50).expect("50 mm fits a length"),
        Length::from_millimetres(20).expect("20 mm fits a length"),
        Length::from_millimetres(100).expect("100 mm fits a length"),
        Length::from_millimetres(50).expect("50 mm fits a length"),
    )
    .expect("overlapping cutout rectangle is valid")
}

/// A 50 x 50 mm rectangle near the right edge of the 700 mm sample panel.
#[allow(clippy::expect_used)]
pub fn sample_edge_cutout_rect() -> PanelRect {
    PanelRect::new(
        Length::from_millimetres(600).expect("600 mm fits a length"),
        Length::from_millimetres(10).expect("10 mm fits a length"),
        Length::from_millimetres(50).expect("50 mm fits a length"),
        Length::from_millimetres(50).expect("50 mm fits a length"),
    )
    .expect("edge cutout rectangle is valid")
}

/// A rectangle that starts entirely past the 700 mm sample panel.
#[allow(clippy::expect_used)]
pub fn sample_outside_cutout_rect() -> PanelRect {
    PanelRect::new(
        Length::from_millimetres(720).expect("720 mm fits a length"),
        Length::from_millimetres(10).expect("10 mm fits a length"),
        Length::from_millimetres(100).expect("100 mm fits a length"),
        Length::from_millimetres(50).expect("50 mm fits a length"),
    )
    .expect("outside cutout rectangle is valid")
}

/// A rectangle that crosses the right edge of the 700 mm sample panel.
#[allow(clippy::expect_used)]
pub fn sample_notch_cutout_rect() -> PanelRect {
    PanelRect::new(
        Length::from_millimetres(650).expect("650 mm fits a length"),
        Length::from_millimetres(10).expect("10 mm fits a length"),
        Length::from_millimetres(100).expect("100 mm fits a length"),
        Length::from_millimetres(50).expect("50 mm fits a length"),
    )
    .expect("notch cutout rectangle is valid")
}

/// An 8 mm blind depth for the 18 mm sample panel.
#[allow(clippy::expect_used)]
pub fn sample_blind_depth() -> Length {
    Length::from_millimetres(8).expect("8 mm fits a length")
}

/// The directory the interface shots go to, created if it is not there: `target/ui-shots`.
///
/// `CARGO_TARGET_DIR` wins when the environment names one, so a session that builds into another
/// directory still finds its pictures; otherwise the workspace root is two levels above this
/// crate. A shot is a picture a person looks at, so the directory is collected under the build
/// directory rather than in the source tree, and `cargo clean` takes it away with everything else.
pub fn ui_shots_dir() -> io::Result<PathBuf> {
    let target = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(directory) => PathBuf::from(directory),
        None => Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .map(|root| root.join("target"))
            .ok_or_else(|| io::Error::other("the testkit directory has no workspace root above it"))?,
    };
    let directory = target.join("ui-shots");
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
}

/// Writes tightly packed 8-bit RGBA `pixels` as a PNG at `path`.
///
/// The shots are looked at, never compared pixel by pixel, so the encoder is deliberately plain:
/// one image, eight bits per channel, straight alpha, no interlacing. A buffer that is not
/// `width × height × 4` bytes is an [`io::ErrorKind::InvalidInput`] instead of a half-written file.
pub fn write_png(path: &Path, width: u32, height: u32, pixels: &[u8]) -> io::Result<()> {
    let expected = usize::try_from(width)
        .ok()
        .and_then(|width| usize::try_from(height).ok().and_then(|height| width.checked_mul(height)))
        .and_then(|pixels| pixels.checked_mul(4));
    if expected != Some(pixels.len()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("a {width} × {height} RGBA image needs {} bytes, not {}", expected.unwrap_or(0), pixels.len()),
        ));
    }
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    writer.write_image_data(pixels).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    /// Four pixels of known colours, so a round trip proves the channel order and the row order.
    const PIXELS: [u8; 16] = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];

    #[test]
    fn a_written_png_reads_back_with_the_pixels_and_the_size_it_was_given() {
        let path = super::scratch_dir("png-round-trip").join("two-by-two.png");
        super::write_png(&path, 2, 2, &PIXELS).expect("the shot is written");
        let file = std::io::BufReader::new(std::fs::File::open(&path).expect("the file is there"));
        let decoder = png::Decoder::new(file);
        let mut reader = decoder.read_info().expect("the file is a PNG");
        let mut buffer = vec![0; reader.output_buffer_size().expect("a bounded image")];
        let info = reader.next_frame(&mut buffer).expect("the image decodes");
        assert_eq!((info.width, info.height), (2, 2), "the size the writer was given is the size the file says");
        assert_eq!(info.color_type, png::ColorType::Rgba, "and the channels it was given");
        assert_eq!(buffer, PIXELS, "every channel comes back where it was");
    }

    #[test]
    fn a_buffer_that_is_not_the_image_size_is_refused_before_the_file_is_touched() {
        let directory = super::scratch_dir("png-size");
        let path = directory.join("short.png");
        let error = super::write_png(&path, 2, 2, &PIXELS[..12]).expect_err("a short buffer is an error");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(!path.exists(), "and the refused shot leaves no file behind");
    }

    #[test]
    fn the_interface_shots_go_to_a_directory_under_the_build_directory() {
        let directory = super::ui_shots_dir().expect("the shots directory is created");
        assert!(directory.is_dir(), "which exists");
        assert!(directory.ends_with("target/ui-shots"), "and is the one the task names: {}", directory.display());
    }

    /// The child branch of the cross-process lock test: it takes the real helper's process-lifetime
    /// lock, announces it, and waits for the parent to let it exit.
    const GPU_LOCK_CHILD: &str = "Z3L_GPU_LOCK_TEST_CHILD";

    #[test]
    fn the_gpu_lock_serializes_two_processes_and_is_released_when_the_holder_exits() {
        use std::io::{BufRead, BufReader, Write};

        if std::env::var_os(GPU_LOCK_CHILD).is_some() {
            let _lock = super::gpu_lock().expect("the child acquires the shared GPU lock");
            println!("gpu-lock-child: locked");
            let _ = std::io::stdout().flush();
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            return;
        }

        let exe = std::env::current_exe().expect("the test binary path");
        let mut child = std::process::Command::new(exe)
            .args([
                "--exact",
                "tests::the_gpu_lock_serializes_two_processes_and_is_released_when_the_holder_exits",
                "--nocapture",
            ])
            .env(GPU_LOCK_CHILD, "1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .spawn()
            .expect("the child test process starts");
        let stdout = child.stdout.take().expect("the child stdout pipe");
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        loop {
            line.clear();
            let read = reader.read_line(&mut line).expect("the child writes its lines");
            assert!(read > 0, "the child exited before acquiring the GPU lock");
            if line.contains("gpu-lock-child: locked") {
                break;
            }
        }

        let probe = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(super::gpu_lock_path())
            .expect("the lock file exists after the child acquired it");
        assert!(
            matches!(probe.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
            "while the child holds the GPU lock another process cannot take it"
        );

        let mut stdin = child.stdin.take().expect("the child stdin pipe");
        stdin.write_all(b"done\n").expect("the parent releases the child");
        let status = child.wait().expect("the child exits");
        assert!(status.success(), "the child test passes: {status:?}");

        probe.try_lock().expect("the lock is released when the holding process exits");
        probe.unlock().expect("the probe releases its own check lock");
    }
}
