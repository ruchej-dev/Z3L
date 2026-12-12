//! The header block: the program's version, the preview picture and the article the document is.
//!
//! The header is what a person sees before the geometry: the article's name and code, the fitting's
//! kind in the shop's words and, the one field this reader acts on, the document type. The extension
//! is a file manager's hint and nothing here reads one: a fragment named `.b3d` is a fragment because
//! its header says so (`docs/domain/basis-file.md`).

use crate::basis::{Kind, Node, malformed};
use crate::error::ImportError;

/// The header of a Basis document.
#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    version: Option<i32>,
    thumbnail: Option<Vec<u8>>,
    article: Node,
    file_type: Option<i32>,
}

impl Header {
    /// The program's own version number, when the header states one.
    pub const fn version(&self) -> Option<i32> {
        self.version
    }

    /// The preview picture, a PNG blob in the samples, kept as the bytes the file wrote.
    pub fn thumbnail(&self) -> Option<&[u8]> {
        self.thumbnail.as_deref()
    }

    /// The article node, with the fields this reader does not interpret still on it.
    pub const fn article(&self) -> &Node {
        &self.article
    }

    /// The document's name, `\r`-separated from a shop's label when it carries one.
    pub fn name(&self) -> &str {
        self.article.text("Name").unwrap_or_default()
    }

    /// The article code the document was sold under, when it states one.
    pub fn code(&self) -> Option<&str> {
        self.article.text("Code").filter(|code| !code.is_empty())
    }

    /// The fitting's kind in the shop's words, as the article states it.
    pub fn furn_type(&self) -> Option<&str> {
        self.article.text("FurnType").filter(|kind| !kind.is_empty())
    }

    /// The `FileType` number the article states, which is the document type: `1` a model, `2` a
    /// hardware document and `3` a fragment.
    ///
    /// It is kept as the number the file writes, because the program states more than the three this
    /// reader names — 22 of the owner's 6 883 models state `4`, every one of them a `.fr3d` — and three
    /// documents of an older build state none at all. A reader that renamed one of those to a kind it
    /// knows would be guessing; a person reads the number and the name beside it.
    pub const fn file_type(&self) -> Option<i32> {
        self.file_type
    }

    /// What kind of document this is, when the article's `FileType` is one this reader names.
    pub fn kind(&self) -> Option<Kind> {
        Kind::of(self.file_type?)
    }
}

/// Reads a header block's `Header` root.
pub(crate) fn read(root: Node, block: usize) -> Result<Header, ImportError> {
    let at = root.at();
    let version = root.int("Version");
    let thumbnail = root.blob("Thumbnail").map(<[u8]>::to_vec);
    let Some(article) = root.into_kids().into_iter().find(|kid| kid.name() == "Article") else {
        return Err(malformed(block, at, "the header holds no Article, so the file names no article"));
    };
    let file_type = article.int("FileType");
    Ok(Header { version, thumbnail, article, file_type })
}
