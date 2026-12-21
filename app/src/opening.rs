//! Opening a scene off the frame path: the worker, its stages and the one state the shell draws.
//!
//! A kitchen is tens of megabytes and thousands of nodes, so reading, decoding and the first
//! evaluation of a scene all cost more than a frame. The shell therefore shows the opening state on
//! the very first frame and hands the whole CPU half of the open to one thread: progress arrives over
//! its own channel, cancellation is one flag, and the prepared scene comes back without a GPU handle,
//! so the window finishes and installs the tab on the frame it lands (X156).
//!
//! Nothing here mutates a document or touches the previous tab: cancelling an open leaves whatever
//! was in front active, and a refusal keeps the sentence in the opening surface until the person
//! closes it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};

use project::{ReadStage, SceneFile};
use ui::home::OpeningStage;

use crate::document::{Prepared, Workspace};

/// The reader one scene open uses.
///
/// The real reader is [`disk_reader`], which reads the file in chunks and reports each stage. A test
/// hands over a reader of its own so it can delay the answer and drive the progress the surface
/// paints without depending on a file large enough to wait for (X156).
pub(crate) type SceneReader =
    Arc<dyn Fn(&Path, &mut dyn FnMut(ReadStage), &dyn Fn() -> bool) -> Result<SceneFile, String> + Send + Sync>;

/// The reader the window uses: the project crate's staged, cancellable file reader.
pub(crate) fn disk_reader() -> SceneReader {
    Arc::new(|path, progress, cancel| {
        SceneFile::read_reporting(path, progress, cancel).map_err(|error| error.to_string())
    })
}

/// What an open is doing now, as the window holds it.
pub(crate) enum Opening {
    /// The worker is still reading, decoding or preparing the scene.
    Loading(Loading),
    /// The open stopped with a sentence the person reads in the same surface.
    Failed {
        /// The file the person asked to open.
        path: PathBuf,
        /// The refusal the reader or the first evaluation reported.
        error: String,
    },
}

/// The worker of one open in flight and the stage it last reported.
pub(crate) struct Loading {
    path: PathBuf,
    stage: OpeningStage,
    cancel: Arc<AtomicBool>,
    inbox: Receiver<Message>,
    thread: Option<JoinHandle<()>>,
}

/// One answer the worker sends the frame boundary.
enum Message {
    /// The stage moved while the scene is still being prepared.
    Stage(OpeningStage),
    /// The prepared scene is ready, or the open failed with the sentence to show.
    Ready(Box<Result<Prepared, String>>),
}

/// What the frame boundary found when it polled a finished open.
pub(crate) struct Polled {
    /// The file that was opened.
    pub(crate) path: PathBuf,
    /// The prepared document, or the refusal to show in the opening surface.
    pub(crate) result: Result<Prepared, String>,
}

impl Opening {
    /// Starts the worker that reads and prepares `path`, with the workspace snapshots and the
    /// defaults the document is built from.
    pub(crate) fn start(path: &Path, workspace: Workspace, reader: SceneReader) -> Self {
        let (sender, inbox) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let thread_path = path.to_path_buf();
        let spawned = thread::Builder::new().name("z3l-open-scene".to_owned()).spawn(move || {
            let cancelled = || flag.load(Ordering::Relaxed);
            let result = {
                let mut report = |stage: OpeningStage| {
                    if !flag.load(Ordering::Relaxed) {
                        let _ = sender.send(Message::Stage(stage));
                    }
                };
                crate::document::Document::prepare_open(&thread_path, workspace, &reader, &mut report, &cancelled)
            };
            if flag.load(Ordering::Relaxed) {
                return;
            }
            let _ = sender.send(Message::Ready(Box::new(result)));
        });
        match spawned {
            Ok(thread) => Self::Loading(Loading {
                path: path.to_path_buf(),
                stage: OpeningStage::Reading { done: 0, total: None },
                cancel,
                inbox,
                thread: Some(thread),
            }),
            Err(error) => Self::Failed { path: path.to_path_buf(), error: format!("{}: {error}", path.display()) },
        }
    }

    /// The file this open names.
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Loading(loading) => &loading.path,
            Self::Failed { path, .. } => path,
        }
    }

    /// The stage the worker last reported, while the open is still running.
    pub(crate) fn stage(&self) -> Option<OpeningStage> {
        match self {
            Self::Loading(loading) => Some(loading.stage),
            Self::Failed { .. } => None,
        }
    }

    /// Whether the worker is still running.
    pub(crate) fn is_loading(&self) -> bool {
        matches!(self, Self::Loading(_))
    }

    /// Takes the messages the worker left since the last frame, answering the finished open once.
    ///
    /// Stage updates are folded into the state the surface draws; a ready document or a refusal is
    /// answered once and taken out of the channel, so the frame boundary can install it (X156).
    pub(crate) fn poll(&mut self) -> Option<Polled> {
        let Self::Loading(loading) = self else {
            return None;
        };
        loop {
            match loading.inbox.try_recv() {
                Ok(Message::Stage(stage)) => loading.stage = stage,
                Ok(Message::Ready(result)) => {
                    if let Some(thread) = loading.thread.take() {
                        let _ = thread.join();
                    }
                    return Some(Polled { path: loading.path.clone(), result: *result });
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    if let Some(thread) = loading.thread.take() {
                        let _ = thread.join();
                    }
                    return Some(Polled {
                        path: loading.path.clone(),
                        result: Err("the scene reader stopped before the scene was ready".to_owned()),
                    });
                }
            }
        }
    }

    /// Asks the worker to stop and lets it go without waiting for a long evaluation to finish.
    ///
    /// The flag is read at every chunk and stage boundary, and the receiver drops with the state, so
    /// a result the worker still finishes is discarded and never reaches a tab (X156).
    pub(crate) fn cancel(&mut self) {
        if let Self::Loading(loading) = self {
            loading.cancel.store(true, Ordering::Relaxed);
            loading.thread.take();
        }
    }
}
