//! `links`: every link in the paragraphs of a scope, with its text and where it points, so that a caller can name each with
//! a `link` operation against the same state (decision 0032). The walk is that of `occurrences`.

use super::place::Placer;
use super::select::{Selected, clauses_scope, range_scope, story_scope};
use crate::api::error::{ErrorCode, StetError};
use crate::api::link::{Link, Links};
use crate::api::view::{Mode, Scope, StoryName};
use crate::revisions::link_op::link_spans;
use crate::state::{PartsView, State};
use crate::wordml::{BlockKind, StoryKind};

/// Every link in the paragraphs `scope` selects, in document order. `Scope::Auto` is the body, the notes and the headers and
/// footers; `Range`, `Clause` and `Story` select as a view does; any other scope is `invalid_payload`.
pub(crate) fn links(state: &State, scope: &Scope) -> Result<Links, StetError> {
    let parts = state.parts();
    let selections = match scope {
        Scope::Auto => [StoryName::Body, StoryName::Notes, StoryName::Headers]
            .into_iter()
            .map(|name| story_scope(&parts, Mode::Final, name))
            .collect::<Result<Vec<_>, _>>()?,
        Scope::Story(name) => vec![story_scope(&parts, Mode::Final, *name)?],
        Scope::Range { from, to } => vec![range_scope(
            &parts,
            state,
            Mode::Final,
            from,
            to.as_deref(),
        )?],
        Scope::Clause(texts) => vec![clauses_scope(&parts, Mode::Final, texts)?],
        _ => {
            return Err(StetError::new(
                ErrorCode::InvalidPayload,
                "links are listed in the whole document, a story, a range or a clause.",
            )
            .with_next("Pass no scope, a range of refs, or a clause number."));
        }
    };
    let index = parts.doc_index()?;
    let mut placer = Placer::new(parts, &index)?;
    let mut links = Vec::new();
    for selected in &selections {
        scan(&parts, &mut placer, selected, &mut links)?;
    }
    Ok(Links {
        base: state.base_token().to_string(),
        links,
    })
}

/// Adds the links of the paragraphs of one selection.
fn scan(
    parts: &PartsView<'_>,
    placer: &mut Placer<'_, '_>,
    selected: &Selected,
    out: &mut Vec<Link>,
) -> Result<(), StetError> {
    for item in &selected.items {
        let Some(source) = selected.sources.get(item.src) else {
            continue;
        };
        let Some(top) = source.tops.get(item.top) else {
            continue;
        };
        let tree = parts.tree(source.part)?;
        let rels = parts.rels(source.part)?;
        let story = story_word(parts.story_kind(source.part).ok());
        for entry in top.first..top.end {
            let Some(block) = source.story.blocks().get(entry) else {
                continue;
            };
            if block.kind != BlockKind::Paragraph {
                continue;
            }
            let Some(paragraph) = source.story.paragraph(tree, entry) else {
                continue;
            };
            let key = source.story.key(block);
            let Some(r) = parts.ref_of(&key) else {
                continue;
            };
            let map = paragraph.map();
            let spans = link_spans(&map, tree, &rels);
            if spans.is_empty() {
                continue;
            }
            let text: Vec<char> = map.text(Mode::Final).chars().collect();
            let place = placer.place(source.part, &source.story, entry)?;
            let clause = place.clause.map(|c| c.full.clone());
            for span in spans {
                out.push(Link {
                    block: r.to_string(),
                    story: story.to_string(),
                    clause: clause.clone(),
                    start: u32::try_from(span.range.start).unwrap_or(u32::MAX),
                    end: u32::try_from(span.range.end).unwrap_or(u32::MAX),
                    text: text
                        .get(span.range.clone())
                        .unwrap_or_default()
                        .iter()
                        .collect(),
                    url: span.url,
                    anchor: span.anchor,
                    field: span.field,
                });
            }
        }
    }
    Ok(())
}

/// The name of a story kind, as a `Link` carries it.
fn story_word(kind: Option<StoryKind>) -> &'static str {
    match kind {
        Some(StoryKind::Header | StoryKind::Footer) => "headers",
        Some(StoryKind::Footnotes | StoryKind::Endnotes) => "notes",
        Some(StoryKind::Comments) => "comments",
        Some(StoryKind::Body) | None => "body",
    }
}
