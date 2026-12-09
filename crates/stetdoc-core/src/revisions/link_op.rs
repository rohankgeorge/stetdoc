//! `set_link`: a hyperlink put on text, pointed somewhere else, or taken off (decision 0032).
//!
//! Word records no change of a link's address, so a tracked edit writes one as `compare` reads it (decision 0022): the text
//! is deleted and the same text inserted in the new state, inside a new `w:hyperlink` or in none, so Accept keeps the new
//! state and Reject the old. The new text is one piece of a replacement, placed by `apply_piece` after every check `replace`
//! runs, written run by run with the formatting of the runs it repeats, and put outside the old link (`out_of_links`). A new
//! external link names its address through a relationship added for it; the old relationship stays while the old link holds
//! its deletion, and goes with its last use when that is accepted, or at once untracked (`links::drop_unused_link_rels`).

use super::compiler::{Compiler, ParaView};
use super::errors::{internal, invalid};
use super::gap::Boundary;
use super::names::{R_S, R_T, W_T, is_w, w_attr, wns};
use super::outcome::Effect;
use super::redline_text::out_of_links;
use super::text::{Piece, final_starts};
use super::tree_ops::{create_w, insert, rpr_of, set_w_attr};
use crate::api::error::{ErrorCode, StetError};
use crate::wordml::{
    BlockKey, ItemKind, Mode, NO_FIELD, NodeId, RelTarget, Rels, TextMap, WrapperKind,
};
use crate::xml::{NodeRef, SpanTree};
use std::ops::Range;
use std::sync::Arc;

/// The type of a hyperlink relationship, Transitional and Strict.
const LINK_T: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const LINK_S: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships/hyperlink";

/// Where a link points after the edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LinkTo {
    /// An external address, as the relationship's target writes it.
    Url(String),
    /// A bookmark of the document.
    Anchor(String),
    /// Nowhere: the text is left with no link.
    Unlinked,
}

/// The new text of a `set_link` piece: its runs, each a text and the `w:rPr` to copy, and what wraps them.
pub(super) struct LinkPlan {
    pub(super) runs: Vec<(String, Option<NodeId>)>,
    pub(super) wrap: Wrap,
    /// The old link's screen tip and target frame (`w:tooltip`, `w:tgtFrame`), which the new link keeps, as Word keeps them
    /// when a link's address is edited.
    pub(super) keep: Vec<(&'static str, String)>,
}

/// What wraps the new text.
pub(super) enum Wrap {
    /// A `w:hyperlink` naming this relationship.
    Rel(String),
    /// A `w:hyperlink` to this bookmark.
    Anchor(String),
    /// Nothing.
    Unlinked,
}

/// One link of a paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkSpan {
    /// Its characters in the paragraph's Final text.
    pub range: Range<usize>,
    /// The external address, as the relationship writes it.
    pub url: Option<String>,
    /// The bookmark it points at.
    pub anchor: Option<String>,
    /// True for a `HYPERLINK` field, which `set_link` does not change, rather than a `w:hyperlink`.
    pub field: bool,
}

/// The links of a paragraph, in the order they start: each `w:hyperlink` over the Final text it holds, and each `HYPERLINK`
/// field over its result.
pub(crate) fn link_spans(map: &TextMap, tree: &SpanTree, rels: &Rels) -> Vec<LinkSpan> {
    let starts = final_starts(map);
    let mut out: Vec<LinkSpan> = Vec::new();
    let mut open: Option<(NodeId, Range<usize>)> = None;
    let mut fields: Vec<(u32, Range<usize>)> = Vec::new();
    for (n, item) in map.items().iter().enumerate() {
        if item.len == 0 || !item.vis.in_mode(Mode::Final) {
            continue;
        }
        let start = starts.get(n).copied().unwrap_or(0);
        let end = start + item.len as usize;
        let link = map
            .context(item.ctx)
            .find(|c| c.kind == WrapperKind::Hyperlink)
            .map(|c| c.node);
        match (&mut open, link) {
            (Some((node, r)), Some(l)) if *node == l => r.end = end,
            _ => {
                if let Some((node, r)) = open.take() {
                    out.push(element_span(tree, rels, node, r));
                }
                open = link.map(|l| (l, start..end));
            }
        }
        let mut cur = (item.field != NO_FIELD).then_some(item.field);
        let mut guard = 0usize;
        while let Some(id) = cur {
            guard += 1;
            match fields.iter_mut().find(|(f, _)| *f == id) {
                Some((_, r)) => *r = r.start.min(start)..r.end.max(end),
                None => fields.push((id, start..end)),
            }
            cur = map
                .fields()
                .iter()
                .find(|f| f.id == id)
                .and_then(|f| f.parent);
            if guard > map.fields().len() {
                break;
            }
        }
    }
    if let Some((node, r)) = open {
        out.push(element_span(tree, rels, node, r));
    }
    for (id, range) in fields {
        let Some(f) = map.fields().iter().find(|f| f.id == id) else {
            continue;
        };
        if let Some((url, anchor)) = field_target(&f.instr) {
            out.push(LinkSpan {
                range,
                url,
                anchor,
                field: true,
            });
        }
    }
    out.sort_by_key(|l| (l.range.start, l.range.end));
    out
}

/// The words of a field instruction, each with whether it was quoted. In a quoted word `\\` is a backslash and `\"` a quote,
/// as Word writes a path such as `"C:\\Work\\a.docx"`.
fn field_words(instr: &str) -> Vec<(String, bool)> {
    let mut words: Vec<(String, bool)> = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = instr.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted && matches!(chars.peek(), Some('\\' | '"')) => {
                cur.extend(chars.next());
            }
            '"' => {
                if quoted {
                    words.push((std::mem::take(&mut cur), true));
                } else if !cur.is_empty() {
                    words.push((std::mem::take(&mut cur), false));
                }
                quoted = !quoted;
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    words.push((std::mem::take(&mut cur), false));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        words.push((cur, quoted));
    }
    words
}

/// The address and the bookmark of a `HYPERLINK` field's instruction, or `None` for another field. The address is the first
/// argument that is no switch; `\l` names the bookmark; `\o`, `\t` and `\m`'s argument are skipped. A switch is a word that
/// starts with a backslash and is not quoted, so a quoted path to a share, `"\\\\server\\a.docx"`, is an address.
fn field_target(instr: &str) -> Option<(Option<String>, Option<String>)> {
    let mut it = field_words(instr).into_iter();
    if !it.next()?.0.eq_ignore_ascii_case("HYPERLINK") {
        return None;
    }
    let (mut url, mut anchor) = (None, None);
    while let Some((w, quoted)) = it.next() {
        if quoted {
            if url.is_none() {
                url = Some(w);
            }
            continue;
        }
        match w.to_ascii_lowercase().as_str() {
            "\\l" => anchor = it.next().map(|(a, _)| a),
            "\\o" | "\\t" => {
                it.next();
            }
            s if s.starts_with('\\') => {}
            _ if url.is_none() => url = Some(w),
            _ => {}
        }
    }
    Some((
        url.filter(|u| !u.is_empty()),
        anchor.filter(|a| !a.is_empty()),
    ))
}

/// A `w:hyperlink`'s address and anchor.
fn element_span(tree: &SpanTree, rels: &Rels, node: NodeId, range: Range<usize>) -> LinkSpan {
    let el = tree.node_ref(node);
    let attr = |local: &str, rel: bool| {
        el.attrs()
            .find(|a| a.local_name() == local && a.namespace().ends_with("/relationships") == rel)
            .map(|a| a.value().into_owned())
    };
    let url = attr("id", true)
        .and_then(|id| rels.get(&id).map(|r| r.target.clone()))
        .and_then(|t| match t {
            RelTarget::External(u) => Some(u),
            RelTarget::Part(p) => Some(p),
            RelTarget::Invalid => None,
        });
    LinkSpan {
        range,
        url,
        anchor: attr("anchor", false).filter(|a| !a.is_empty()),
        field: false,
    }
}

/// True for content that holds only deleted text: a `w:del`, or a link whose text is all in deletions, as the old link is once
/// its text is deleted.
fn only_deleted(n: &NodeRef<'_>) -> bool {
    if is_w(n, "del") {
        return true;
    }
    if !is_w(n, "hyperlink") {
        return false;
    }
    let mut runs = n.children().filter(|c| c.is_element()).peekable();
    runs.peek().is_some() && runs.all(|c| is_w(&c, "del"))
}

/// The boundary moved past the deleted content that follows it, so that new text goes after the text it replaces, as
/// `replace` and Word put an insertion after its deletion.
fn past_deletions(tree: &SpanTree, mut b: Boundary) -> Boundary {
    while let Some(next) = b.before {
        let n = tree.node_ref(next);
        if !only_deleted(&n) {
            break;
        }
        b.before = n.next_sibling().map(|s| s.id());
    }
    b
}

impl Compiler<'_, '_> {
    /// The links of a paragraph (`link_spans`).
    pub(crate) fn paragraph_links(&self, block: &BlockKey) -> Result<Vec<LinkSpan>, StetError> {
        let p = self.paragraph(block)?;
        let view = self.tx.parts();
        let part = view
            .id(&p.part)
            .ok_or_else(|| internal(format!("{} is not a part", p.part)))?;
        let rels = view.rels(part)?;
        Ok(link_spans(&p.map, view.tree(part)?, &rels))
    }

    /// Writes the characters `range` of the paragraph's Final text again with `to` as their link: a new `w:hyperlink` to an
    /// address or a bookmark, or none. Tracked, the old text is deleted and the new inserted beside it, outside the link the
    /// old text was in. With `keep_old` the old text stays and the new is inserted after it, for manual markup. The range is
    /// plain text only, as a link holds it: characters, tabs and line breaks. A refused call has changed nothing but, for an
    /// address, the relationship it added, which names nothing and goes with the transaction.
    pub(crate) fn set_link(
        &mut self,
        block: &BlockKey,
        range: Range<usize>,
        to: &LinkTo,
        keep_old: bool,
    ) -> Result<Effect, StetError> {
        self.begin();
        match self.set_link_inner(block, range, to, keep_old) {
            Ok(()) => Ok(self.end()),
            Err(e) => {
                self.fx = Effect::default();
                Err(e)
            }
        }
    }

    fn set_link_inner(
        &mut self,
        block: &BlockKey,
        range: Range<usize>,
        to: &LinkTo,
        keep_old: bool,
    ) -> Result<(), StetError> {
        // Every check on the paragraph as it is, before the relationship is added.
        {
            let p = self.paragraph(block)?;
            self.check_not_wrapped_away(&p)?;
            let len = p.map.len(Mode::Final);
            if range.start >= range.end || range.end > len {
                return Err(invalid(format!(
                    "the range {}..{} is not text of the paragraph, which has {len} characters",
                    range.start, range.end
                )));
            }
            self.check_editable(&p)?;
            self.link_runs(&p, range.clone())?;
        }
        let wrap = match to {
            LinkTo::Url(target) => {
                if target.trim().is_empty() || target.contains(['\n', '\r', '\t']) {
                    return Err(invalid("a link's address is one line of text"));
                }
                let strict = wns(self.tree_ro(block.part())?) != W_T;
                let id = self.tx.add_relationship(
                    block.part(),
                    if strict { LINK_S } else { LINK_T },
                    target,
                )?;
                Wrap::Rel(id)
            }
            LinkTo::Anchor(name) => {
                if name.trim().is_empty() || name.contains(['\n', '\r', '\t']) {
                    return Err(invalid("a bookmark's name is one line of text"));
                }
                Wrap::Anchor(name.clone())
            }
            LinkTo::Unlinked => Wrap::Unlinked,
        };
        let p = self.paragraph(block)?;
        let runs = self.link_runs(&p, range.clone())?;
        let keep = match wrap {
            Wrap::Unlinked => Vec::new(),
            Wrap::Rel(_) | Wrap::Anchor(_) => self.old_link_attrs(&p, range.clone())?,
        };
        let with: String = runs.iter().map(|(t, _)| t.as_str()).collect();
        let at = if keep_old {
            range.end..range.end
        } else {
            range.clone()
        };
        let piece = Piece {
            start: at.start,
            end: at.end,
            with,
            instr: None,
            link: Some(LinkPlan { runs, wrap, keep }),
        };
        self.preflight(&p, &piece)?;
        let starts = final_starts(&p.map);
        self.apply_piece(&p, &starts, &piece, &at)?;
        self.unwrap_emptied_links(&p)?;
        self.touch(block);
        Ok(())
    }

    /// The text of `range` as runs to write again: each stretch of one run's characters with that run's `w:rPr`. Anything a
    /// link's text cannot be given again as text (a field, a note reference, a picture, a symbol) is refused.
    fn link_runs(
        &self,
        p: &ParaView,
        range: Range<usize>,
    ) -> Result<Vec<(String, Option<NodeId>)>, StetError> {
        let starts = final_starts(&p.map);
        let text: Vec<char> = p.map.text(Mode::Final).chars().collect();
        let tree = self.tree_ro(&p.part)?;
        let mut out: Vec<(String, Option<NodeId>)> = Vec::new();
        let mut last: Option<Option<NodeId>> = None;
        for (n, item) in p.map.items().iter().enumerate() {
            if item.len == 0 || !item.vis.in_mode(Mode::Final) {
                continue;
            }
            let s = starts.get(n).copied().unwrap_or(0);
            let e = s + item.len as usize;
            if e <= range.start || s >= range.end {
                continue;
            }
            // A positional tab reads as a tab but would be written again as an ordinary one, which moves the text after it.
            let plain = matches!(
                item.kind,
                ItemKind::Text | ItemKind::Tab | ItemKind::LineBreak
            ) && !(item.kind == ItemKind::Tab
                && is_w(&tree.node_ref(item.node), "ptab"));
            if !plain || item.field != NO_FIELD {
                return Err(StetError::new(
                    ErrorCode::Unsupported,
                    "this text holds a field, a note reference, a picture, a symbol or a positional tab, and `link` writes \
                     only plain text again (characters, tabs and line breaks).",
                )
                .with_next("Name text with none of those in it, or change the link in Word."));
            }
            let chunk: String = text
                .get(s.max(range.start)..e.min(range.end))
                .unwrap_or_default()
                .iter()
                .collect();
            match out.last_mut() {
                Some((t, _)) if last == Some(item.run) => t.push_str(&chunk),
                _ => out.push((chunk, item.run.and_then(|r| rpr_of(tree, r)))),
            }
            last = Some(item.run);
        }
        if out.is_empty() {
            return Err(invalid("the range holds no text to link"));
        }
        Ok(out)
    }

    /// The screen tip and target frame of the link that holds the start of `range`, if one does.
    fn old_link_attrs(
        &self,
        p: &ParaView,
        range: Range<usize>,
    ) -> Result<Vec<(&'static str, String)>, StetError> {
        let starts = final_starts(&p.map);
        let tree = self.tree_ro(&p.part)?;
        let first = p.map.items().iter().enumerate().find(|(n, item)| {
            let s = starts.get(*n).copied().unwrap_or(0);
            item.len > 0 && item.vis.in_mode(Mode::Final) && s + item.len as usize > range.start
        });
        let link = first.and_then(|(_, item)| {
            p.map
                .context(item.ctx)
                .find(|c| c.kind == WrapperKind::Hyperlink)
                .map(|c| c.node)
        });
        let Some(link) = link else {
            return Ok(Vec::new());
        };
        let el = tree.node_ref(link);
        Ok(["tooltip", "tgtFrame"]
            .into_iter()
            .filter_map(|local| w_attr(&el, local).map(|v| (local, v.into_owned())))
            .collect())
    }

    /// A boundary inside an insertion this transaction wrote, moved out in front of it or after it, or the insertion cut
    /// there: a `w:hyperlink` cannot stand inside a `w:ins`, and the new link's own runs are tracked inside it. Untracked,
    /// the boundary stays only in an insertion of the author's own, and the text would leave it, so that is refused.
    fn out_of_insertions(
        &mut self,
        part: &Arc<str>,
        mut b: Boundary,
    ) -> Result<Boundary, StetError> {
        for _ in 0..64 {
            let (wrapper, grand, before_any, after_any, next) = {
                let tree = self.tree_ro(part)?;
                let n = tree.node_ref(b.parent);
                if !(is_w(&n, "ins") || is_w(&n, "moveTo")) {
                    return Ok(b);
                }
                let grand = n
                    .parent()
                    .map(|g| g.id())
                    .ok_or_else(|| internal("an insertion has no parent"))?;
                let (mut before_any, mut after_any, mut seen) = (false, false, false);
                for c in n.children() {
                    if Some(c.id()) == b.before {
                        seen = true;
                    }
                    if c.is_element() {
                        if seen {
                            after_any = true;
                        } else {
                            before_any = true;
                        }
                    }
                }
                let next = n.next_sibling().map(|s| s.id());
                (n.id(), grand, before_any, after_any, next)
            };
            if !self.tracked() {
                return Err(StetError::new(
                    ErrorCode::Unsupported,
                    "this text is in a tracked insertion, and an untracked `link` would take it out of the insertion.",
                )
                .with_next("Link it tracked, or accept the insertion first."));
            }
            b = if !before_any {
                Boundary {
                    parent: grand,
                    before: Some(wrapper),
                }
            } else if !after_any {
                Boundary {
                    parent: grand,
                    before: next,
                }
            } else {
                let tail = self.split_wrapper(part, wrapper, b.before)?;
                Boundary {
                    parent: grand,
                    before: Some(tail),
                }
            };
        }
        Err(internal("a boundary did not leave its insertion"))
    }

    /// Puts the runs of a `set_link` piece at a settled boundary, outside any link it is at the edge of and outside an
    /// insertion: in a new `w:hyperlink`, whose content is tracked as Word tracks an inserted link, or bare.
    pub(super) fn place_link(
        &mut self,
        part: &Arc<str>,
        boundary: Boundary,
        plan: &LinkPlan,
    ) -> Result<(), StetError> {
        let b = past_deletions(
            self.tree_ro(part)?,
            out_of_links(self.tree_ro(part)?, boundary),
        );
        let b = if matches!(plan.wrap, Wrap::Unlinked) {
            b
        } else {
            let b = self.out_of_insertions(part, b)?;
            past_deletions(self.tree_ro(part)?, out_of_links(self.tree_ro(part)?, b))
        };
        let at = if let Wrap::Unlinked = plan.wrap {
            b
        } else {
            let wns_uri = wns(self.tree_ro(part)?);
            let tree = self.tx.part_mut(part)?;
            let link = create_w(tree, &wns_uri, "hyperlink")?;
            match &plan.wrap {
                Wrap::Rel(id) => {
                    let r = if wns_uri == W_T { R_T } else { R_S };
                    tree.edit().set_attr(link, r, "id", id)?;
                }
                Wrap::Anchor(name) => set_w_attr(tree, link, &wns_uri, "anchor", name)?,
                Wrap::Unlinked => {}
            }
            for (local, value) in &plan.keep {
                set_w_attr(tree, link, &wns_uri, local, value)?;
            }
            set_w_attr(tree, link, &wns_uri, "history", "1")?;
            insert(tree, b.parent, b.before, link)?;
            Boundary {
                parent: link,
                before: None,
            }
        };
        for (text, format) in &plan.runs {
            let run = self.build_run(part, text, *format)?;
            self.place_run(part, at, run)?;
        }
        Ok(())
    }
}
