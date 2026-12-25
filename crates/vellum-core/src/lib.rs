//! Vault engine: parsing, indexing, link resolution and search. No UI code.

mod index;
mod parse;
mod search;
mod spans;
mod store;

pub use index::{Backlink, Entry, Index};
pub use parse::{Heading, Link, Note, parse};
pub use search::{Hit, SearchResult, fuzzy, search};
pub use spans::{Span, Style, spans};
pub use store::{SaveError, Stamp, create, load, save};
