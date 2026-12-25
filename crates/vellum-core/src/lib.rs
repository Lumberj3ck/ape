//! Vault engine: parsing, indexing, link resolution and search. No UI code.

mod document;
mod index;
mod ops;
mod parse;
mod search;
mod spans;
mod store;

pub use document::{Align, Block, Inline, Item, Look, Section, Target, analyse, body_start, document, sections};
pub use index::{Backlink, Entry, Index};
pub use ops::{Renamed, create_folder, fill_template, is_note, link_to, rename, trash};
pub use parse::{Heading, Link, Note, parse};
pub use search::{Hit, SearchResult, fuzzy, search};
pub use spans::{Span, Style, spans};
pub use store::{SaveError, Stamp, create, load, save};
