//! Vault engine: parsing, indexing, link resolution and search. No UI code.

mod base;
mod dataview;
pub mod dates;
mod document;
mod html;
mod index;
mod ops;
mod parse;
mod props;
mod search;
mod spans;
mod store;
pub mod tasks;
mod tidy;

pub use base::{Base, Column, Group, Line, Link as BaseLink, Table, Val, View};
pub use dataview::{Shown, dataview};
pub use document::{Align, Block, Inline, Item, Look, Section, Target, Footnote, analyse, body_start, document, document_with, sections};
pub use index::{Backlink, Entry, Index, vault_id};
pub use ops::{LinkPath, Links, Renamed, create_folder, fill_template, is_note, rename, trash};
pub use parse::{Heading, Link, Note, parse};
pub use props::{Field, Value, field_edit, fields};
pub use search::{Hit, SearchResult, find_all, fuzzy, search};
pub use spans::{Span, Style, spans};
pub use store::{SaveError, Stamp, create, load, save};
pub use tidy::{rename_tag, tidy};
