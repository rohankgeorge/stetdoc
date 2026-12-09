//! `link` through `Document` (decision 0032): a link pointed somewhere else, put on text and taken off, tracked, untracked
//! and as manual markup; Accept keeping the new link and Reject the old, with the relationships that go with each; the address
//! forms; `Document::links`; and each refusal.

use super::tests_edit::{batch, fails, final_text, run, stamp, text};
use super::*;
use crate::api::edit::Edit;
use crate::api::error::ErrorCode;
use crate::api::options::Markup;
use crate::api::receipt::Receipt;
use crate::api::view::{Mode, WarningCode};
use crate::index::testing::{Fixture, p, px, r};
use crate::wordml::RelTarget;

const OLD: &str = r"file:///C:\Work\Drafts\request%20(draft%201).docx";

/// A run in the Hyperlink character style.
fn styled(text: &str) -> String {
    format!(
        "<w:r><w:rPr><w:rStyle w:val=\"Hyperlink\"/></w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>"
    )
}

/// p1 with one link to `OLD`, p2 with two links (an address and a bookmark), p3 plain text, p4 a `HYPERLINK` field, p5 the
/// bookmark `target`.
fn document() -> Document {
    let body = [
        px(&format!(
            "{}<w:hyperlink r:id=\"rId90\" w:history=\"1\">{}</w:hyperlink>{}",
            r("See "),
            styled("the request"),
            r(" for details.")
        )),
        px(&format!(
            "<w:hyperlink r:id=\"rId91\">{}</w:hyperlink>{}<w:hyperlink w:anchor=\"target\">{}</w:hyperlink>",
            styled("first"),
            r(" and "),
            styled("second")
        )),
        p("Plain text here."),
        px(&format!(
            "{}<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> HYPERLINK \"https://example.com\" </w:instrText></w:r>\
             <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>{}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
            r("Field "),
            styled("link")
        )),
        px(&format!(
            "<w:bookmarkStart w:id=\"7\" w:name=\"target\"/>{}<w:bookmarkEnd w:id=\"7\"/>",
            r("The target.")
        )),
    ]
    .concat();
    let bytes = Fixture::new(&body)
        .external("rId90", OLD)
        .external("rId91", "https://example.com/first")
        .bytes();
    Document::open(bytes, &OpenOptions::default()).unwrap()
}

fn body_xml(doc: &Document) -> String {
    let view = doc.state.parts();
    let id = view.id("word/document.xml").unwrap();
    String::from_utf8(view.tree(id).unwrap().serialize()).unwrap()
}

/// The external targets of the main part's relationships.
fn externals(doc: &Document) -> Vec<String> {
    let view = doc.state.parts();
    let id = view.id("word/document.xml").unwrap();
    view.rels(id)
        .unwrap()
        .iter()
        .filter_map(|r| match &r.target {
            RelTarget::External(u) => Some(u.clone()),
            _ => None,
        })
        .collect()
}

/// The links of a paragraph, as (text, url, anchor).
fn links_of(doc: &Document, block: &str) -> Vec<(String, Option<String>, Option<String>)> {
    doc.links(&Scope::Auto)
        .unwrap()
        .links
        .into_iter()
        .filter(|l| l.block == block)
        .map(|l| (l.text, l.url, l.anchor))
        .collect()
}

fn edit_with(doc: &mut Document, ops: &str, how: impl Fn(Edit) -> Edit) -> Receipt {
    let b = batch(doc, ops);
    doc.edit(how(Edit::ops(b, stamp()))).unwrap()
}

#[test]
fn a_scoped_link_declares_its_new_relationship_and_keeps_to_the_scope() {
    let ops = r#"{"op":"link","ref":"p3","find":"Plain","url":"https://example.com/new"}"#;
    let mut doc = document();
    edit_with(&mut doc, ops, |e| e.scope(vec!["p3".to_string()]));
    assert!(externals(&doc).contains(&"https://example.com/new".to_string()));
    let mut doc = document();
    let b = batch(&doc, ops);
    let e = doc
        .edit(Edit::ops(b, stamp()).scope(vec!["p1".to_string()]))
        .unwrap_err();
    assert_eq!(e.code(), ErrorCode::ScopeViolation, "{e}");
}

fn accept_all(doc: &mut Document) {
    run(doc, r#"{"op":"accept","all":true}"#);
}

fn reject_all(doc: &mut Document) {
    run(doc, r#"{"op":"reject","all":true}"#);
}

#[test]
fn links_lists_each_link_with_its_text_and_where_it_points() {
    let doc = document();
    let all = doc.links(&Scope::Auto).unwrap();
    let seen: Vec<_> = all
        .links
        .iter()
        .map(|l| (l.block.as_str(), l.text.as_str(), l.start, l.end, l.field))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("p1", "the request", 4, 15, false),
            ("p2", "first", 0, 5, false),
            ("p2", "second", 10, 16, false),
            ("p4", "link", 6, 10, true),
        ]
    );
    assert_eq!(all.links[0].url.as_deref(), Some(OLD));
    assert_eq!(all.links[2].anchor.as_deref(), Some("target"));
    assert_eq!(all.base, doc.base());
}

#[test]
fn a_tracked_link_change_writes_the_text_again_in_a_new_link_and_accept_keeps_it() {
    let mut doc = document();
    let receipt = run(
        &mut doc,
        r#"{"op":"link","ref":"p1","url":"Drafts\\request (draft 2).docx"}"#,
    );
    assert!(receipt.operations[0].changed);
    assert_eq!(final_text(&doc, "p1"), "See the request for details.");
    assert_eq!(
        text(&doc, "p1", Mode::Original),
        "See the request for details."
    );
    let new = "Drafts/request%20(draft%202).docx";
    assert_eq!(
        links_of(&doc, "p1"),
        vec![("the request".to_string(), Some(new.to_string()), None)]
    );
    assert!(externals(&doc).contains(&new.to_string()));
    assert!(externals(&doc).contains(&OLD.to_string()));
    let xml = body_xml(&doc);
    // The old link holds the deletion; the new link, after it, holds the insertion, in the Hyperlink style.
    let old_at = xml.find("r:id=\"rId90\"").unwrap();
    let del = xml
        .find("<w:delText xml:space=\"preserve\">the request</w:delText>")
        .unwrap();
    let ins = xml.find("<w:ins ").unwrap();
    assert!(old_at < del && del < ins, "{xml}");
    let new_link = xml[..ins].rfind("<w:hyperlink ").unwrap();
    assert!(new_link > del, "{xml}");
    let tail = &xml[new_link..];
    assert!(tail.contains("w:history=\"1\""), "{tail}");
    assert!(
        tail.split("</w:hyperlink>")
            .next()
            .unwrap()
            .contains("<w:rStyle w:val=\"Hyperlink\"/>"),
        "{tail}"
    );
    accept_all(&mut doc);
    assert_eq!(final_text(&doc, "p1"), "See the request for details.");
    assert_eq!(
        links_of(&doc, "p1"),
        vec![("the request".to_string(), Some(new.to_string()), None)]
    );
    assert!(!externals(&doc).contains(&OLD.to_string()));
}

#[test]
fn reject_gives_back_the_old_link_and_drops_the_new_address() {
    let mut doc = document();
    let before = body_xml(&doc);
    run(
        &mut doc,
        r#"{"op":"link","ref":"p1","url":"https://example.com/new"}"#,
    );
    reject_all(&mut doc);
    assert_eq!(body_xml(&doc), before);
    assert_eq!(
        links_of(&doc, "p1"),
        vec![("the request".to_string(), Some(OLD.to_string()), None)]
    );
    assert!(!externals(&doc).contains(&"https://example.com/new".to_string()));
}

#[test]
fn an_untracked_link_change_leaves_one_link_and_no_revision() {
    let mut doc = document();
    let receipt = edit_with(
        &mut doc,
        r#"{"op":"link","ref":"p1","url":"C:\\Work\\Drafts\\request (draft 2).docx"}"#,
        Edit::untracked,
    );
    assert!(receipt.operations[0].changed);
    let new = "file:///C:/Work/Drafts/request%20(draft%202).docx";
    assert_eq!(
        links_of(&doc, "p1"),
        vec![("the request".to_string(), Some(new.to_string()), None)]
    );
    let xml = body_xml(&doc);
    assert!(
        !xml.contains("<w:ins ") && !xml.contains("<w:del "),
        "{xml}"
    );
    assert_eq!(xml.matches("<w:hyperlink ").count(), 3, "{xml}");
    assert!(!externals(&doc).contains(&OLD.to_string()));
    assert_eq!(final_text(&doc, "p1"), "See the request for details.");
}

#[test]
fn manual_markup_strikes_the_old_link_and_underlines_the_new_after_it() {
    let mut doc = document();
    let receipt = edit_with(
        &mut doc,
        r#"{"op":"link","ref":"p1","url":"https://example.com/new"}"#,
        |e| e.markup(Markup::Manual),
    );
    assert_eq!(
        final_text(&doc, "p1"),
        "See the requestthe request for details."
    );
    assert_eq!(
        links_of(&doc, "p1"),
        vec![
            ("the request".to_string(), Some(OLD.to_string()), None),
            (
                "the request".to_string(),
                Some("https://example.com/new".to_string()),
                None
            ),
        ]
    );
    let xml = body_xml(&doc);
    assert!(
        !xml.contains("<w:ins ") && !xml.contains("<w:del "),
        "{xml}"
    );
    assert!(
        xml.contains("<w:strike/>") && xml.contains("<w:u w:val=\"single\"/>"),
        "{xml}"
    );
    assert_eq!(receipt.operations.len(), 1);
}

#[test]
fn remove_takes_the_link_off_and_keeps_the_text() {
    let mut doc = document();
    run(&mut doc, r#"{"op":"link","ref":"p1","remove":true}"#);
    assert_eq!(final_text(&doc, "p1"), "See the request for details.");
    assert!(links_of(&doc, "p1").is_empty());
    accept_all(&mut doc);
    assert!(links_of(&doc, "p1").is_empty());
    assert!(!externals(&doc).contains(&OLD.to_string()));
    assert!(!body_xml(&doc).contains("rId90"));
}

#[test]
fn text_in_no_link_becomes_a_link_to_an_address_or_a_bookmark() {
    let mut doc = document();
    run(
        &mut doc,
        r#"{"op":"link","ref":"p3","find":"Plain","url":"https://example.com/plain"},
           {"op":"link","ref":"p3","find":"here","anchor":"target"}"#,
    );
    assert_eq!(final_text(&doc, "p3"), "Plain text here.");
    assert_eq!(
        links_of(&doc, "p3"),
        vec![
            (
                "Plain".to_string(),
                Some("https://example.com/plain".to_string()),
                None
            ),
            ("here".to_string(), None, Some("target".to_string())),
        ]
    );
    reject_all(&mut doc);
    assert!(links_of(&doc, "p3").is_empty());
    assert_eq!(final_text(&doc, "p3"), "Plain text here.");
}

#[test]
fn text_inside_a_link_names_the_whole_link() {
    let mut doc = document();
    run(
        &mut doc,
        r#"{"op":"link","ref":"p2","find":"irs","anchor":"target"}"#,
    );
    assert_eq!(
        links_of(&doc, "p2"),
        vec![
            ("first".to_string(), None, Some("target".to_string())),
            ("second".to_string(), None, Some("target".to_string())),
        ]
    );
    assert_eq!(final_text(&doc, "p2"), "first and second");
}

#[test]
fn the_same_address_in_another_form_changes_nothing() {
    let mut doc = document();
    let before = body_xml(&doc);
    let receipt = run(
        &mut doc,
        r#"{"op":"link","ref":"p1","url":"c:/Work/Drafts/request (draft 1).docx"}"#,
    );
    assert!(!receipt.operations[0].changed);
    assert!(
        receipt
            .warnings
            .iter()
            .any(|w| w.code == WarningCode::NoChange)
    );
    assert_eq!(body_xml(&doc), before);
}

#[test]
fn each_refusal_names_what_is_wrong() {
    let cases = [
        // Two links and no text named.
        (
            r#"{"op":"link","ref":"p2","url":"https://x.example"}"#,
            ErrorCode::AmbiguousMatch,
        ),
        // No link and no text named.
        (
            r#"{"op":"link","ref":"p3","url":"https://x.example"}"#,
            ErrorCode::NotFound,
        ),
        // Text partly in a link.
        (
            r#"{"op":"link","ref":"p1","find":"See the","url":"https://x.example"}"#,
            ErrorCode::InvalidPayload,
        ),
        // Text across two links.
        (
            r#"{"op":"link","ref":"p2","find":"first and second","url":"https://x.example"}"#,
            ErrorCode::InvalidPayload,
        ),
        // Nothing to remove.
        (
            r#"{"op":"link","ref":"p3","find":"Plain","remove":true}"#,
            ErrorCode::NotFound,
        ),
        // A HYPERLINK field.
        (
            r#"{"op":"link","ref":"p4","url":"https://x.example"}"#,
            ErrorCode::Unsupported,
        ),
        // A bookmark the document does not have.
        (
            r#"{"op":"link","ref":"p1","anchor":"missing"}"#,
            ErrorCode::NotFound,
        ),
        // `remove` false.
        (
            r#"{"op":"link","ref":"p1","remove":false}"#,
            ErrorCode::InvalidPayload,
        ),
    ];
    for (op, code) in cases {
        let mut doc = document();
        let before = body_xml(&doc);
        let err = fails(&mut doc, op);
        assert_eq!(err.code(), code, "{op}: {err:?}");
        assert_eq!(body_xml(&doc), before, "{op}");
    }
}

#[test]
fn a_payload_with_two_destinations_does_not_parse() {
    let doc = document();
    let json = format!(
        r#"{{"base":"{}","ops":[{{"op":"link","ref":"p1","url":"https://x.example","anchor":"target"}}]}}"#,
        doc.base()
    );
    assert!(
        crate::api::batch::Batch::parse(&json, &crate::api::limits::Limits::default()).is_err()
    );
}

/// p1: "See " and a link to `OLD` with the attributes `attrs`, holding `inner`.
fn one_link(attrs: &str, inner: &str) -> Document {
    let body = px(&format!(
        "{}<w:hyperlink r:id=\"rId90\"{attrs}>{inner}</w:hyperlink>",
        r("See ")
    ));
    let bytes = Fixture::new(&body).external("rId90", OLD).bytes();
    Document::open(bytes, &OpenOptions::default()).unwrap()
}

/// True when a `w:hyperlink` starts inside a `w:ins`, which the schema does not allow.
fn link_in_insertion(xml: &str) -> bool {
    xml.match_indices("<w:hyperlink ").any(|(at, _)| {
        let before = &xml[..at];
        before.matches("<w:ins ").count() > before.matches("</w:ins>").count()
    })
}

#[test]
fn text_inserted_earlier_in_the_batch_can_be_linked() {
    let url = "https://example.com/r";
    let linked = vec![("the request".to_string(), Some(url.to_string()), None)];
    for (with, after) in [
        (
            "here under the request",
            "Plain text here under the request.",
        ),
        (
            "under the request here",
            "Plain text under the request here.",
        ),
    ] {
        let ops = format!(
            r#"{{"op":"replace","ref":"p3","find":"here","with":"{with}"}},{{"op":"link","ref":"p3","find":"the request","url":"{url}"}}"#
        );
        let mut doc = document();
        run(&mut doc, &ops);
        assert_eq!(final_text(&doc, "p3"), after);
        assert_eq!(links_of(&doc, "p3"), linked, "{with}");
        assert!(!link_in_insertion(&body_xml(&doc)), "{}", body_xml(&doc));
        accept_all(&mut doc);
        assert_eq!(final_text(&doc, "p3"), after);
        assert_eq!(links_of(&doc, "p3"), linked, "{with}");
        let mut doc = document();
        run(&mut doc, &ops);
        reject_all(&mut doc);
        assert_eq!(final_text(&doc, "p3"), "Plain text here.");
        assert!(links_of(&doc, "p3").is_empty(), "{with}");
        assert!(!externals(&doc).contains(&url.to_string()));
    }
}

#[test]
fn an_untracked_link_on_text_in_a_tracked_insertion_is_refused() {
    let mut doc = document();
    run(
        &mut doc,
        r#"{"op":"replace","ref":"p3","find":"here","with":"here under the request"}"#,
    );
    let before = body_xml(&doc);
    let b = batch(
        &doc,
        r#"{"op":"link","ref":"p3","find":"the request","url":"https://example.com/r"}"#,
    );
    let e = doc.edit(Edit::ops(b, stamp()).untracked()).unwrap_err();
    assert_eq!(e.code(), ErrorCode::Unsupported, "{e}");
    assert_eq!(body_xml(&doc), before);
}

#[test]
fn a_new_address_keeps_the_screen_tip_and_the_target_frame() {
    let new = "https://example.com/new";
    let ops = format!(r#"{{"op":"link","ref":"p1","url":"{new}"}}"#);
    for tracked in [true, false] {
        let mut doc = one_link(
            " w:tooltip=\"The draft\" w:tgtFrame=\"_blank\"",
            &styled("the request"),
        );
        if tracked {
            run(&mut doc, &ops);
            accept_all(&mut doc);
        } else {
            edit_with(&mut doc, &ops, Edit::untracked);
        }
        let xml = body_xml(&doc);
        assert_eq!(xml.matches("w:tooltip=\"The draft\"").count(), 1, "{xml}");
        assert_eq!(xml.matches("w:tgtFrame=\"_blank\"").count(), 1, "{xml}");
        assert_eq!(
            links_of(&doc, "p1"),
            vec![("the request".to_string(), Some(new.to_string()), None)]
        );
    }
    // A link put on text outside every link takes nothing from a link after it.
    let mut doc = one_link(" w:tooltip=\"The draft\"", &styled("the request"));
    run(
        &mut doc,
        r#"{"op":"link","ref":"p1","find":"See","url":"https://example.com/see"}"#,
    );
    accept_all(&mut doc);
    assert_eq!(body_xml(&doc).matches("w:tooltip=").count(), 1);
}

#[test]
fn a_positional_tab_is_refused_and_an_ordinary_tab_is_written_again() {
    let ptab = "<w:r><w:t>a</w:t><w:ptab w:relativeTo=\"margin\" w:alignment=\"right\" w:leader=\"none\"/><w:t>b</w:t></w:r>";
    let mut doc = one_link("", ptab);
    let before = body_xml(&doc);
    let e = fails(
        &mut doc,
        r#"{"op":"link","ref":"p1","url":"https://example.com/new"}"#,
    );
    assert_eq!(e.code(), ErrorCode::Unsupported, "{e}");
    assert_eq!(body_xml(&doc), before);
    let mut doc = one_link("", "<w:r><w:t>a</w:t><w:tab/><w:t>b</w:t></w:r>");
    run(
        &mut doc,
        r#"{"op":"link","ref":"p1","url":"https://example.com/new"}"#,
    );
    accept_all(&mut doc);
    assert_eq!(final_text(&doc, "p1"), "See a\tb");
}

#[test]
fn an_address_set_and_changed_in_one_edit_leaves_only_the_last() {
    let ops = r#"{"op":"link","ref":"p3","find":"Plain","url":"https://example.com/a"},{"op":"link","ref":"p3","find":"Plain","url":"https://example.com/b"},{"op":"link","ref":"p3","find":"Plain","url":"https://example.com/c"}"#;
    for tracked in [true, false] {
        let mut doc = document();
        if tracked {
            run(&mut doc, ops);
        } else {
            edit_with(&mut doc, ops, Edit::untracked);
        }
        let ext = externals(&doc);
        assert!(
            ext.contains(&"https://example.com/c".to_string()),
            "{ext:?}"
        );
        assert!(
            !ext.iter().any(|u| u.ends_with("/a") || u.ends_with("/b")),
            "{ext:?}"
        );
    }
}

#[test]
fn a_field_names_a_quoted_path_with_its_backslashes() {
    let field = |instr: &str| {
        px(&format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\">{instr}</w:instrText></w:r>\
             <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>{}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
            styled("link")
        ))
    };
    let body = [
        field(r#" HYPERLINK "\\\\server\\share\\a b.docx" \o "The tip" "#),
        field(r#" HYPERLINK "C:\\Work\\a.docx" "#),
        field(r#" HYPERLINK \l "target" "#),
    ]
    .concat();
    let doc = Document::open(Fixture::new(&body).bytes(), &OpenOptions::default()).unwrap();
    let seen: Vec<_> = doc
        .links(&Scope::Auto)
        .unwrap()
        .links
        .into_iter()
        .map(|l| (l.url, l.anchor, l.field))
        .collect();
    assert_eq!(
        seen,
        vec![
            (Some(r"\\server\share\a b.docx".to_string()), None, true),
            (Some(r"C:\Work\a.docx".to_string()), None, true),
            (None, Some("target".to_string()), true),
        ]
    );
    assert!(crate::wordml::same_link_address(
        r"\\server\share\a b.docx",
        "file://server/share/a%20b.docx"
    ));
}
