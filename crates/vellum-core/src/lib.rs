//! Vault engine: parsing, indexing, link resolution and search. No UI code.

mod index;
mod parse;
mod search;
mod store;

pub use index::{Backlink, Entry, Index};
pub use parse::{Heading, Link, Note, parse};
pub use search::{Hit, SearchResult, fuzzy, search};
pub use store::{SaveError, Stamp, load, save};
