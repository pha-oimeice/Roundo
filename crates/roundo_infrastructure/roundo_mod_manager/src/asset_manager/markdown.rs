//! CommonMark data for consumers that render or otherwise inspect Markdown assets.

use std::{
    io,
    path::{Path, PathBuf},
};

use pulldown_cmark::Parser;
pub use pulldown_cmark::{Event, HeadingLevel, Tag, TagEnd};

pub struct MarkdownDocument {
    pub events: Vec<Event<'static>>,
}

impl MarkdownDocument {
    pub fn parse(source: &str) -> Self {
        Self {
            events: Parser::new(source).map(Event::into_static).collect(),
        }
    }

    /// Reads a UTF-8 Markdown source. The result does not borrow its source file.
    pub fn load(path: &Path) -> Result<Self, MarkdownLoadError> {
        let bytes = crate::source::read_file(path).map_err(|source| MarkdownLoadError::Read {
            path: path.to_owned(),
            source,
        })?;
        let text = std::str::from_utf8(&bytes).map_err(|source| MarkdownLoadError::Encoding {
            path: path.to_owned(),
            source,
        })?;
        Ok(Self::parse(text))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum MarkdownLoadError {
    #[error("cannot read Markdown asset {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("Markdown asset {} is not UTF-8: {source}", path.display())]
    Encoding {
        path: PathBuf,
        source: std::str::Utf8Error,
    },
}
