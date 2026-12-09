//! `stetdoc relink`: each link to OLD, found in the document as it reads now, points to NEW, as tracked changes, in one edit
//! built from `Document::links` and applied with `edit(Edit::ops)`, all or nothing (decision 0032).
//!
//! OLD matches a link's address as `same_link_address` compares two addresses, so an address can be given as Word shows it
//! or as a path. Each link becomes a `link` operation on its paragraph's ref, by its offsets in the Final text, with NEW as
//! its `url`; the operations on one paragraph go from its end to its start. A NEW that names a file is looked for, a relative
//! one from the folder the document is written to, and one that is not there is a `link_target_missing` warning, not a
//! refusal: a document is often linked before the file it points at is in place.

use super::apply::{Made, Where, apply};
use super::find::{place_words, scope_of};
use crate::cli::RelinkArgs;
use crate::output::{Failure, Outcome};
use serde_json::json;
use std::path::{Path, PathBuf};
use stetdoc_core::{
    Batch, Document, Edit, ErrorCode, Link, LinkOp, Op, Stamp, StetError, link_address,
    link_file_path, same_link_address,
};

/// How many links a message lists before it says how many more there are.
const LISTED: usize = 10;

/// Runs `relink`.
pub fn run(args: &RelinkArgs) -> Result<Outcome, Failure> {
    if !args.pairs.len().is_multiple_of(2) {
        return Err(Failure::usage(
            format!(
                "relink takes OLD NEW pairs, and {} addresses were given, so the last OLD has no NEW.",
                args.pairs.len()
            ),
            "Give a NEW address after each OLD.",
        ));
    }
    let at = Where {
        input: &args.input,
        output: args.output.as_ref(),
        in_place: args.in_place,
        dry_run: args.dry_run,
    };
    let folder = folder_of(args);
    apply(&at, &args.stamp, |doc, stamp| {
        make(args, doc, stamp, &folder)
    })
}

/// The folder the document is written to, from which a relative link is followed: that of -o, or that of the input (a .docx
/// is written beside itself, and a working copy packs beside itself).
fn folder_of(args: &RelinkArgs) -> PathBuf {
    let path = args.output.as_ref().unwrap_or(&args.input);
    let folder = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    dunce::canonicalize(&folder).unwrap_or(folder)
}

/// One link on one line: its ref, its clause, its text and its address.
fn line(link: &Link) -> String {
    let clause = link
        .clause
        .as_ref()
        .map_or_else(String::new, |c| format!(" (clause {c})"));
    format!(
        "  {}{clause} {:?} -> {}",
        link.block,
        link.text,
        link.url.as_deref().unwrap_or("")
    )
}

/// The links, a line each, up to `LISTED`, then how many more there are.
fn lines<'a>(links: impl ExactSizeIterator<Item = &'a Link>) -> String {
    let count = links.len();
    let mut out: Vec<String> = links.take(LISTED).map(line).collect();
    if count > LISTED {
        out.push(format!("  and {} more", count - LISTED));
    }
    out.join("\n")
}

/// Where the links of one OLD are, on one line.
fn summary(hits: &[&Link]) -> String {
    match hits {
        [one] => format!("once, at {}", one.block),
        many => {
            let mut blocks: Vec<&str> = Vec::new();
            for l in many {
                if !blocks.contains(&l.block.as_str()) {
                    blocks.push(&l.block);
                }
            }
            format!(
                "{} links, in {} block{}: {}",
                many.len(),
                blocks.len(),
                if blocks.len() == 1 { "" } else { "s" },
                blocks.join(", ")
            )
        }
    }
}

/// The warning for a NEW that names a file that is not there, or `None`.
fn missing_target(new: &str, folder: &Path) -> Option<String> {
    let written = link_address(new);
    let path = PathBuf::from(link_file_path(&written)?);
    let full = if path.is_absolute() || path.to_string_lossy().starts_with("\\\\") {
        path
    } else {
        folder.join(path)
    };
    if full.exists() {
        return None;
    }
    Some(format!(
        "warning link_target_missing: {written} names {}, which is not there now. The links point to it all the same.",
        full.display()
    ))
}

fn make(args: &RelinkArgs, doc: &Document, stamp: Stamp, folder: &Path) -> Result<Made, Failure> {
    let scope = scope_of(args.range.as_ref(), &args.clause)?;
    let place = place_words(&scope);
    let links = doc.links(&scope)?.links;
    let pairs: Vec<(&String, &String)> = args
        .pairs
        .chunks(2)
        .filter_map(|p| match p {
            [old, new] => Some((old, new)),
            _ => None,
        })
        .collect();
    let several = pairs.len() > 1;
    let mut problems: Vec<(ErrorCode, String)> = Vec::new();
    let mut found: Vec<(usize, &String, &String, Vec<&Link>)> = Vec::new();
    for (i, (old, new)) in pairs.iter().enumerate() {
        let label = if several {
            format!("pair {}: ", i + 1)
        } else {
            String::new()
        };
        if old.trim().is_empty() || new.trim().is_empty() {
            return Err(Failure::usage(
                format!(
                    "{label}an address is empty, and relink points a link from one address to another."
                ),
                "Give both addresses. To take a link off and keep its text, use stetdoc edit with {\"op\":\"link\",\"ref\":...,\"remove\":true}.",
            ));
        }
        let hits: Vec<&Link> = links
            .iter()
            .filter(|l| l.url.as_deref().is_some_and(|u| same_link_address(u, old)))
            .collect();
        let count = hits.len();
        if count == 0 {
            let mut text = format!("{label}no link{place} points to {old:?}.");
            let others: Vec<&Link> = links.iter().filter(|l| l.url.is_some()).collect();
            if !others.is_empty() {
                text.push_str(&format!(
                    " The links{place} point to:\n{}",
                    lines(others.into_iter())
                ));
            }
            problems.push((ErrorCode::NotFound, text));
        } else if let Some(field) = hits.iter().find(|l| l.field) {
            problems.push((
                ErrorCode::Unsupported,
                format!(
                    "{label}the link to {old:?} at {} is a HYPERLINK field, which relink does not change:\n{}",
                    field.block,
                    line(field)
                ),
            ));
        } else if !args.all {
            match args.expect {
                Some(n) if count != n as usize => problems.push((
                    ErrorCode::CountMismatch,
                    format!(
                        "{label}{count} link{}{place} point to {old:?}, not {n}:\n{}",
                        if count == 1 { "" } else { "s" },
                        lines(hits.iter().copied())
                    ),
                )),
                None if count > 1 => problems.push((
                    ErrorCode::AmbiguousMatch,
                    format!(
                        "{label}{count} links{place} point to {old:?}, and there must be one:\n{}",
                        lines(hits.iter().copied())
                    ),
                )),
                _ => {}
            }
        }
        found.push((i, old, new, hits));
    }
    if let Some((code, _)) = problems.first() {
        let next = match code {
            ErrorCode::AmbiguousMatch => {
                "Nothing was applied, so retry at once: to point every one to NEW, pass --all; to pick one, pass --range with its ref."
            }
            ErrorCode::CountMismatch => {
                "Nothing was applied. Check the links listed, then pass the count they show with --expect, or limit the search with --range or --clause."
            }
            ErrorCode::Unsupported => {
                "Nothing was applied. Change the field's address in Word, or leave its block out with --range or --clause."
            }
            _ => {
                "Nothing was applied. Give OLD as one of the addresses listed (stetdoc view FILE shows each link), or widen --range or --clause."
            }
        };
        let code = *code;
        let text: Vec<String> = problems.into_iter().map(|(_, t)| t).collect();
        return Err(Failure::Core(
            StetError::new(code, text.join("\n")).with_next(next),
        ));
    }
    // Every link, grouped by paragraph in the order the paragraphs were first found, each group from its end to its start.
    let mut places: Vec<(String, u32, u32, usize)> = Vec::new();
    for (i, _, _, hits) in &found {
        for l in hits {
            places.push((l.block.clone(), l.start, l.end, *i));
        }
    }
    let mut order: Vec<String> = Vec::new();
    for (block, ..) in &places {
        if !order.contains(block) {
            order.push(block.clone());
        }
    }
    places.sort_by(|a, b| {
        let at = |x: &String| order.iter().position(|o| o == x);
        at(&a.0).cmp(&at(&b.0)).then(b.1.cmp(&a.1))
    });
    for pair in places.windows(2) {
        if let [a, b] = pair
            && a.0 == b.0
            && a.1 == b.1
        {
            return Err(Failure::usage(
                format!(
                    "pairs {} and {} both match the link at {}, and one link cannot point to two addresses.",
                    b.3.min(a.3) + 1,
                    b.3.max(a.3) + 1,
                    a.0
                ),
                "Give one pair for that link.",
            ));
        }
    }
    let ops: Vec<Op> = places
        .iter()
        .map(|(block, start, end, i)| {
            let new = found
                .get(*i)
                .map(|(_, _, new, _)| (*new).clone())
                .unwrap_or_default();
            Op::Link(LinkOp {
                r#ref: block.clone(),
                url: Some(new),
                anchor: None,
                remove: None,
                find: None,
                occurrence: None,
                start: Some(*start),
                end: Some(*end),
            })
        })
        .collect();
    let markup = super::edit::markup(args.manual, args.manual_color);
    let mut edit = Edit::ops(Batch::new(doc.base(), ops), stamp).markup(markup);
    if args.dry_run {
        edit = edit.dry_run();
    }
    let mut head: Vec<String> = found
        .iter()
        .map(|(_, old, new, hits)| {
            format!(
                "relink {old:?} to {:?}: {}",
                link_address(new),
                summary(hits)
            )
        })
        .collect();
    let warnings: Vec<String> = found
        .iter()
        .filter_map(|(_, _, new, _)| missing_target(new, folder))
        .collect();
    head.extend(warnings.iter().cloned());
    let json_pairs: Vec<serde_json::Value> = found
        .iter()
        .map(|(_, old, new, hits)| {
            json!({
                "old": old,
                "new": link_address(new),
                "count": hits.len(),
                "links": hits.iter().map(|l| json!({
                    "block": l.block,
                    "start": l.start,
                    "end": l.end,
                    "text": l.text,
                    "url": l.url,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(Made {
        edit,
        head: Some(head.join("\n")),
        extra: vec![
            ("found", serde_json::Value::Array(json_pairs)),
            ("link_warnings", json!(warnings)),
        ],
    })
}
