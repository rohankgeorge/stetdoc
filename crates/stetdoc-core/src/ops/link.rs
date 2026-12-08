//! `link`: a link put on text, pointed somewhere else, or taken off (decision 0032).
//!
//! The text is the payload's range, or, with none, the paragraph's only link. Text inside one link names that whole link, as
//! compare widens a changed link to the whole of it (decision 0022): `url` or `anchor` points it somewhere else and `remove`
//! takes it off. Text in no link becomes a link with `url` or `anchor`. Text partly in a link, or in two, is refused, and so
//! is a `HYPERLINK` field, which is not written as an ordinary link. The address is written as Word writes one
//! (`api::link::link_address`); an anchor names a bookmark the document has. The compiler writes the change: tracked, as a
//! deletion of the old text and an insertion of the same text with the new link; untracked; or, with manual markup, the old
//! text struck through and the new underlined after it.

use super::context::{Context, Done, SideEffect};
use super::manual;
use super::names::Refs;
use super::target::{self, Within, warning};
use crate::api::error::{ErrorCode, StetError};
use crate::api::link::{link_address, same_link_address};
use crate::api::op::LinkOp;
use crate::api::view::WarningCode;
use crate::revisions::compiler::Compiler;
use crate::revisions::link_op::{LinkSpan, LinkTo};
use std::ops::Range;

fn invalid(message: impl Into<String>) -> StetError {
    StetError::new(ErrorCode::InvalidPayload, message)
}

/// `link`: the link on the text `op` names becomes the one it asks for.
pub(super) fn link(
    c: &mut Compiler<'_, '_>,
    cx: &Context<'_>,
    base: &Refs<'_>,
    op: &LinkOp,
) -> Result<Done, StetError> {
    let key = target::block(c.tx(), base, &op.r#ref)?;
    let para = target::paragraph(c.tx(), &key, &op.r#ref)?;
    let to = destination(c, op)?;
    let links = c.paragraph_links(&key)?;
    let within = Within {
        find: op.find.as_deref(),
        occurrence: op.occurrence,
        start: op.start,
        end: op.end,
    };
    let mut done = Done::naming(&[&key]);
    let (range, current) = if within.is_whole() {
        only_link(&links, &para.text, &op.r#ref)?
    } else {
        let found = target::range(c.tx(), &para, &op.r#ref, &within, cx.unit)?;
        if found.loose {
            done.warnings.push(warning(
                WarningCode::FindMatchedLoosely,
                c.tx(),
                Some(&key),
                "`find` matched only after curly and straight quotes were treated as equal.",
            ));
        }
        if found.range.is_empty() {
            return Err(invalid("the range is empty: name the text to link."));
        }
        subject(&links, found.range, &para.text, &op.r#ref)?
    };
    if current.as_ref().is_some_and(|l| l.field) {
        return Err(StetError::new(
            ErrorCode::Unsupported,
            format!(
                "the link at characters {}..{} of {} is a HYPERLINK field, which `link` does not change.",
                range.start, range.end, op.r#ref
            ),
        )
        .with_next("Change the field's address in Word, or leave this link as it is."));
    }
    if current.is_none() && to == LinkTo::Unlinked {
        return Err(StetError::new(
            ErrorCode::NotFound,
            format!(
                "\"{}\" in {} is in no link, so there is none to remove.",
                slice(&para.text, &range),
                op.r#ref
            ),
        )
        .with_next(
            "Name text inside the link to remove, or leave `ref` alone to act on its only link.",
        ));
    }
    if current.as_ref().is_some_and(|l| points_at(l, &to)) {
        done.warnings.push(warning(
            WarningCode::NoChange,
            c.tx(),
            Some(&key),
            format!(
                "link {} changed nothing: the link already points there.",
                op.r#ref
            ),
        ));
        return Ok(done);
    }
    let before = c.tx().changed_parts();
    let effects = manual::link(c, cx, &key, range, &to, &mut done.marked)?;
    done.effects.extend(effects);
    // A new address is a new relationship, written to the paragraph's part's relationships, and to the content types when that
    // part of relationships is new. No block covers either, so the operation declares them for the scope guard.
    for part in c.tx().changed_parts() {
        if !before.contains(&part) && (part.ends_with(".rels") || &*part == "[Content_Types].xml") {
            done.side_effects.push(SideEffect {
                part: part.to_string(),
                why: "a hyperlink relationship was added".to_string(),
                styles: None,
            });
        }
    }
    Ok(done)
}

/// What the payload asks the link to become.
fn destination(c: &Compiler<'_, '_>, op: &LinkOp) -> Result<LinkTo, StetError> {
    match (&op.url, &op.anchor, op.remove) {
        (Some(url), None, None) => {
            let address = link_address(url);
            if address.is_empty() {
                return Err(invalid(
                    "`url` is empty: give the address the link points at.",
                ));
            }
            Ok(LinkTo::Url(address))
        }
        (None, Some(name), None) => {
            let name = name.trim();
            if c.tx().parts().bookmarks()?.block(name).is_none() {
                return Err(StetError::new(
                    ErrorCode::NotFound,
                    format!("the document has no bookmark named \"{name}\"."),
                )
                .with_next("Name a bookmark the document has, or link to an address with `url`."));
            }
            Ok(LinkTo::Anchor(name.to_string()))
        }
        (None, None, Some(true)) => Ok(LinkTo::Unlinked),
        (None, None, Some(false)) => Err(invalid(
            "`remove` is true or left out: give `url` or `anchor` to point the link somewhere.",
        )),
        _ => Err(invalid("give exactly one of `url`, `anchor` and `remove`.")),
    }
}

/// True when the link already points where `to` asks.
fn points_at(link: &LinkSpan, to: &LinkTo) -> bool {
    match to {
        LinkTo::Url(url) => {
            link.anchor.is_none()
                && link
                    .url
                    .as_deref()
                    .is_some_and(|u| same_link_address(u, url))
        }
        LinkTo::Anchor(name) => link.url.is_none() && link.anchor.as_deref() == Some(name),
        LinkTo::Unlinked => false,
    }
}

/// The characters `range` of `text`.
fn slice(text: &str, range: &Range<usize>) -> String {
    text.chars().skip(range.start).take(range.len()).collect()
}

/// The links of a paragraph, one per line, for a message.
fn listed(links: &[&LinkSpan], text: &str) -> String {
    links
        .iter()
        .map(|l| {
            let to = match (&l.url, &l.anchor, l.field) {
                (_, _, true) => "a HYPERLINK field".to_string(),
                (Some(u), _, _) => u.clone(),
                (None, Some(a), _) => format!("bookmark {a}"),
                (None, None, _) => "nowhere".to_string(),
            };
            format!(
                "characters {}..{} \"{}\" -> {to}",
                l.range.start,
                l.range.end,
                slice(text, &l.range)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The paragraph's only link, for a payload that names no text.
fn only_link(
    links: &[LinkSpan],
    text: &str,
    name: &str,
) -> Result<(Range<usize>, Option<LinkSpan>), StetError> {
    match links {
        [] => Err(
            StetError::new(ErrorCode::NotFound, format!("{name} has no link."))
                .with_next("Name the text to link with `find`, or `start` and `end`."),
        ),
        [one] => Ok((one.range.clone(), Some(one.clone()))),
        many => Err(StetError::new(
            ErrorCode::AmbiguousMatch,
            format!(
                "{name} has {} links: {}.",
                many.len(),
                listed(&many.iter().collect::<Vec<_>>(), text)
            ),
        )
        .with_next("Name the link's text with `find`, or `start` and `end`.")),
    }
}

/// What a range names: the whole of the one link it lies in, or itself when it touches no link.
fn subject(
    links: &[LinkSpan],
    range: Range<usize>,
    text: &str,
    name: &str,
) -> Result<(Range<usize>, Option<LinkSpan>), StetError> {
    let touching: Vec<&LinkSpan> = links
        .iter()
        .filter(|l| l.range.start < range.end && range.start < l.range.end)
        .collect();
    match touching.as_slice() {
        [] => Ok((range, None)),
        [one] if one.range.start <= range.start && range.end <= one.range.end => {
            Ok((one.range.clone(), Some((*one).clone())))
        }
        some => Err(invalid(format!(
            "characters {}..{} of {name} are partly in a link, or in more than one: {}.",
            range.start,
            range.end,
            listed(some, text)
        ))
        .with_next("Name text inside one link, or text in none.")),
    }
}
