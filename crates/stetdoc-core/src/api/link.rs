//! What `Document::links` returns (decision 0032). The forms of a link's address are in `wordml::link_address`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One link of a paragraph's Final text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Link {
    /// The ref of the paragraph.
    pub block: String,
    /// The story: `body`, `notes`, `headers` or `comments`.
    pub story: String,
    /// The full label of the clause the paragraph is, or whose own text it is, as an occurrence names it.
    pub clause: Option<String>,
    /// The first character of the link's text, as an offset in the paragraph's Final text.
    pub start: u32,
    /// One past the last character of the link's text.
    pub end: u32,
    /// The link's text.
    pub text: String,
    /// The address it points at, as the document writes it, for a link to a web page or a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The bookmark it points at, for a link inside the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// True for a `HYPERLINK` field, which the `link` operation does not change, rather than an ordinary link.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub field: bool,
}

/// Every link in a scope, at one state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Links {
    /// The base token of the state the answer describes.
    pub base: String,
    /// Every link, in document order.
    pub links: Vec<Link>,
}
