//! `stetdoc relink` (decision 0032): links to an old address pointed to a new one as tracked changes, counted as `replace`
//! counts, with the address forms Word writes, the `link_target_missing` warning, and the MCP tool.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use stetdoc_testkit::fixtures::{
    parts,
    zip::{Entry, Zip},
};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const OLD: &str = r"file:///C:\Work\Drafts\request%20(draft%201).docx";

fn stetdoc(cwd: &Path, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_stetdoc"))
        .args(args)
        .current_dir(cwd)
        .env("STETDOC_DATE", "2026-10-06T09:30:00")
        .env("STETDOC_AUTHOR", "Clauseo")
        .env("XDG_CONFIG_HOME", cwd.join("no-config"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run stetdoc");
    child.stdin.take().unwrap().write_all(b"").unwrap();
    child.wait_with_output().unwrap()
}

fn out(o: &Output) -> String {
    assert!(
        o.status.success(),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout.clone()).unwrap()
}

/// A link in the Hyperlink style.
fn link(id: &str, text: &str) -> String {
    format!(
        "<w:hyperlink r:id=\"{id}\" w:history=\"1\"><w:r><w:rPr><w:rStyle w:val=\"Hyperlink\"/></w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:hyperlink>"
    )
}

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// p1 and p3 link to `OLD`, p2 to a web page.
fn package() -> Vec<u8> {
    let body = format!(
        "<w:p>{}{}</w:p><w:p>{}{}</w:p><w:p>{}{}</w:p>",
        run("See "),
        link("rId90", "the request"),
        run("Also "),
        link("rId91", "the site"),
        run("Again "),
        link("rId92", "the request")
    );
    let document = format!(
        "<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    let rel = |id: &str, url: &str| {
        format!(
            "<Relationship Id=\"{id}\" Type=\"{R}/hyperlink\" Target=\"{url}\" TargetMode=\"External\"/>"
        )
    };
    let rels = format!(
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}{}{}</Relationships>",
        rel("rId90", OLD),
        rel("rId91", "https://example.com/site"),
        rel("rId92", OLD)
    );
    let mut entries = parts::entries_doc(document.as_bytes());
    entries.push(Entry::new("word/_rels/document.xml.rels", rels));
    Zip::new(entries).build()
}

fn with_links() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("links.docx"), package()).unwrap();
    tmp
}

/// The links `relink --json --dry-run` sees, from a no-op pair that is refused: every link's address, from the refusal.
fn addresses(cwd: &Path, doc: &str) -> String {
    let o = stetdoc(
        cwd,
        &["relink", doc, "https://none.example", "x", "--dry-run"],
    );
    String::from_utf8_lossy(&o.stderr).into_owned() + &String::from_utf8_lossy(&o.stdout)
}

#[test]
fn a_field_that_points_to_a_share_is_refused_as_a_field() {
    let tmp = tempfile::tempdir().unwrap();
    let instr = r#" HYPERLINK "\\\\server\\share\\a.docx" "#;
    let body = format!(
        "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\">{instr}</w:instrText></w:r>\
         <w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>{}<w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>",
        run("the share")
    );
    let document = format!(
        "<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body>{body}<w:sectPr/></w:body></w:document>"
    );
    let package = Zip::new(parts::entries_doc(document.as_bytes())).build();
    fs::write(tmp.path().join("field.docx"), package).unwrap();
    let o = stetdoc(
        tmp.path(),
        &[
            "relink",
            "field.docx",
            r"\\server\share\a.docx",
            "https://example.com/new",
            "-o",
            "out.docx",
        ],
    );
    assert!(!o.status.success());
    let text =
        String::from_utf8_lossy(&o.stderr).into_owned() + &String::from_utf8_lossy(&o.stdout);
    assert!(text.contains("HYPERLINK field"), "{text}");
    assert!(!tmp.path().join("out.docx").exists());
}

#[test]
fn every_link_to_old_points_to_new_as_a_tracked_change() {
    let tmp = with_links();
    let cwd = tmp.path();
    fs::create_dir(cwd.join("Drafts")).unwrap();
    fs::write(cwd.join("Drafts").join("request (draft 2).docx"), b"x").unwrap();
    let receipt = out(&stetdoc(
        cwd,
        &[
            "relink",
            "links.docx",
            r"C:\Work\Drafts\request (draft 1).docx",
            r"Drafts\request (draft 2).docx",
            "--all",
            "-o",
            "out.docx",
        ],
    ));
    assert!(
        receipt.contains("to \"Drafts/request%20(draft%202).docx\": 2 links, in 2 blocks: p1, p3"),
        "{receipt}"
    );
    assert!(!receipt.contains("link_target_missing"), "{receipt}");
    assert!(
        receipt.contains("0 link p1:") && receipt.contains("1 link p3:"),
        "{receipt}"
    );
    let ledger = out(&stetdoc(cwd, &["view", "out.docx", "--revisions"]));
    assert!(ledger.contains("{changes: 4 changes}"), "{ledger}");
    let after = addresses(cwd, "out.docx");
    assert!(
        after.contains("Drafts/request%20(draft%202).docx"),
        "{after}"
    );
    assert!(after.contains("https://example.com/site"), "{after}");
}

#[test]
fn an_old_address_linked_twice_is_refused_without_all_and_nothing_is_written() {
    let tmp = with_links();
    let cwd = tmp.path();
    let o = stetdoc(
        cwd,
        &[
            "relink",
            "links.docx",
            "c:/Work/Drafts/request (draft 1).docx",
            "https://example.com/new",
            "-o",
            "out.docx",
            "--json",
        ],
    );
    assert!(!o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(json["error"]["code"], "ambiguous_match", "{json}");
    assert!(!cwd.join("out.docx").exists());
    let o = stetdoc(
        cwd,
        &[
            "relink",
            "links.docx",
            OLD,
            "https://example.com/new",
            "--expect",
            "3",
            "--dry-run",
        ],
    );
    assert!(!o.status.success());
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("count_mismatch"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn an_address_that_is_not_linked_is_refused_with_the_addresses_there_are() {
    let tmp = with_links();
    let text = addresses(tmp.path(), "links.docx");
    assert!(text.contains("not_found"), "{text}");
    assert!(text.contains("https://example.com/site"), "{text}");
    assert!(text.contains(OLD), "{text}");
}

#[test]
fn a_new_file_that_is_not_there_is_a_warning_and_the_link_is_written() {
    let tmp = with_links();
    let cwd = tmp.path();
    let o = stetdoc(
        cwd,
        &[
            "relink",
            "links.docx",
            OLD,
            "Drafts/later.docx",
            "--range",
            "p1..p1",
            "-o",
            "out.docx",
            "--json",
        ],
    );
    let json: Value = serde_json::from_str(&out(&o)).unwrap();
    let warnings = json["link_warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{json}");
    assert!(
        warnings[0]
            .as_str()
            .unwrap()
            .contains("link_target_missing"),
        "{json}"
    );
    assert_eq!(json["found"][0]["new"], "Drafts/later.docx");
    assert_eq!(json["found"][0]["count"], 1);
    assert!(cwd.join("out.docx").exists());
}

#[test]
fn the_mcp_server_lists_a_relink_tool_with_pairs() {
    let tools = stetdoc_cli_tools();
    let relink = tools
        .iter()
        .find(|t| t["name"] == "relink")
        .expect("a relink tool");
    let pairs = &relink["inputSchema"]["properties"]["pairs"];
    assert_eq!(pairs["items"]["required"][0], "old", "{relink}");
    assert!(relink["inputSchema"]["properties"]["detail"].is_object());
}

/// The tools the MCP server lists, from `tools/list` over stdio.
fn stetdoc_cli_tools() -> Vec<Value> {
    let tmp = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_stetdoc"))
        .arg("mcp")
        .current_dir(tmp.path())
        .env("XDG_CONFIG_HOME", tmp.path().join("no-config"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for message in [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    ] {
        writeln!(stdin, "{message}").unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let list = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["id"] == 2)
        .expect("a tools/list answer");
    list["result"]["tools"].as_array().unwrap().clone()
}
