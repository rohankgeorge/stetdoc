# 0032. An operation puts a hyperlink on text, points it somewhere else, or takes it off

- **Date:** 2026-12-08
- **Status:** proposed. The tracked, untracked and manual outputs validate, and Accept and Reject give the new and the old
  link in stetdoc's own reading. Word has still to open a tracked output, follow the new link, and Accept and Reject it.

## Context

An agent bound to stetdoc could not change where a Word hyperlink points. stetdoc reads links (`view` shows
`{link "..."}...{/link}` and compare writes a changed link, [0022](0022-compare-links-comments-table-properties.md)), but
the marker is read-only, and no operation writes a link. The case that raised it: index documents whose links to a draft
went stale when the draft was saved under a new name, so each link had to point to the new file. The only ways round were
to delete the text and type it again, which loses the link, or to edit the package by hand, which a guarded agent may not
do. The change adds an `Op` variant and a command, which are public interface, so this records it.

## Options considered

How a changed address is written when the edit is tracked. Word records no revision for a link's address: its own Track
Changes leaves a changed address untracked.

| Option | Strength | Weakness |
|---|---|---|
| 1. The text deleted from the old link and the same text inserted in a new link, as `compare` writes a changed link (0022) | Accept gives the new link and Reject the old, in Word and in stetdoc; the reviewer sees the change; nothing new to read | The text shows twice in the markup, once struck and once inserted |
| 2. The relationship's target rewritten in place, untracked | One link, no markup | Not a tracked change: a reviewer cannot see or reject it, and a target shared by two links changes both |
| 3. Make the `{link "..."}` marker editable in the working copy | The address changes where the agent reads it | Every marker is read-only by design, and one editable kind needs its own refusals |

What a range names.

| Option | Strength | Weakness |
|---|---|---|
| A. Text inside one link names the whole link, as compare widens a changed link to the whole of it; text in no link becomes a link | One rule for adding and changing; `find` can name a word of a long link | A range partly in a link has to be refused |
| B. The range is exactly what changes | Literal | Retargeting part of a link splits it into two links, which no one asks for |

## Decision

Option 1 and option A.

- **The operation.** `link` takes `ref`, the usual range (`find` with `occurrence`, or `start` and `end`) and exactly one
  of `url`, `anchor` and `remove`. Left without a range it acts on the paragraph's only link, and refuses when there is
  none or more than one, listing them. The address field is `url` and not `link`, because `xref` already has `link` as a
  flag and one field name has one kind in every operation (0025).
- **What it writes.** Tracked, the text of the link is deleted inside the old link and inserted again inside a new
  `w:hyperlink`, right after the deletion and outside the old link, with each run's own formatting (the Hyperlink
  character style included) and `w:history="1"`, as Word writes a link. The insertion is a `w:ins` inside the new link,
  since a `w:hyperlink` cannot sit inside a `w:ins`. For text an earlier operation of the same edit inserted, the new link
  goes outside that insertion, which is cut where the link goes. Untracked, the old link's text is replaced with the new
  link and nothing is marked, and text in a tracked insertion is `unsupported`, since the link would take it out of the
  insertion. With manual markup the old link stays, struck through, and the new one follows it, underlined. A new
  address or bookmark keeps the old link's screen tip (`w:tooltip`) and target frame (`w:tgtFrame`), as Word keeps them
  when a link is edited. The piece goes through `apply_piece` like any replacement, so it passes every check `replace`
  passes.
- **Addresses.** A web address or another URI with a scheme is written as given. An absolute path (`C:\...`,
  `\\server\share\...`, `/...`) becomes a `file:` URI with forward slashes. Anything else is a path relative to the
  document's folder and becomes a relative reference with forward slashes. In a path, a space and the other characters a
  URI cannot hold are written as `%` escapes, a `%` already followed by two hex digits is kept, and characters beyond
  ASCII stay as they are. A new external link gets a relationship of its own (`Tx::add_relationship`), of the Strict type
  in a Strict document.
- **Anchors.** `anchor` names a bookmark of the document, which must exist (`not_found` otherwise), and writes a link with
  `w:anchor`.
- **Relationships.** The old relationship stays while the old link holds the deletion. Accepting removes the last use of
  it and `drop_unused_link_rels` drops it; rejecting removes the new link and with it the new relationship. Untracked, the
  old one goes at once, and so does a relationship the same edit added and then left, as when it points a link to B and
  then to C. So the package keeps no relationship that the edit stopped using.
- **Refusals.** No error code is added. A range partly in a link, or across two, is `invalid_payload`, listing the links.
  A `HYPERLINK` field is `unsupported`: it is a field, written in an instruction, and not changed here. `remove` on text in
  no link is `not_found`. Text that holds a field, a note reference, a picture, a symbol or a positional tab (`w:ptab`) is
  `unsupported`, since a link's text is written again as plain runs and a positional tab would come back an ordinary one.
  Pointing a link where it already points is a `no_change` warning.
- **Reading links.** `Document::links(scope)` lists every link of a scope with its paragraph's ref, its offsets in the
  Final text, its text, and its address or bookmark; a `HYPERLINK` field is listed and marked as one, with the address of
  its instruction, read as Word writes it: a quoted argument is the address even when it starts with a backslash, and `\\`
  in it is one backslash. `same_link_address` compares two addresses of files with `%` escapes decoded, back and forward
  slashes the same, a `file:` prefix dropped (`file:///home/a` is `/home/a`) and a drive letter's case ignored. Two web
  addresses are compared with the scheme's case ignored and only the escapes of characters that are not delimiters
  decoded, so `%23` is not `#`. The three address functions belong to `wordml`, since `api` holds data only.
- **The command.** `stetdoc relink FILE OLD NEW [OLD NEW ...]` builds one `link` operation for each link to OLD, from
  `Document::links`, and applies them together, as `replace` does for text: each OLD must be linked once, unless `--all` or
  `--expect N`; `--range`, `--clause`, `--manual`, `-o`, `--in-place` and `--dry-run` work as for `replace`. A NEW that
  names a file is looked for, a relative one from the folder the document is written to, and one that is not there is a
  `link_target_missing` warning, not a refusal, because a document is often linked before its target is moved into place.
  The MCP server lists `relink` as a tool, with `pairs` as `replace` has them.
- **Scopes.** A new address is a new relationship, which no block holds, so `link` declares the relationships part, and
  `[Content_Types].xml` when that part is new, as `comment` declares the parts it adds. The `r:id` of the new link needs the
  relationships namespace, and a document that has no link yet may not declare it, so the editor declares it on the root.
  The scope guard no longer counts a namespace declaration added to the root as a change of the frame: it binds a prefix
  that nothing in the base used, so it changes the meaning of no name the base had. A declaration removed or changed, and
  every other attribute of the root, still is one.

## Out of scope

- Changing a `HYPERLINK` field's address. A table of contents holds such fields, and Word rebuilds them.
- A link to a bookmark in another file (`url` and `anchor` together), until Word's written form for it is checked.
- Setting or changing a link's screen tip (`w:tooltip`) or target frame. A new address keeps the old ones.

## Consequences

- `Op::Link` with `LinkOp`; `Document::links`, `Link`, `Links`, `link_address`, `same_link_address` and `link_file_path`
  are public. The operations reference, `capabilities()`, the skill's table and the CLI reference list them.
- A tracked change of address shows the link's text twice in the markup, deleted and inserted. That is how compare shows
  it, and it is the only way a reviewer can see and reject the change.
- An absolute path is written `file:///C:/...` with forward slashes. Word itself writes some links `file:///C:\...`; both
  open, and `same_link_address` matches one with the other.
- `stetdoc skills get operations` was 12 bytes under its limit of 24,000, so no operation could be added to it. Its
  generator now describes an optional field that reads the same in three or more operations once, under Shared fields,
  and each operation names the shared fields it takes.
